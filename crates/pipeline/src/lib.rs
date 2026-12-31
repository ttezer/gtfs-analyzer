pub mod agency_attribution;
#[cfg(all(feature = "alloc-stats", not(target_family = "wasm")))]
mod alloc_stats;
pub mod decompress_guard;
pub mod gtfszip;
pub(crate) mod k1_html_elements;
pub(crate) mod k1_html_entities;
pub mod k1_parse;
pub mod k2;
pub mod k3_entity_graph;
pub mod k4_cross_ref;
pub mod k5_derived;
pub mod k6_analytics;
pub mod k7_reporting;
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
pub(crate) mod prefetch;
pub(crate) mod notice_factory;
mod jp_holidays;
mod phone;
mod phone_regions;
pub mod recovery;
mod near_points;
pub mod service_days;
pub mod validation_date;
pub mod zone_longitude;
pub mod zone_offset;
pub(crate) mod spdx_ids;
pub(crate) mod timing;
pub(crate) mod whitespace_fk;
pub mod whitespace_suppression;

pub use k1_parse::{
    parse, parse_prepared_with_limits, parse_with_limits, prepare_zip, K1Result, RawFile, RawFiles,
};
pub use k2::{
    validate as validate_k2, validate_with_stream_limit as validate_k2_with_stream_limit,
    validate_with_stream_limit_and_jp_signal as validate_k2_with_jp_signal,
    validate_with_stream_limit_and_jp_signal_and_whitespace_roots as validate_k2_with_whitespace_roots,
    EntityRecords, K2Result, GTFS_JP_FILES,
};
pub use k3_entity_graph::{build as build_entity_map, EntityMap, K3Result};
pub use k4_cross_ref::{
    check as check_cross_ref, check_with_files as check_cross_ref_with_files,
    check_with_files_and_whitespace_roots as check_cross_ref_with_whitespace_roots, K4Result,
};
pub use k5_derived::{
    build as build_derived, build_with_files as build_derived_with_files,
    build_with_files_jump_floor as build_derived_with_files_jump_floor, DerivedData, K5Result,
};
pub use k6_analytics::{
    analyze as analyze_k6, analyze_with_files as analyze_k6_with_files, K6Result,
};
pub use k7_reporting::{
    prepare_notices as prepare_k7_notices, report as report_k7,
    report_prepared as report_k7_prepared,
    report_with_whitespace_suppressions as report_k7_with_suppressions, K7Result,
};
use agency_attribution::AgencyResolver;
use k7_reporting::annotate_whitespace_join_provenance;
pub use recovery::FileAvailability;
pub use validation_date::{resolve_validation_date, ResolvedDate, ValidationClock};
pub use whitespace_suppression::WhitespaceSuppressions;

// Re-exports exposed to integration tests.
pub use gtfs_config::{CalendarOverrideRule, GtfsJpProfile, ValidatorConfig};
pub use gtfs_core::{
    FatalCode, FatalError, FileInfo, ValidateResult, ValidationResult, ValidationStatus,
};

/// Completes the two-stage proof for the `stops.txt` exemption.
///
/// K1 knows the structural validity of `locations.geojson` Features, but because large
/// `stop_times.txt` bodies are read as a stream in K2, it cannot know whether these regions are
/// actually used. After K2 completes, the exemption is applied only when a `stop_times.location_id`
/// points to a valid feature ID.
/// A streamed file whose body K2 could not read to the end (decompression guard,
/// byte budget or corrupt deflate) makes the run PARTIAL: its later rows were never
/// validated, so reporting the feed as COMPLETE would overstate coverage.
pub fn mark_incomplete_streams(partial: &mut gtfs_core::PartialReport, files: &[String]) {
    for file in files {
        partial.mark_root_error(format!(
            "'{file}' could not be read to the end (decompression limit or read error); \
             later rows were not validated"
        ));
        partial.mark_incomplete(file.as_str());
    }
}

/// Applies what K2 learned while streaming: cut streams make the run PARTIAL, and invalid
/// UTF-8 after K1's sample gets the SAME treatment K1 gives a buffered file (ARC_002, plus
/// ARC_003 for an optional file, and the file becomes unavailable to later stages).
/// Before, those bytes silently became U+FFFD (security review 11-12, #9).
/// A damaged ZIP entry is fatal, as it is for the files K1 reads whole.
pub fn apply_k2_stream_outcome(
    partial: &mut gtfs_core::PartialReport,
    k1_notices: &[gtfs_core::Notice],
    k2: &mut k2::K2Result,
) -> Result<(), FatalError> {
    // By name, so that the build (files read at once or one by one) does not decide which.
    if let Some((file, detail)) = k2.damaged_streams.iter().min() {
        return Err(k1_parse::damaged_entry(file, detail));
    }
    mark_incomplete_streams(partial, &k2.incomplete_streams);
    let mut counter = 0u32;
    for (file, record) in &k2.invalid_utf8_streams {
        let already = k1_notices
            .iter()
            .any(|n| n.rule_id == "ARC_002" && n.file.as_deref() == Some(file.as_str()));
        if already {
            continue;
        }
        let mut rules = vec!["ARC_002"];
        if !k1_parse::is_required_file(file) {
            rules.push("ARC_003");
        }
        for rule in rules {
            let message = if rule == "ARC_002" {
                format!("'{file}' cannot be read as UTF-8.")
            } else {
                format!("'{file}' was skipped because it is not UTF-8.")
            };
            let mut notice = k2::common::make_k2_notice(
                &mut counter,
                rule,
                gtfs_core::EntityType::File,
                Some(file.clone()),
                None,
                file,
                None,
                None,
                None,
                None,
                message,
                if rule == "ARC_002" {
                    "Re-save the file with UTF-8 encoding."
                } else {
                    "Save all GTFS files with UTF-8 encoding."
                },
            );
            // Line on which the first unreadable record starts (header = 1), like the `line`
            // of every other row finding.
            notice
                .details
                .get_or_insert_with(Default::default)
                .insert("invalid_line", record.to_string());
            k2.notices.push(notice);
        }
        partial.mark_unavailable(file.clone());
    }
    Ok(())
}

pub fn reconcile_flex_stop_requirement(
    k1_notices: &mut Vec<gtfs_core::Notice>,
    k2_notices: &mut Vec<gtfs_core::Notice>,
    partial: &mut gtfs_core::PartialReport,
    stops_present: bool,
    stops_empty: bool,
    valid_geojson_location_ids: &std::collections::HashSet<String>,
    records: &EntityRecords,
) {
    // Whitespace around an ID is DQ_016's finding; it does not make stops.txt required.
    let valid_zones: std::collections::HashSet<&str> =
        valid_geojson_location_ids.iter().map(|id| whitespace_fk::bare(id)).collect();
    let has_referenced_valid_zone = records
        .stop_times_index
        .flex_map
        .values()
        .filter_map(|flex| flex.location_id.as_deref())
        .any(|id| valid_zones.contains(whitespace_fk::bare(id)));

    let is_stops_notice = |notice: &gtfs_core::Notice, rule_id: &str| {
        notice.rule_id == rule_id
            && (notice.file.as_deref() == Some("stops.txt")
                || notice.observed_value.as_deref() == Some("stops.txt"))
    };

    if has_referenced_valid_zone {
        // K1 already avoids producing ARC_004/035 because the region is structurally valid.
        // These retains are defensive: direct/future call paths should preserve the same rule.
        k1_notices.retain(|n| {
            !is_stops_notice(n, "ARC_004") && !is_stops_notice(n, "ARC_035")
        });
        k2_notices.retain(|n| n.rule_id != "STP_018");
        if !stops_present {
            partial.unavailable_files.retain(|f| f != "stops.txt");
        }
        return;
    }

    // A structurally valid GeoJSON that no trip uses does not define a service location.
    // Revoke K1's temporary exemption.
    let mut counter = 0;
    if !stops_present && !k1_notices.iter().any(|n| is_stops_notice(n, "ARC_004")) {
        partial.mark_unavailable("stops.txt");
        k1_notices.push(notice_factory::build(
            "K1/K2 Flex reconciliation",
            Some("k2"),
            &mut counter,
            "ARC_004",
            gtfs_core::EntityType::Feed,
            Some("stops.txt".to_string()),
            None,
            Some("stops.txt".to_string()),
            None,
            None,
            Some("stops.txt".to_string()),
            None,
            "Required GTFS file is missing: 'stops.txt'.".to_string(),
            "Add the missing file to the feed ZIP archive.",
        ));
    } else if stops_empty
        && !k1_notices.iter().any(|n| is_stops_notice(n, "ARC_035"))
    {
        k1_notices.push(notice_factory::build(
            "K1/K2 Flex reconciliation",
            Some("k2"),
            &mut counter,
            "ARC_035",
            gtfs_core::EntityType::File,
            Some("stops.txt".to_string()),
            None,
            Some("stops.txt".to_string()),
            None,
            None,
            Some("stops.txt".to_string()),
            None,
            "Required GTFS file 'stops.txt' contains no data rows.".to_string(),
            "Add the real records to the file; leaving it empty is equivalent to omitting it.",
        ));
    }
}

/// Agency/publisher metadata for the report page. Uses only `EntityRecords`; native and WASM
/// call the same function (the parity reference compares both).
pub fn build_feed_summary(records: &EntityRecords) -> gtfs_core::feed_summary::FeedSummary {
    use gtfs_core::feed_summary::{clean, AgencyContact, FeedInfoSummary, FeedSummary, MAX_AGENCIES};
    let opt = |v: &Option<String>| v.as_deref().and_then(clean);
    FeedSummary {
        agency_count: records.agencies.len() as u32,
        agencies: records
            .agencies
            .iter()
            .take(MAX_AGENCIES)
            .map(|a| AgencyContact {
                agency_id: opt(&a.agency_id),
                agency_name: {
                    let mut name = a.agency_name.trim().to_string();
                    gtfs_core::notice::cap_notice_text(&mut name);
                    name
                },
                agency_url: clean(&a.agency_url),
                agency_timezone: clean(&a.agency_timezone),
                agency_lang: opt(&a.agency_lang),
                agency_phone: opt(&a.agency_phone),
                agency_email: opt(&a.agency_email),
                agency_fare_url: opt(&a.agency_fare_url),
            })
            .collect(),
        feed_info: records.feed_info.first().map(|f| FeedInfoSummary {
            feed_publisher_name: clean(&f.feed_publisher_name),
            feed_publisher_url: clean(&f.feed_publisher_url),
            feed_lang: clean(&f.feed_lang),
            feed_version: opt(&f.feed_version),
            feed_contact_email: opt(&f.feed_contact_email),
            feed_contact_url: opt(&f.feed_contact_url),
        }),
    }
}

/// Returns true only when the feed itself proves that every served route has
/// an all-trip fare. This is the narrow exception for STP_033: a uniform fare
/// does not need stop zones, while a zone-based or ambiguous fare still does.
///
/// Uses only `EntityRecords` so the WASM rerun path (which caches records but
/// not the K3 entity map) evaluates the same predicate as `validate_bytes`.
fn has_uniform_fare_coverage(records: &EntityRecords) -> bool {
    use std::collections::HashSet;
    let valid_fares: HashSet<&str> = records
        .fare_attributes
        .iter()
        .filter(|fare| {
            !fare.fare_id.is_empty()
                && fare
                    .price
                    .is_some_and(|price| price.is_finite() && price >= 0.0)
                && crate::k2::common::iso4217_minor_unit(&fare.currency_type).is_some()
        })
        .map(|fare| fare.fare_id.as_str())
        .collect();
    if valid_fares.is_empty() {
        return false;
    }

    // A single valid fare without fare_rules is GTFS's uniform-fare form.
    if records.fare_rules.is_empty() && valid_fares.len() == 1 {
        return true;
    }

    let unqualified = |rule: &&crate::k2::fare_rules::FareRuleRecord| {
        valid_fares.contains(rule.fare_id.as_str())
            && rule.origin_id.is_none()
            && rule.destination_id.is_none()
            && rule.contains_id.is_none()
    };
    if records
        .fare_rules
        .iter()
        .filter(unqualified)
        .any(|rule| rule.route_id.is_none())
    {
        return true;
    }

    let uniform_routes: HashSet<&str> = records
        .fare_rules
        .iter()
        .filter(unqualified)
        .filter_map(|rule| rule.route_id.as_deref())
        .collect();
    let known_routes: HashSet<&str> = records
        .routes
        .iter()
        .map(|route| route.route_id.as_str())
        .filter(|id| !id.is_empty())
        .collect();
    let served_routes: HashSet<&str> = records
        .trips
        .iter()
        .map(|trip| records.trip_interns.route_id(trip))
        .filter(|route_id| known_routes.contains(*route_id))
        .collect();
    !served_routes.is_empty()
        && served_routes
            .iter()
            .all(|route_id| uniform_routes.contains(route_id))
}

/// Rejects a `disabled_rule_ids` list the report cannot honour faithfully.
///
/// * An unknown or retired id would silently disable nothing while the user
///   believes a check is off.
/// * A Spec-class rule is the normative evidence behind the publishability
///   verdict (R1); hiding it could turn an invalid feed into "publishable".
///
/// Every orchestration calls this before running, so native, WASM, and SDK
/// fail the same way.
pub fn check_rule_scope(config: &ValidatorConfig) -> Result<(), FatalError> {
    let listed = config
        .disabled_rule_ids
        .iter()
        .chain(config.disabled_rule_ids_gtfs_jp.iter());
    for rule_id in listed {
        match gtfs_rules::registry::get_rule(rule_id) {
            None => {
                return Err(FatalError::new(
                    FatalCode::InvalidInput,
                    format!("disabled_rule_ids: '{rule_id}' is not a known rule id."),
                )
                .variant("disabled_rule_unknown")
                .param("rule_id", rule_id));
            }
            Some(meta) if meta.rule_class == gtfs_core::RuleClass::Spec => {
                return Err(FatalError::new(
                    FatalCode::InvalidInput,
                    format!(
                        "disabled_rule_ids: '{rule_id}' is a Spec rule; it cannot be disabled because the publication verdict depends on these rules."
                    ),
                )
                .variant("disabled_rule_spec")
                .param("rule_id", rule_id));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// Maximum number of trip examples in the STM_036 feed summary.
const STM036_EXAMPLE_CAP: usize = 50;

/// STM_036 summary context: up to [`STM036_EXAMPLE_CAP`] trips in trip_id order, each with its
/// case (`example_<i>_kind`: `order` — a stop written after a later one, from K2, with
/// `curr_stop`/`curr_seq` and `prev_stop`/`prev_seq`; `scattered` — the trip's rows spread over the
/// file, from K6, with `line_from`/`line_to`) and the count of trips in each case.
fn stm036_row_examples(
    representative: &gtfs_core::Notice,
    rest: &[gtfs_core::Notice],
) -> std::collections::BTreeMap<String, String> {
    let mut rows: Vec<&gtfs_core::Notice> =
        std::iter::once(representative).chain(rest.iter()).collect();
    rows.sort_by(|a, b| {
        a.entity_id
            .cmp(&b.entity_id)
            .then_with(|| a.line.cmp(&b.line))
    });
    let is_order = |n: &gtfs_core::Notice| {
        n.details
            .as_ref()
            .is_some_and(|d| d.get("curr_stop").is_some())
    };
    let mut out = std::collections::BTreeMap::new();
    let order = rows.iter().filter(|n| is_order(n)).count();
    out.insert("order_trips".to_string(), order.to_string());
    out.insert(
        "scattered_trips".to_string(),
        (rows.len() - order).to_string(),
    );
    for (i, row) in rows.iter().take(STM036_EXAMPLE_CAP).enumerate() {
        let prefix = format!("example_{i}_");
        out.insert(
            format!("{prefix}trip"),
            row.entity_id.clone().unwrap_or_default(),
        );
        out.insert(
            format!("{prefix}line"),
            row.line.unwrap_or_default().to_string(),
        );
        out.insert(
            format!("{prefix}kind"),
            if is_order(row) { "order" } else { "scattered" }.to_string(),
        );
        if let Some(d) = row.details.as_ref() {
            for key in [
                "curr_stop",
                "curr_seq",
                "prev_stop",
                "prev_seq",
                "line_from",
                "line_to",
            ] {
                if let Some(value) = d.get(key) {
                    out.insert(format!("{prefix}{key}"), value.clone());
                }
            }
        }
    }
    out
}

/// Moves every notice matching `pred` out of `notices` in place and returns them, in order,
/// with their index in the input list; the rest keep their order. Unlike draining into a
/// rebuilt list, this allocates no second full-size buffer (each feed-level aggregation step
/// used to double the notice list's memory for a moment on a feed with millions of findings).
fn extract_indexed(
    notices: &mut Vec<gtfs_core::Notice>,
    mut pred: impl FnMut(&gtfs_core::Notice) -> bool,
) -> impl Iterator<Item = (usize, gtfs_core::Notice)> {
    let count = notices.iter().filter(|notice| pred(notice)).count();
    let mut position = 0usize;
    let mut indices = Vec::with_capacity(count);
    let mut extracted = Vec::with_capacity(count);
    extracted.extend(notices.extract_if(.., |notice| {
        let matches = pred(notice);
        if matches {
            indices.push(position);
        }
        position += 1;
        matches
    }));
    indices.into_iter().zip(extracted)
}

/// Like [`extract_indexed`], for aggregations that only need the first match's index: the
/// extracted list is returned as is instead of being moved notice by notice into a second,
/// growing list (on a feed with ~10^6 STM_036 findings that briefly held three copies of the
/// list's buffer).
fn extract_first(
    notices: &mut Vec<gtfs_core::Notice>,
    mut pred: impl FnMut(&gtfs_core::Notice) -> bool,
) -> (Option<usize>, Vec<gtfs_core::Notice>) {
    // Size the result exactly: `collect` cannot know the match count and would grow the list
    // by doubling, briefly holding the old and new buffers.
    let mut extracted = Vec::with_capacity(notices.iter().filter(|notice| pred(notice)).count());
    let mut position = 0usize;
    let mut first = None;
    extracted.extend(notices.extract_if(.., |notice| {
        let matches = pred(notice);
        if matches {
            first.get_or_insert(position);
        }
        position += 1;
        matches
    }));
    (first, extracted)
}

/// Like [`extract_first`], with every match's position in the list before extraction.
fn extract_positions(
    notices: &mut Vec<gtfs_core::Notice>,
    mut pred: impl FnMut(&gtfs_core::Notice) -> bool,
) -> (Vec<usize>, Vec<gtfs_core::Notice>) {
    let count = notices.iter().filter(|notice| pred(notice)).count();
    let mut positions = Vec::with_capacity(count);
    let mut extracted = Vec::with_capacity(count);
    let mut position = 0usize;
    extracted.extend(notices.extract_if(.., |notice| {
        let matches = pred(notice);
        if matches {
            positions.push(position);
        }
        position += 1;
        matches
    }));
    (positions, extracted)
}

/// Report-scope filtering shared by every orchestration (native
/// `validate_bytes` and both WASM paths). Runs after K6 and before K7 so that
/// removed notices cannot affect scores, report views, or the R9 queue.
///
/// 1. STP_033 is dropped when no fare rule uses zones or the feed proves uniform fare coverage.
/// 2. Rules listed in `config.disabled_rule_ids` are dropped.
/// 3. Rules listed in `config.disabled_rule_ids_gtfs_jp` are dropped ONLY when the
///    feed is a detected GTFS-JP feed. Japanese publishing practice makes some
///    checks meaningless there; feeds elsewhere keep them.
fn aggregate_stm036(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "STM_036");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_trips = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    // Planner context, before the representative loses its trip: which of the two cases each
    // trip has (a stop written after a later one, or its rows spread over the file) and where.
    let row_examples = stm036_row_examples(&aggregate, &matched);

    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("stop_times.txt".to_string());
    aggregate.line = None;
    aggregate.field = Some("trip_id".to_string());
    aggregate.observed_value = Some(affected_trips.to_string());
    aggregate.expected_value = Some("feed-level aggregate".to_string());
    aggregate.message = format!(
        "In stop_times.txt the rows of {affected_trips} trips are not in trip_id + stop_sequence order."
    );
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_trips".to_string(), affected_trips.to_string());
        if !examples.is_empty() {
            details.insert("example_trips".to_string(), examples.join(", "));
        }
        details.extend(row_examples);
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;

    let insert_at = first_position.unwrap_or(retained.len()).min(retained.len());
    retained.insert(insert_at, aggregate);
    *notices = retained;
}

/// DQ_021 emits one notice per duplicate key. Keep file context while
/// reducing large feeds to one deterministic summary per affected file.
fn aggregate_dq021(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    use std::collections::BTreeMap;

    let mut first_positions: BTreeMap<String, usize> = BTreeMap::new();
    let mut grouped: BTreeMap<String, Vec<gtfs_core::Notice>> = BTreeMap::new();
    let mut retained = std::mem::take(notices);
    for (index, notice) in extract_indexed(&mut retained, |n| n.rule_id == "DQ_021") {
        let file = notice
            .file
            .clone()
            .unwrap_or_else(|| "unknown file".to_string());
        first_positions.entry(file.clone()).or_insert(index);
        grouped.entry(file).or_default().push(notice);
    }
    if grouped.is_empty() {
        *notices = retained;
        return;
    }

    let mut aggregates = Vec::with_capacity(grouped.len());
    for (file, mut matches) in grouped {
        let mut aggregate = take_representative(&mut matches, resolver);
        // Key → file lines (from the per-key notices), read before the aggregate is rewritten.
        let key_lines: BTreeMap<String, String> = std::iter::once(&aggregate)
            .chain(matches.iter())
            .filter_map(|n| {
                let lines = n.details.as_ref()?.get("lines")?.clone();
                Some((n.observed_value.clone()?, lines))
            })
            .collect();
        let affected_duplicates = matches.len() + 1;
        // calendar_dates: dates written as both added (1) and removed (2) for one service. Unlike
        // a repeated identical row this leaves the day's service undefined, so the summary names
        // it (the per-service notices carried it; the summary used to drop it, 2026-12-16).
        let conflicting_dates: usize = std::iter::once(&aggregate)
            .chain(matches.iter())
            .filter_map(|n| n.details.as_ref()?.get("conflicting_dates")?.parse::<usize>().ok())
            .sum();
    let mut examples: Vec<String> = aggregate.observed_value.clone().into_iter()
            .chain(matches.iter().filter_map(|notice| notice.observed_value.clone()))
            .collect();
        examples.sort_unstable();
        examples.dedup();
        examples.truncate(5);

        aggregate.entity_type = gtfs_core::EntityType::File;
        aggregate.entity_id = Some(file.clone());
        aggregate.scope_key = None;
        aggregate.file = Some(file.clone());
        aggregate.line = None;
        aggregate.field = None;
        aggregate.observed_value = Some(affected_duplicates.to_string());
        aggregate.expected_value = Some("file-level aggregate".to_string());
        aggregate.message = if conflicting_dates > 0 {
            let dups = if affected_duplicates == 1 {
                "1 primary key duplicate".to_string()
            } else {
                format!("{affected_duplicates} primary key duplicates")
            };
            let dates = if conflicting_dates == 1 {
                "1 date".to_string()
            } else {
                format!("{conflicting_dates} dates")
            };
            format!(
                "{file} has {dups}; on {dates} the same service is written as both added (exception_type 1) and removed (2), so whether it runs that day is undefined."
            )
        } else {
            if affected_duplicates == 1 {
                format!("1 primary key duplicate was found in {file}.")
            } else {
                format!("{affected_duplicates} primary key duplicates were found in {file}.")
            }
        };
        aggregate.details = Some({
            let mut details = BTreeMap::new();
            details.insert(
                "affected_duplicates".to_string(),
                affected_duplicates.to_string(),
            );
            if !examples.is_empty() {
                details.insert("example_keys".to_string(), examples.join(" | "));
            }
            if conflicting_dates > 0 {
                details.insert("conflicting_dates".to_string(), conflicting_dates.to_string());
            }
            // Planner context: each example key with the file lines that carry it (when known).
            for (i, key) in examples.iter().enumerate() {
                details.insert(format!("example_{i}_key"), key.clone());
                if let Some(lines) = key_lines.get(key) {
                    details.insert(format!("example_{i}_lines"), lines.clone());
                }
            }
            details.into()
        });
        aggregate.service_id = None;
        aggregate.whitespace_derived = matches.iter().all(|n| n.whitespace_derived)
            && aggregate.whitespace_derived;
        aggregate.whitespace_candidate = matches.iter().all(|n| n.whitespace_candidate)
            && aggregate.whitespace_candidate;
        aggregates.push((file, aggregate));
    }

    aggregates.sort_by(|(left, _), (right, _)| left.cmp(right));
    for (file, aggregate) in aggregates.into_iter().rev() {
        let insert_at = first_positions
            .get(&file)
            .copied()
            .unwrap_or(retained.len())
            .min(retained.len());
        retained.insert(insert_at, aggregate);
    }
    *notices = retained;
}

/// ARC_012 is emitted per malformed row by both buffered and streaming paths.
/// Aggregate by file and severity so short optional tails remain INFO while
/// rows with extra columns remain CRITICAL.
fn aggregate_arc012(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    use std::collections::BTreeMap;

    let mut first_positions: BTreeMap<(String, u8), usize> = BTreeMap::new();
    let mut grouped: BTreeMap<(String, u8), Vec<gtfs_core::Notice>> = BTreeMap::new();
    let mut retained = std::mem::take(notices);
    for (index, notice) in extract_indexed(&mut retained, |n| n.rule_id == "ARC_012") {
        let file = notice
            .file
            .clone()
            .unwrap_or_else(|| "unknown file".to_string());
        let severity_key = match notice.severity {
            gtfs_core::Severity::Kritik => 0,
            gtfs_core::Severity::Yuksek => 1,
            gtfs_core::Severity::Orta => 2,
            gtfs_core::Severity::Dusuk => 3,
            gtfs_core::Severity::Bilgi => 4,
        };
        let key = (file, severity_key);
        first_positions.entry(key.clone()).or_insert(index);
        grouped.entry(key).or_default().push(notice);
    }
    if grouped.is_empty() {
        *notices = retained;
        return;
    }

    let mut aggregates = Vec::with_capacity(grouped.len());
    for ((file, severity_key), mut matches) in grouped {
        // The cause most of the rows show (`extra_fields_cause`); the first row that shows it is the example.
        let mut causes: BTreeMap<(String, String), (usize, String)> = BTreeMap::new();
        for d in matches.iter().filter_map(|n| n.details.as_ref()) {
            if let (Some(cause), Some(column), Some(value)) =
                (d.get("message_variant"), d.get("cause_column"), d.get("cause_value"))
            {
                let seen = causes
                    .entry((cause.to_string(), column.to_string()))
                    .or_insert_with(|| (0, value.to_string()));
                seen.0 += 1;
            }
        }
        let cause = causes
            .into_iter()
            .max_by_key(|(_, (rows, _))| *rows)
            .filter(|(_, (rows, _))| rows * 2 > matches.len());
        let mut aggregate = take_representative(&mut matches, resolver);
        let affected_rows = matches.len() + 1;
        let mut lines: Vec<u64> = aggregate.line.into_iter()
            .chain(matches.iter().filter_map(|notice| notice.line))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        lines.truncate(5);

        aggregate.entity_type = gtfs_core::EntityType::File;
        aggregate.entity_id = Some(file.clone());
        aggregate.scope_key = None;
        aggregate.file = Some(file.clone());
        aggregate.line = None;
        aggregate.field = None;
        aggregate.observed_value = Some(affected_rows.to_string());
        aggregate.expected_value = Some("file-level aggregate".to_string());
        aggregate.message = match severity_key {
            4 => format!(
                "In {file}, {affected_rows} rows omit trailing columns."
            ),
            _ => match &cause {
                Some(((kind, column), _)) if kind == "decimal_comma" => format!(
                    "In {file}, the column count of {affected_rows} rows does not match the header. Possible cause: {column} is written with a decimal comma."
                ),
                Some(((kind, _), _)) if kind == "trailing_comma" => format!(
                    "In {file}, the column count of {affected_rows} rows does not match the header. Possible cause: an extra comma at the end of the row."
                ),
                Some(((_, column), _)) => format!(
                    "In {file}, the column count of {affected_rows} rows does not match the header. Possible cause: a comma in {column} without quotation marks."
                ),
                None => format!(
                    "In {file}, the column count of {affected_rows} rows does not match the header."
                ),
            },
        };
        match &cause {
            Some(((kind, _), _)) if kind == "decimal_comma" => {
                aggregate.remediation = "Write coordinates with a decimal point (38.4186).".into();
            }
            Some(((kind, _), _)) if kind == "trailing_comma" => {
                aggregate.remediation = "Remove the extra comma at the end of each row.".into();
            }
            Some(_) => {
                aggregate.remediation =
                    "Put text that contains a comma in quotation marks (\"Bed, Bath & Beyond\").".into();
            }
            None => {}
        }
        aggregate.details = Some({
            let mut details = BTreeMap::new();
            details.insert("affected_rows".to_string(), affected_rows.to_string());
            if let Some(((kind, column), (_, value))) = cause {
                details.insert("message_variant".to_string(), kind);
                details.insert("cause_column".to_string(), column);
                details.insert("cause_value".to_string(), value);
            }
            if !lines.is_empty() {
                details.insert(
                    "example_lines".to_string(),
                    lines.iter().map(u64::to_string).collect::<Vec<_>>().join(", "),
                );
            }
            details.into()
        });
        aggregate.service_id = None;
        aggregate.whitespace_derived = matches.iter().all(|n| n.whitespace_derived)
            && aggregate.whitespace_derived;
        aggregate.whitespace_candidate = matches.iter().all(|n| n.whitespace_candidate)
            && aggregate.whitespace_candidate;
        aggregates.push(((file, severity_key), aggregate));
    }

    aggregates.sort_by(|((left_file, left_severity), _), ((right_file, right_severity), _)| {
        left_file
            .cmp(right_file)
            .then(left_severity.cmp(right_severity))
    });
    for (key, aggregate) in aggregates.into_iter().rev() {
        let insert_at = first_positions
            .get(&key)
            .copied()
            .unwrap_or(retained.len())
            .min(retained.len());
        retained.insert(insert_at, aggregate);
    }
    *notices = retained;
}

/// CLD_003 is a file-local enum validation. Collapse its row notices while
/// retaining the affected-row count and a few source line examples.
fn aggregate_cld003(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    use std::collections::BTreeMap;

    /// A file's rows, read from the extracted list in place: moving 116,387 findings into a
    /// second, growing list held both lists (mdb-2727, +60 MB).
    struct Group {
        position: usize,
        first: usize,
        rows: usize,
        lines: Vec<u64>,
        derived: bool,
        candidate: bool,
        distribution: gtfs_core::agency::AgencyDistribution,
    }
    let mut retained = std::mem::take(notices);
    let (positions, extracted) = extract_positions(&mut retained, |n| n.rule_id == "CLD_003");
    if extracted.is_empty() {
        *notices = retained;
        return;
    }
    let file_of = |n: &gtfs_core::Notice| n.file.clone().unwrap_or_else(|| "calendar_dates.txt".to_string());
    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    for (i, notice) in extracted.iter().enumerate() {
        let group = groups.entry(file_of(notice)).or_insert_with(|| Group {
            position: positions[i],
            first: i,
            rows: 0,
            lines: Vec::new(),
            derived: true,
            candidate: true,
            distribution: Default::default(),
        });
        group.rows += 1;
        group.lines.extend(notice.line);
        group.derived &= notice.whitespace_derived;
        group.candidate &= notice.whitespace_candidate;
        *group.distribution.entry(resolver.attribute_member(notice)).or_default() += 1;
    }
    let firsts: Vec<usize> = groups.values().map(|g| g.first).collect();
    let mut representatives: Vec<gtfs_core::Notice> = extracted
        .into_iter()
        .enumerate()
        .filter(|(i, _)| firsts.contains(i))
        .map(|(_, notice)| notice)
        .collect();

    let mut aggregates = Vec::with_capacity(groups.len());
    for (file, group) in groups {
        let at = representatives.iter().position(|n| file_of(n) == file).expect("a group has a first row");
        let mut aggregate = representatives.swap_remove(at);
        aggregate.agency_distribution = Some(Box::new(group.distribution));
        let affected_rows = group.rows;
        let mut lines = group.lines;
        lines.sort_unstable();
        lines.dedup();
        lines.truncate(5);

        aggregate.entity_type = gtfs_core::EntityType::File;
        aggregate.entity_id = Some(file.clone());
        aggregate.scope_key = None;
        aggregate.file = Some(file.clone());
        aggregate.line = None;
        aggregate.field = Some("exception_type".to_string());
        aggregate.observed_value = Some(affected_rows.to_string());
        aggregate.expected_value = Some("1 or 2".to_string());
        aggregate.message = format!(
            "In {file}, exception_type is missing or invalid on {affected_rows} rows."
        );
        aggregate.details = Some({
            let mut details = BTreeMap::new();
            details.insert("affected_rows".to_string(), affected_rows.to_string());
            if !lines.is_empty() {
                details.insert(
                    "example_lines".to_string(),
                    lines.iter().map(u64::to_string).collect::<Vec<_>>().join(", "),
                );
            }
            details.into()
        });
        aggregate.service_id = None;
        aggregate.whitespace_derived = group.derived;
        aggregate.whitespace_candidate = group.candidate;
        aggregates.push((group.position, aggregate));
    }

    // Files in name order, each where its first row was (as before: inserted from the last).
    for (position, aggregate) in aggregates.into_iter().rev() {
        let insert_at = position.min(retained.len());
        retained.insert(insert_at, aggregate);
    }
    *notices = retained;
}

fn aggregate_shp005(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "SHP_005");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregate = take_representative(&mut matched, resolver);
    // One notice per decreasing point: count distinct shapes, not notices.
    let affected_shapes = aggregate
        .entity_id
        .iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.as_ref()))
        .collect::<std::collections::HashSet<_>>()
        .len()
        .max(1);
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    // Planner context: each example shape's first decrease (lowest row) — the point, the point
    // before it, the order and both distances, under `example_<i>_`.
    let mut first_decrease: std::collections::HashMap<String, (u64, Vec<(String, String)>)> =
        std::collections::HashMap::new();
    for n in matched.iter().chain(std::iter::once(&aggregate)) {
        let (Some(shape), Some(d)) = (n.entity_id.as_ref(), n.details.as_ref()) else {
            continue;
        };
        let line = n.line.unwrap_or(u64::MAX);
        let keep = first_decrease.get(shape).is_none_or(|(l, _)| line < *l);
        if keep {
            let pairs = SHP005_EXAMPLE_KEYS
                .iter()
                .filter_map(|k| d.get(k).map(|v| (k.to_string(), v.to_string())))
                .collect();
            first_decrease.insert(shape.clone(), (line, pairs));
        }
    }
    let example_points: Vec<(String, String)> = examples
        .iter()
        .enumerate()
        .flat_map(|(i, shape)| {
            first_decrease
                .get(shape)
                .map(|(_, pairs)| pairs.clone())
                .unwrap_or_default()
                .into_iter()
                .map(move |(k, v)| (format!("example_{i}_{k}"), v))
        })
        .collect();
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("shapes.txt".to_string());
    aggregate.line = None;
    aggregate.field = Some("shape_dist_traveled".to_string());
    aggregate.observed_value = Some(affected_shapes.to_string());
    aggregate.expected_value = Some("feed-level aggregate".to_string());
    aggregate.message = format!(
        "In shapes.txt, shape_dist_traveled decreases in {affected_shapes} shapes."
    );
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_shapes".to_string(), affected_shapes.to_string());
        if !examples.is_empty() {
            details.insert("example_shapes".to_string(), examples.join(", "));
        }
        for (k, v) in example_points {
            details.insert(k, v);
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(
        first_position.unwrap_or(retained.len()).min(retained.len()),
        aggregate,
    );
    *notices = retained;
}

/// SHP_005 per-example planner keys kept from each shape's first decrease.
const SHP005_EXAMPLE_KEYS: [&str; 7] = [
    "lat",
    "lon",
    "prev_lat",
    "prev_lon",
    "dist",
    "prev_dist",
    "shape_pt_sequence",
];

fn aggregate_stm008(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    use std::collections::BTreeMap;

    let mut first_positions: BTreeMap<String, usize> = BTreeMap::new();
    let mut grouped: BTreeMap<String, Vec<gtfs_core::Notice>> = BTreeMap::new();
    let mut retained = std::mem::take(notices);
    for (index, notice) in extract_indexed(&mut retained, |n| n.rule_id == "STM_008") {
        let trip_id = notice
            .entity_id
            .clone()
            .unwrap_or_else(|| "unknown trip".to_string());
        first_positions.entry(trip_id.clone()).or_insert(index);
        grouped.entry(trip_id).or_default().push(notice);
    }
    if grouped.is_empty() {
        *notices = retained;
        return;
    }

    let mut aggregates = Vec::with_capacity(grouped.len());
    for (trip_id, mut matches) in grouped {
        let mut aggregate = take_representative(&mut matches, resolver);
        let affected_segments = matches.len() + 1;
        aggregate.entity_type = gtfs_core::EntityType::Trip;
        aggregate.entity_id = Some(trip_id.clone());
        aggregate.scope_key = Some(trip_id.clone());
        aggregate.observed_value = Some(affected_segments.to_string());
        aggregate.expected_value = Some("monotonic trip chronology".to_string());
        aggregate.message = format!(
            "{affected_segments} backward time steps break the chronology of this trip."
        );
        aggregate.details.get_or_insert_with(gtfs_core::NoticeDetails::new).insert(
            "affected_segments".to_string(),
            affected_segments.to_string(),
        );
        aggregate.service_id = None;
        aggregate.whitespace_derived = matches.iter().all(|n| n.whitespace_derived)
            && aggregate.whitespace_derived;
        aggregate.whitespace_candidate = matches.iter().all(|n| n.whitespace_candidate)
            && aggregate.whitespace_candidate;
        aggregates.push((trip_id, aggregate));
    }

    aggregates.sort_by(|(left, _), (right, _)| left.cmp(right));
    for (trip_id, aggregate) in aggregates.into_iter().rev() {
        let insert_at = first_positions
            .get(&trip_id)
            .copied()
            .unwrap_or(retained.len())
            .min(retained.len());
        retained.insert(insert_at, aggregate);
    }
    *notices = retained;
}

fn aggregate_stm047(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    use std::collections::BTreeMap;

    let mut first_positions: BTreeMap<String, usize> = BTreeMap::new();
    let mut grouped: BTreeMap<String, Vec<gtfs_core::Notice>> = BTreeMap::new();
    let mut retained = std::mem::take(notices);
    for (index, notice) in extract_indexed(&mut retained, |n| n.rule_id == "STM_047") {
        let trip_id = notice.entity_id.clone().unwrap_or_default();
        first_positions.entry(trip_id.clone()).or_insert(index);
        grouped.entry(trip_id).or_default().push(notice);
    }
    if grouped.is_empty() {
        *notices = retained;
        return;
    }

    let mut aggregates = Vec::with_capacity(grouped.len());
    for (trip_id, mut matches) in grouped {
        let mut aggregate = take_representative(&mut matches, resolver);
        let affected_rows = matches.len() + 1;
        let mut fields: Vec<String> = aggregate.field.clone().into_iter()
            .chain(matches.iter().filter_map(|notice| notice.field.clone()))
            .flat_map(|field| field.split('|').map(str::to_string).collect::<Vec<_>>())
            .collect();
        fields.sort_unstable();
        fields.dedup();
        aggregate.entity_type = gtfs_core::EntityType::Trip;
        aggregate.entity_id = Some(trip_id.clone());
        aggregate.scope_key = Some(trip_id.clone());
        aggregate.line = None;
        aggregate.field = (!fields.is_empty()).then(|| fields.join("|"));
        aggregate.observed_value = Some(affected_rows.to_string());
        aggregate.expected_value = Some("filled at timepoint=1".to_string());
        aggregate.message = format!(
            "For trip_id '{trip_id}', times are missing on {affected_rows} exact time point rows."
        );
        // Rows with a pickup/drop-off window: GTFS forbids the times there, so timepoint is wrong.
        let window_rows = std::iter::once(&aggregate)
            .chain(matches.iter())
            .filter(|n| n.details.as_ref().is_some_and(|d| d.contains_key("window")))
            .count();
        let window_variant = if window_rows == affected_rows {
            aggregate.expected_value = Some("timepoint=0 or empty".to_string());
            aggregate.message = format!(
                "For trip_id '{trip_id}', {affected_rows} rows have timepoint=1 and a pickup/drop-off window; arrival_time and departure_time are forbidden on these rows."
            );
            aggregate.remediation =
                "Set timepoint to 0 or leave it empty on rows with a pickup/drop-off window.".into();
            Some("flex_window")
        } else if window_rows > 0 {
            aggregate.remediation = "Provide the missing times on exact time points (timepoint=1). On rows with a pickup/drop-off window, set timepoint to 0 or leave it empty instead.".into();
            Some("mixed_window")
        } else {
            None
        };
        // Planner examples: the rows' stops, sequences, the time that is there and the missing
        // side, in stop order, at most 50 (the row details are replaced by the trip summary).
        let mut rows: Vec<&gtfs_core::NoticeDetails> = std::iter::once(&aggregate)
            .chain(matches.iter())
            .filter_map(|notice| notice.details.as_ref())
            .collect();
        rows.sort_by_key(|row| {
            row.get("stop_sequence")
                .and_then(|seq| seq.parse::<u64>().ok())
                .unwrap_or(u64::MAX)
        });
        let mut details = BTreeMap::new();
        details.insert("affected_rows".to_string(), affected_rows.to_string());
        for (i, row) in rows.iter().take(50).enumerate() {
            for key in ["stop_id", "stop_sequence", "arrival", "departure"] {
                if let Some(value) = row.get(key) {
                    details.insert(format!("example_{i}_{key}"), value.to_string());
                }
            }
            if let Some(variant) = row.get("message_variant") {
                let missing = variant.strip_prefix("missing_").unwrap_or(variant);
                details.insert(format!("example_{i}_missing"), missing.to_string());
            }
        }
        if let Some(variant) = window_variant {
            details.insert("message_variant".to_string(), variant.to_string());
        }
        aggregate.details = Some(details.into());
        aggregate.service_id = None;
        aggregate.whitespace_derived = matches.iter().all(|n| n.whitespace_derived)
            && aggregate.whitespace_derived;
        aggregate.whitespace_candidate = matches.iter().all(|n| n.whitespace_candidate)
            && aggregate.whitespace_candidate;
        aggregates.push((trip_id, aggregate));
    }

    aggregates.sort_by(|(left, _), (right, _)| left.cmp(right));
    for (trip_id, aggregate) in aggregates.into_iter().rev() {
        let insert_at = first_positions
            .get(&trip_id)
            .copied()
            .unwrap_or(retained.len())
            .min(retained.len());
        retained.insert(insert_at, aggregate);
    }
    *notices = retained;
}

fn aggregate_pth007(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    use std::collections::BTreeMap;

    let original_len = notices.len();
    let mut first_positions: BTreeMap<String, usize> = BTreeMap::new();
    let mut grouped: BTreeMap<String, Vec<gtfs_core::Notice>> = BTreeMap::new();
    let mut retained = std::mem::take(notices);
    for (index, notice) in extract_indexed(&mut retained, |n| n.rule_id == "PTH_007") {
        let pathway_id = notice.entity_id.clone().unwrap_or_default();
        first_positions.entry(pathway_id.clone()).or_insert(index);
        grouped.entry(pathway_id).or_default().push(notice);
    }
    if grouped.is_empty() {
        *notices = retained;
        return;
    }

    let mut aggregates = Vec::with_capacity(grouped.len());
    for (pathway_id, mut matches) in grouped {
        let mut aggregate = take_representative(&mut matches, resolver);
        let affected_rows = matches.len() + 1;
        aggregate.entity_type = gtfs_core::EntityType::Pathway;
        aggregate.entity_id = Some(pathway_id.clone());
        aggregate.scope_key = Some(pathway_id.clone());
        aggregate.line = None;
        aggregate.observed_value = Some(affected_rows.to_string());
        aggregate.expected_value = Some("positive integer seconds".to_string());
        aggregate.message = format!(
            "For pathway_id '{pathway_id}', traversal_time is invalid on {affected_rows} rows."
        );
        aggregate.details = Some({
            let mut details = BTreeMap::new();
            details.insert("affected_rows".to_string(), affected_rows.to_string());
            details.into()
        });
        aggregate.service_id = None;
        aggregate.whitespace_derived = matches.iter().all(|n| n.whitespace_derived)
            && aggregate.whitespace_derived;
        aggregate.whitespace_candidate = matches.iter().all(|n| n.whitespace_candidate)
            && aggregate.whitespace_candidate;
        aggregates.push((pathway_id, aggregate));
    }

    // Rebuild by original first occurrence instead of repeatedly inserting into the
    // middle of `retained`. A feed with many distinct pathway groups otherwise turns
    // this step into O(n²) vector shifting (mdb-3215 had 23,179 PTH_007 groups).
    let mut positioned: Vec<(usize, gtfs_core::Notice)> = aggregates
        .into_iter()
        .map(|(pathway_id, aggregate)| {
            (
                first_positions
                    .get(&pathway_id)
                    .copied()
                    .unwrap_or(original_len),
                aggregate,
            )
        })
        .collect();
    positioned.sort_unstable_by_key(|(position, _)| *position);

    let mut merged = Vec::with_capacity(retained.len() + positioned.len());
    let mut retained = retained.into_iter();
    let mut positioned = positioned.into_iter().peekable();
    for position in 0..original_len {
        if positioned
            .peek()
            .is_some_and(|(first_position, _)| *first_position == position)
        {
            merged.push(positioned.next().expect("PTH_007 aggregate missing").1);
        } else if let Some(notice) = retained.next() {
            merged.push(notice);
        }
    }
    *notices = merged;
}

fn aggregate_trp003(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "TRP_003");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    if matched.iter().any(|notice| {
        notice
            .details
            .as_ref()
            .and_then(|details| details.get("whitespace_join_file"))
            .is_some()
    }) {
        retained.extend(matched);
        *notices = retained;
        return;
    }

    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_trips = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    let mut missing_services: Vec<String> = aggregate.observed_value.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.observed_value.clone()))
        .collect();
    missing_services.sort_unstable();
    missing_services.dedup();
    missing_services.truncate(5);

    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("trips.txt".to_string());
    aggregate.line = None;
    aggregate.field = Some("service_id".to_string());
    aggregate.observed_value = Some(affected_trips.to_string());
    aggregate.expected_value = Some("service_id defined in calendar.txt or calendar_dates.txt".to_string());
    aggregate.message = format!(
        "In trips.txt, the service_id of {affected_trips} trips is not defined in the calendar."
    );
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_trips".to_string(), affected_trips.to_string());
        if !examples.is_empty() {
            details.insert("example_trips".to_string(), examples.join(", "));
        }
        if !missing_services.is_empty() {
            details.insert("example_service_ids".to_string(), missing_services.join(", "));
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(
        first_position.unwrap_or(retained.len()).min(retained.len()),
        aggregate,
    );
    *notices = retained;
}

/// TRP_026: one finding per calendar (`observed_value`, the raw service_id) instead of one per
/// trip. Every trip of an undated calendar is concerned, so the calendar is the thing to fix
/// (mdb-2727: 116,387 trips on 6,077 calendars). The finding stays on the calendar's first trip
/// in trips.txt (entity, scope, line); `affected_trips` and `instance_count` carry the trips for
/// the score, the agency distribution the trips' agencies. A calendar with a whitespace-join
/// trip keeps its trip findings: K7 declares those per trip.
fn aggregate_trp026(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    use std::collections::HashMap;

    /// A calendar's trips, read from the extracted list in place: moving 116,387 findings into
    /// per-calendar lists held both copies (mdb-2727).
    struct Group {
        first: usize,
        trips: usize,
        examples: Vec<String>,
        derived: bool,
        candidate: bool,
        joined: bool,
        distribution: gtfs_core::agency::AgencyDistribution,
    }
    let mut retained = std::mem::take(notices);
    let (first_position, extracted) = extract_first(&mut retained, |n| n.rule_id == "TRP_026");
    let Some(first_position) = first_position else {
        *notices = retained;
        return;
    };
    let joined = |n: &gtfs_core::Notice| {
        n.details.as_ref().and_then(|d| d.get("whitespace_join_file")).is_some()
    };
    let mut groups: Vec<Group> = Vec::new();
    let mut slot: HashMap<&str, usize> = HashMap::new();
    let mut group_of: Vec<u32> = Vec::with_capacity(extracted.len());
    for (i, notice) in extracted.iter().enumerate() {
        let service = notice.observed_value.as_deref().unwrap_or_default();
        let at = *slot.entry(service).or_insert_with(|| {
            groups.push(Group {
                first: i,
                trips: 0,
                examples: Vec::new(),
                derived: true,
                candidate: true,
                joined: false,
                distribution: Default::default(),
            });
            groups.len() - 1
        });
        group_of.push(at as u32);
        let group = &mut groups[at];
        group.trips += 1;
        if group.examples.len() < 10 {
            group.examples.extend(notice.entity_id.clone());
        }
        group.derived &= notice.whitespace_derived;
        group.candidate &= notice.whitespace_candidate;
        group.joined |= joined(notice);
        *group.distribution.entry(resolver.attribute_member(notice)).or_default() += 1;
    }
    drop(slot);
    // A calendar with a whitespace-join trip keeps all its findings; others keep the first.
    let mut kept: Vec<Vec<gtfs_core::Notice>> = groups.iter().map(|_| Vec::new()).collect();
    for (i, notice) in extracted.into_iter().enumerate() {
        let at = group_of[i] as usize;
        if groups[at].joined || groups[at].first == i {
            kept[at].push(notice);
        }
    }
    // K6 emits TRP_026 in one loop, so the findings sit together: the summaries go back as one
    // block where the first one was.
    let at = first_position.min(retained.len());
    let mut out: Vec<gtfs_core::Notice> = Vec::with_capacity(groups.len());
    for (group, mut members) in groups.into_iter().zip(kept) {
        if group.joined {
            out.append(&mut members);
            continue;
        }
        let trips = group.trips;
        // The calendar's first trip.
        let mut aggregate = members.pop().expect("a group has a first trip");
        aggregate.agency_distribution = Some(Box::new(group.distribution));
        if trips > 1 {
            let service = aggregate.observed_value.clone().unwrap_or_default();
            let first = aggregate.entity_id.clone().unwrap_or_default();
            aggregate.message = format!(
                "service_id '{service}' has no valid service date; its {trips} trips will never run, the first in trips.txt '{first}'."
            );
        }
        let details = aggregate.details.get_or_insert_with(Default::default);
        details.insert("affected_trips", trips.to_string());
        details.insert("example_trips", group.examples.join(","));
        if trips > 1 {
            details.insert("instance_count", trips.to_string());
        }
        aggregate.whitespace_derived = group.derived;
        aggregate.whitespace_candidate = group.candidate;
        out.push(aggregate);
    }
    retained.splice(at..at, out);
    *notices = retained;
}

/// True when `table` names a file that is in the archive but not in the GTFS specification.
/// GTFS neither lists such a table nor clearly forbids it: fields in tables it does not list "should
/// not be translated. However producers sometimes add extra fields that are outside the official
/// specification and these unofficial fields may be translated". Info is our reading of that.
fn is_unofficial_archive_table(table: &str, records: &EntityRecords) -> bool {
    let file = format!("{table}.txt");
    records.gtfs_jp_namespace_headers.contains_key(&file)
        && (!k1_parse::KNOWN_FILES.contains(&file.as_str())
            || k2::GTFS_JP_FILES.contains(&file.as_str()))
}

/// A translation of a column the file has but GTFS does not define is Info: "producers sometimes add
/// extra fields that are outside the official specification and these unofficial fields may be
/// translated". A column the file does not have stays Critical: the translation has no target.
fn relax_trn002(notices: &mut [gtfs_core::Notice], records: &EntityRecords) {
    if !notices.iter().any(|n| n.rule_id == "TRN_002") {
        return;
    }
    let table_at: rustc_hash::FxHashMap<u64, &str> =
        records.translations.iter().map(|t| (t.line, t.table_name.as_str())).collect();
    for notice in notices.iter_mut().filter(|n| n.rule_id == "TRN_002") {
        let headers = notice
            .line
            .and_then(|line| table_at.get(&line))
            .and_then(|table| records.gtfs_jp_namespace_headers.get(&format!("{table}.txt")));
        let field = notice.observed_value.as_deref().filter(|f| !f.is_empty());
        if !headers.zip(field).is_some_and(|(headers, field)| headers.iter().any(|h| h == field)) {
            continue;
        }
        notice.severity = gtfs_core::Severity::Bilgi;
        notice.message = "The translation is for a column that is not part of GTFS.".to_string();
        notice.remediation =
            "No change is needed if this is intentional; most GTFS consumers ignore these rows.".into();
        notice
            .details
            .get_or_insert_with(Default::default)
            .insert("message_variant".to_string(), "unofficial_field".to_string());
    }
}

/// One finding per feed. Rows that translate an unofficial file of the archive are Info; if any
/// other table name is wrong the finding is Critical and counts only those rows.
fn aggregate_trn001(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "TRN_001");
    if matched.is_empty() {
        *notices = retained;
        return;
    }

    let is_unofficial = |n: &gtfs_core::Notice| {
        n.observed_value.as_deref().is_some_and(|table| is_unofficial_archive_table(table, records))
    };
    let unofficial_only = matched.iter().all(is_unofficial);
    if !unofficial_only {
        matched.retain(|n| !is_unofficial(n));
    }

    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_rows = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.observed_value.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.observed_value.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("translations.txt".to_string());
    aggregate.line = None;
    aggregate.field = Some("table_name".to_string());
    aggregate.observed_value = Some(affected_rows.to_string());
    aggregate.expected_value = Some("supported GTFS table name".to_string());
    aggregate.message = format!(
        "In translations.txt, table_name is invalid on {affected_rows} rows."
    );
    if unofficial_only {
        aggregate.severity = gtfs_core::Severity::Bilgi;
        aggregate.expected_value = None;
        aggregate.message = format!(
            "In translations.txt, {affected_rows} rows translate a file that is not part of GTFS."
        );
        aggregate.remediation =
            "No change is needed if this is intentional; most GTFS consumers ignore these rows.".into();
    }
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_rows".to_string(), affected_rows.to_string());
        if !examples.is_empty() {
            details.insert("example_table_names".to_string(), examples.join(", "));
        }
        if unofficial_only {
            details.insert("message_variant".to_string(), "unofficial_file".to_string());
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(
        first_position.unwrap_or(retained.len()).min(retained.len()),
        aggregate,
    );
    *notices = retained;
}

fn aggregate_stp004(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "STP_004");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    if matched.first().is_some_and(|first| {
        matched.iter().any(|notice| {
            notice.whitespace_derived != first.whitespace_derived
                || notice.whitespace_candidate != first.whitespace_candidate
        })
    }) {
        retained.extend(matched);
        *notices = retained;
        return;
    }

    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_stops = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("stops.txt".to_string());
    aggregate.line = None;
    aggregate.observed_value = Some(affected_stops.to_string());
    aggregate.expected_value = Some("valid floating-point latitude".to_string());
    aggregate.message = format!(
        "In stops.txt, stop_lat is not numeric for {affected_stops} stops."
    );
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_stops".to_string(), affected_stops.to_string());
        if !examples.is_empty() {
            details.insert("example_stop_ids".to_string(), examples.join(", "));
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(
        first_position.unwrap_or(retained.len()).min(retained.len()),
        aggregate,
    );
    *notices = retained;
}

fn aggregate_stp005(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "STP_005");
    if matched.is_empty() {
        *notices = retained;
        return;
    }

    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_stops = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("stops.txt".to_string());
    aggregate.line = None;
    aggregate.observed_value = Some(affected_stops.to_string());
    aggregate.expected_value = Some("valid longitude in [-180, 180]".to_string());
    aggregate.message = format!(
        "In stops.txt, stop_lon is invalid or out of range for {affected_stops} stops."
    );
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_stops".to_string(), affected_stops.to_string());
        if !examples.is_empty() {
            details.insert("example_stop_ids".to_string(), examples.join(", "));
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(
        first_position.unwrap_or(retained.len()).min(retained.len()),
        aggregate,
    );
    *notices = retained;
}

fn aggregate_trf005(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "TRF_005");
    if matched.is_empty() {
        *notices = retained;
        return;
    }

    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_rows = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("transfers.txt".to_string());
    aggregate.line = None;
    aggregate.observed_value = Some(affected_rows.to_string());
    aggregate.expected_value = Some("non-negative integer seconds".to_string());
    aggregate.message = format!(
        "In transfers.txt, min_transfer_time is missing or invalid on {affected_rows} rows."
    );
    // Keep the representative row's planner context (stops, trips, type, time); add the summary.
    let details = aggregate.details.get_or_insert_with(Default::default);
    details.insert("affected_rows".to_string(), affected_rows.to_string());
    if !examples.is_empty() {
        details.insert("example_transfers".to_string(), examples.join(", "));
    }
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(
        first_position.unwrap_or(retained.len()).min(retained.len()),
        aggregate,
    );
    *notices = retained;
}

fn aggregate_pth012(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| {
        // Caused only by whitespace: K7 declares these under DQ_016, one by one.
        let joined = n.details.as_ref().and_then(|d| d.get("whitespace_join_file")).is_some();
        n.rule_id == "PTH_012" && !joined
    });
    if matched.is_empty() {
        *notices = retained;
        return;
    }

    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_platforms = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("pathways.txt".to_string());
    aggregate.line = None;
    aggregate.observed_value = Some(affected_platforms.to_string());
    aggregate.expected_value = Some("every platform reachable from an entrance".to_string());
    aggregate.message = format!(
        "In the pathways.txt graph, {affected_platforms} stops or platforms cannot be reached through an entrance."
    );
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_platforms".to_string(), affected_platforms.to_string());
        if !examples.is_empty() {
            details.insert("example_platforms".to_string(), examples.join(", "));
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(
        first_position.unwrap_or(retained.len()).min(retained.len()),
        aggregate,
    );
    *notices = retained;
}

fn aggregate_stp042(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "STP_042");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_stops = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    // Planner context: each example stop's written address (`example_<i>_url`).
    let urls: std::collections::HashMap<String, String> = matched
        .iter()
        .chain(std::iter::once(&aggregate))
        .filter_map(|n| Some((n.entity_id.clone()?, n.observed_value.clone()?)))
        .collect();
    let example_urls: Vec<String> = examples
        .iter()
        .map(|id| urls.get(id).cloned().unwrap_or_default())
        .collect();
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("stops.txt".to_string());
    aggregate.line = None;
    aggregate.observed_value = Some(affected_stops.to_string());
    aggregate.expected_value = Some("valid http/https URL".to_string());
    aggregate.message = format!("In stops.txt, stop_url is invalid for {affected_stops} stops.");
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_stops".to_string(), affected_stops.to_string());
        if !examples.is_empty() {
            details.insert("example_stop_ids".to_string(), examples.join(", "));
        }
        for (i, url) in example_urls.into_iter().enumerate() {
            if !url.is_empty() {
                details.insert(format!("example_{i}_url"), url);
            }
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(first_position.unwrap_or(retained.len()).min(retained.len()), aggregate);
    *notices = retained;
}

fn aggregate_stp032(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "STP_032");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_platforms = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("stops.txt".to_string());
    aggregate.line = None;
    aggregate.observed_value = Some(affected_platforms.to_string());
    aggregate.expected_value = Some("parent_station defined".to_string());
    aggregate.message = format!(
        "parent_station is missing for {affected_platforms} platforms linked to the pathway network."
    );
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_platforms".to_string(), affected_platforms.to_string());
        if !examples.is_empty() {
            details.insert("example_platforms".to_string(), examples.join(", "));
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(first_position.unwrap_or(retained.len()).min(retained.len()), aggregate);
    *notices = retained;
}

fn aggregate_trp005(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "TRP_005");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_trips = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    // Planner context: the invalid values as written (distinct, sorted, at most five).
    let mut values: Vec<String> = aggregate
        .observed_value
        .clone()
        .into_iter()
        .chain(
            matched
                .iter()
                .filter_map(|notice| notice.observed_value.clone()),
        )
        .collect();
    values.sort_unstable();
    values.dedup();
    values.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("trips.txt".to_string());
    aggregate.line = None;
    aggregate.observed_value = Some(affected_trips.to_string());
    aggregate.expected_value = Some("direction_id 0 or 1".to_string());
    aggregate.message = format!("In trips.txt, direction_id is invalid on {affected_trips} trips.");
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_trips".to_string(), affected_trips.to_string());
        if !examples.is_empty() {
            details.insert("example_trips".to_string(), examples.join(", "));
        }
        if !values.is_empty() {
            details.insert("example_values".to_string(), values.join(" | "));
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(first_position.unwrap_or(retained.len()).min(retained.len()), aggregate);
    *notices = retained;
}

/// Maximum number of trip examples in a finding grouped across trips (STM_021, STM_035).
const TRIP_GROUP_EXAMPLE_CAP: usize = 50;

/// STM_021 is a stops.txt problem: two different stops share one coordinate. K6 finds it on every
/// trip that runs between them, so one bad pair used to appear once per trip (one FlixBus pair:
/// 18 identical-looking rows that differed only in their monthly calendar). Reduce the findings to
/// one per unordered stop pair (A→B and B→A are the same record to fix).
fn aggregate_stm021(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    aggregate_across_trips(
        notices,
        resolver,
        "STM_021",
        |d| {
            let a = d.get("stop_a")?.clone();
            let b = d.get("stop_b")?.clone();
            Some(if a <= b { (a, b) } else { (b, a) })
        },
        &["stop_a", "stop_b", "stop_a_sequence", "stop_b_sequence"],
        |trips| format!("The same stop pair is used consecutively on {trips} trips."),
    );
}

/// STM_035: the same stop twice in a row is written in a route's stop pattern, so it repeats on
/// every trip of that pattern (corpus: 593,671 findings). One finding per route and stop: the
/// record to fix is that route's pattern, and the same terminal on two routes may be a deliberate
/// loop on one and an extra row on the other.
fn aggregate_stm035(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    aggregate_across_trips(
        notices,
        resolver,
        "STM_035",
        |d| Some((d.get("route_id")?.clone(), d.get("stop_id")?.clone())),
        &[
            "stop_a_sequence",
            "stop_b_sequence",
            "stop_a_departure",
            "stop_b_arrival",
        ],
        |trips| format!("The same stop is passed twice in a row on {trips} trips of this route."),
    );
}

/// Reduces a trip-level rule's findings to one per `key` (taken from the finding's `details`).
/// The representative is the first trip in trip_id/line order and keeps its own row context;
/// `affected_trips`, `affected_rows` and up to [`TRIP_GROUP_EXAMPLE_CAP`] `example_<i>_*` trips
/// (with `example_keys` copied) list where it occurs. Findings without a key are left as they are.
fn aggregate_across_trips(
    notices: &mut Vec<gtfs_core::Notice>,
    resolver: &AgencyResolver,
    rule_id: &str,
    key: impl Fn(&gtfs_core::NoticeDetails) -> Option<(String, String)>,
    example_keys: &[&str],
    message_suffix: impl Fn(usize) -> String,
) {
    let mut first_position = None;
    let mut groups: std::collections::BTreeMap<(String, String), Vec<gtfs_core::Notice>> =
        std::collections::BTreeMap::new();
    let mut retained = std::mem::take(notices);
    let matched = extract_indexed(&mut retained, |n| {
        n.rule_id == rule_id && n.details.as_ref().and_then(&key).is_some()
    });
    for (index, notice) in matched {
        // The extraction predicate guarantees a key.
        let Some(k) = notice.details.as_ref().and_then(&key) else {
            continue;
        };
        first_position.get_or_insert(index);
        groups.entry(k).or_default().push(notice);
    }
    if groups.is_empty() {
        *notices = retained;
        return;
    }
    let mut summaries = Vec::with_capacity(groups.len());
    for (_, mut group) in groups {
        group.sort_by(|a, b| {
            a.entity_id
                .cmp(&b.entity_id)
                .then_with(|| a.line.cmp(&b.line))
        });
        let mut trips: Vec<&str> = group
            .iter()
            .filter_map(|n| n.entity_id.as_deref())
            .collect();
        trips.dedup();
        let affected_trips = trips.len();
        let mut examples = std::collections::BTreeMap::new();
        for (i, row) in group.iter().take(TRIP_GROUP_EXAMPLE_CAP).enumerate() {
            let prefix = format!("example_{i}_");
            let Some(d) = row.details.as_ref() else {
                continue;
            };
            examples.insert(
                format!("{prefix}trip"),
                row.entity_id.clone().unwrap_or_default(),
            );
            examples.insert(
                format!("{prefix}line"),
                row.line.unwrap_or_default().to_string(),
            );
            for key in example_keys {
                if let Some(value) = d.get(key) {
                    examples.insert(format!("{prefix}{key}"), value.clone());
                }
            }
        }
        let rows = group.len();
        let mut summary = take_representative(&mut group, resolver);
        if affected_trips > 1 {
            summary.message = format!("{} {}", summary.message, message_suffix(affected_trips));
        }
        let mut details: std::collections::BTreeMap<String, String> = summary
            .details
            .as_ref()
            .map(|d| d.iter().map(|(k, v)| (k.to_string(), v.clone())).collect())
            .unwrap_or_default();
        details.insert("affected_trips".to_string(), affected_trips.to_string());
        details.insert("affected_rows".to_string(), rows.to_string());
        details.extend(examples);
        summary.details = Some(details.into());
        summaries.push(summary);
    }
    let at = first_position.unwrap_or(retained.len()).min(retained.len());
    retained.splice(at..at, summaries);
    *notices = retained;
}

/// Maximum number of row examples in the STM_022 feed summary.
const STM022_EXAMPLE_CAP: usize = 50;
/// Maximum number of distinct invalid values listed in the STM_022 feed summary.
const STM022_VALUE_CAP: usize = 10;

/// Row examples and the invalid-value distribution for the STM_022 feed summary.
///
/// Examples (`example_<i>_*`) are taken round-robin over trips in trip_id/line order: each trip
/// gives its first invalid row before any trip gives a second, up to [`STM022_EXAMPLE_CAP`].
/// Each carries the trip, line, written value and the row's stop context (`stop_id`,
/// `stop_sequence`, `arrival`, `departure`). `value_<i>` / `value_<i>_count` list the distinct
/// written values by frequency, so a planner sees whether one setting causes every row.
fn stm022_row_examples(
    representative: &gtfs_core::Notice,
    rest: &[gtfs_core::Notice],
) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let all: Vec<&gtfs_core::Notice> = std::iter::once(representative).chain(rest.iter()).collect();

    let mut values: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for notice in &all {
        *values
            .entry(notice.observed_value.as_deref().unwrap_or(""))
            .or_default() += 1;
    }
    let mut values: Vec<(&str, usize)> = values.into_iter().collect();
    values.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    for (i, (value, count)) in values.into_iter().take(STM022_VALUE_CAP).enumerate() {
        out.insert(format!("value_{i}"), value.to_string());
        out.insert(format!("value_{i}_count"), count.to_string());
    }

    let mut rows: Vec<&gtfs_core::Notice> = all
        .into_iter()
        .filter(|notice| notice.entity_id.is_some() && notice.line.is_some())
        .collect();
    rows.sort_by(|a, b| {
        a.entity_id
            .cmp(&b.entity_id)
            .then_with(|| a.line.cmp(&b.line))
    });
    let mut by_trip: Vec<Vec<&gtfs_core::Notice>> = Vec::new();
    for row in rows {
        match by_trip.last_mut() {
            Some(group) if group[0].entity_id == row.entity_id => group.push(row),
            _ => by_trip.push(vec![row]),
        }
    }
    let mut index = 0;
    let mut round = 0;
    'rounds: loop {
        let mut took_any = false;
        for group in &by_trip {
            let Some(row) = group.get(round) else {
                continue;
            };
            took_any = true;
            let prefix = format!("example_{index}_");
            out.insert(
                format!("{prefix}trip"),
                row.entity_id.clone().unwrap_or_default(),
            );
            out.insert(
                format!("{prefix}line"),
                row.line.unwrap_or_default().to_string(),
            );
            if let Some(value) = row.observed_value.as_ref() {
                out.insert(format!("{prefix}observed"), value.clone());
            }
            if let Some(details) = row.details.as_ref() {
                for (key, value) in details.iter() {
                    out.insert(format!("{prefix}{key}"), value.to_string());
                }
            }
            index += 1;
            if index == STM022_EXAMPLE_CAP {
                break 'rounds;
            }
        }
        if !took_any {
            break;
        }
        round += 1;
    }
    out
}

fn aggregate_stm022(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "STM_022");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregate = take_representative(&mut matched, resolver);
    // Before the representative loses its trip and line below.
    let row_examples = stm022_row_examples(&aggregate, &matched);
    let affected_rows = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("stop_times.txt".to_string());
    aggregate.line = None;
    aggregate.observed_value = Some(affected_rows.to_string());
    aggregate.expected_value = Some("timepoint 0 or 1".to_string());
    aggregate.message = format!("In stop_times.txt, timepoint is invalid on {affected_rows} rows.");
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_rows".to_string(), affected_rows.to_string());
        if !examples.is_empty() {
            details.insert("example_trips".to_string(), examples.join(", "));
        }
        details.extend(row_examples);
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(first_position.unwrap_or(retained.len()).min(retained.len()), aggregate);
    *notices = retained;
}

fn aggregate_frq007(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "FRQ_007");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_trips = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.entity_id.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("frequencies.txt".to_string());
    aggregate.line = None;
    aggregate.field = Some("exact_times".to_string());
    aggregate.observed_value = Some(affected_trips.to_string());
    aggregate.expected_value = Some("exact_times 0 or 1".to_string());
    aggregate.message = format!("In frequencies.txt, exact_times is invalid on {affected_trips} trips.");
    // Keep the representative row's planner context (period, headway); add the summary.
    let details = aggregate.details.get_or_insert_with(Default::default);
    details.insert("affected_trips".to_string(), affected_trips.to_string());
    if !examples.is_empty() {
        details.insert("example_trips".to_string(), examples.join(", "));
    }
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(first_position.unwrap_or(retained.len()).min(retained.len()), aggregate);
    *notices = retained;
}

fn aggregate_trf019(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "TRF_019");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_transfers = matched.len() + 1;
    let mut examples: Vec<String> = aggregate.observed_value.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.observed_value.clone()))
        .collect();
    examples.sort_unstable();
    examples.dedup();
    examples.truncate(5);
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("transfers.txt".to_string());
    aggregate.line = None;
    aggregate.field = Some("route_type".to_string());
    aggregate.observed_value = Some(affected_transfers.to_string());
    aggregate.expected_value = Some("same route_type for from_trip_id and to_trip_id".to_string());
    aggregate.message = format!("In transfers.txt, route_type does not match on {affected_transfers} in-seat transfers.");
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_transfers".to_string(), affected_transfers.to_string());
        if !examples.is_empty() {
            details.insert("example_route_types".to_string(), examples.join(", "));
        }
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(first_position.unwrap_or(retained.len()).min(retained.len()), aggregate);
    *notices = retained;
}

fn aggregate_cal008(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut groups: std::collections::BTreeMap<String, Vec<gtfs_core::Notice>> =
        std::collections::BTreeMap::new();
    let mut retained = std::mem::take(notices);
    let mut first_position = None;
    for (index, notice) in extract_indexed(&mut retained, |n| n.rule_id == "CAL_008") {
        let date = notice.observed_value.clone().unwrap_or_default();
        first_position.get_or_insert(index);
        groups.entry(date).or_default().push(notice);
    }
    if groups.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregates = Vec::with_capacity(groups.len());
    for (end_date, mut matches) in groups {
        let mut aggregate = take_representative(&mut matches, resolver);
        let affected_services = matches.len() + 1;
        // Days left is the same for every calendar ending on this date; read it before rewriting.
        let days_left = aggregate
            .details
            .as_ref()
            .and_then(|d| d.get("days_left").cloned());
        let mut examples: Vec<String> = aggregate.entity_id.clone().into_iter()
            .chain(matches.iter().filter_map(|notice| notice.entity_id.clone()))
            .collect();
        examples.sort_unstable();
        examples.dedup();
        // Every calendar ending on this date, so the planner context counts all their trips.
        let services = examples.join(",");
        examples.truncate(5);
        aggregate.entity_type = gtfs_core::EntityType::Feed;
        aggregate.entity_id = None;
        aggregate.scope_key = None;
        aggregate.file = Some("calendar.txt".to_string());
        aggregate.line = None;
        aggregate.field = Some("end_date".to_string());
        aggregate.observed_value = Some(end_date.clone());
        aggregate.message = format!(
            "In calendar.txt, the end_date of {affected_services} services ends on {end_date}."
        );
        aggregate.details = Some({
            let mut details = std::collections::BTreeMap::new();
            details.insert("affected_services".to_string(), affected_services.to_string());
            if !examples.is_empty() {
                details.insert("example_services".to_string(), examples.join(", "));
            }
            details.insert("services".to_string(), services.clone());
            if let Some(days) = &days_left {
                details.insert("days_left".to_string(), days.clone());
            }
            details.into()
        });
        aggregate.service_id = None;
        aggregate.whitespace_derived = matches.iter().all(|n| n.whitespace_derived)
            && aggregate.whitespace_derived;
        aggregate.whitespace_candidate = matches.iter().all(|n| n.whitespace_candidate)
            && aggregate.whitespace_candidate;
        aggregates.push((end_date, aggregate));
    }
    // The report keeps one CAL_008 per feed, the first here: the earliest end date. It names the
    // later ones, whose own summaries are dropped.
    if let Some(((_, first), later)) = aggregates.split_first_mut() {
        if let Some((last_end_date, _)) = later.last() {
            let services = |n: &gtfs_core::Notice| -> usize {
                let count = n.details.as_ref().and_then(|d| d.get("affected_services"));
                count.and_then(|c| c.parse().ok()).unwrap_or(1)
            };
            let total: usize = later.iter().map(|(_, n)| services(n)).sum();
            let dates: Vec<String> =
                later.iter().take(10).map(|(date, n)| format!("{date}:{}", services(n))).collect();
            let details = first.details.get_or_insert_with(Default::default);
            details.insert("later_services", total.to_string());
            details.insert("later_end_dates", dates.join(","));
            details.insert("last_end_date", last_end_date.clone());
        }
    }
    let at = first_position.unwrap_or(retained.len()).min(retained.len());
    retained.splice(at..at, aggregates.into_iter().map(|(_, aggregate)| aggregate));
    *notices = retained;
}

/// CLD_006/CLD_007 findings a feed may have before one summary replaces them.
const CALENDAR_EXCEPTION_FINDINGS: usize = 100;

/// CLD_006 and CLD_007 judge one calendar each. In a feed where more than
/// [`CALENDAR_EXCEPTION_FINDINGS`] calendars are concerned, that is how the feed is built rather
/// than a list of calendars to fix, so each rule gives one summary (mdb-2898: 112,450 findings,
/// 110 MB of JSON). `details.services` holds every calendar for [`annotate_calendar_usage`];
/// [`drop_calendar_exception_lists`] removes it afterwards.
fn aggregate_calendar_exceptions(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    for rule in ["CLD_006", "CLD_007"] {
        if notices.iter().filter(|n| n.rule_id == rule).count() <= CALENDAR_EXCEPTION_FINDINGS {
            continue;
        }
        let (first_position, mut matched) = extract_first(notices, |n| n.rule_id == rule);
        // The calendar with the most exceptions first; equal ones by service_id.
        let mut services: Vec<(u32, String)> = matched
            .iter()
            .map(|n| {
                let observed = n.observed_value.as_deref().unwrap_or_default();
                let count = observed.split(' ').next().and_then(|c| c.parse().ok()).unwrap_or(0);
                (count, n.entity_id.clone().unwrap_or_default())
            })
            .collect();
        services.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let total = services.len();
        let (max, top) = services[0].clone();
        let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
        let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);

        let mut summary = take_representative(&mut matched, resolver);
        summary.entity_type = gtfs_core::EntityType::Feed;
        summary.entity_id = None;
        summary.scope_key = None;
        summary.service_id = None;
        summary.observed_value = Some(total.to_string());
        summary.expected_value = None;
        summary.message = if rule == "CLD_006" {
            format!("{total} services have more than 60 exception days each; '{top}' has the most, {max}.")
        } else {
            format!("{total} services define special days for more than half of their active days; '{top}' has the most, {max}.")
        };
        let ids: Vec<&str> = services.iter().map(|(_, id)| id.as_str()).collect();
        let details = summary.details.get_or_insert_with(Default::default);
        details.insert("message_variant", "feed_summary");
        details.insert("affected_services", total.to_string());
        details.insert("instance_count", total.to_string());
        details.insert("max_exceptions", max.to_string());
        details.insert("max_service", top.clone());
        details.insert("example_services", ids[..ids.len().min(5)].join(", "));
        details.insert("services", ids.join(","));
        summary.whitespace_derived = whitespace_derived;
        summary.whitespace_candidate = whitespace_candidate;
        let at = first_position.unwrap_or(notices.len()).min(notices.len());
        notices.insert(at, summary);
    }
}

/// The full calendar list only serves the usage counts; the report keeps the examples.
fn drop_calendar_exception_lists(notices: &mut [gtfs_core::Notice]) {
    for notice in notices.iter_mut().filter(|n| n.rule_id == "CLD_006" || n.rule_id == "CLD_007") {
        if let Some(details) = notice.details.as_mut() {
            details.remove("services");
        }
    }
}

/// Routes without a description or web page, or with a repeated name, that keep their own finding,
/// however few routes the feed has.
const ROUTE_TEXT_FINDINGS: usize = 5;

/// DQ_003 and DQ_004 judge one route each. Where at least nine of ten routes lack the field, the
/// feed does not use it: one summary says so. A few routes left out keep their own findings.
fn aggregate_missing_route_texts(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let routes = records.routes.iter().filter(|route| !route.route_id.is_empty()).count();
    for rule in ["DQ_003", "DQ_004"] {
        let missing = notices.iter().filter(|n| n.rule_id == rule).count();
        if missing <= ROUTE_TEXT_FINDINGS || missing * 10 < routes * 9 {
            continue;
        }
        let (first_position, mut matched) = extract_first(notices, |n| n.rule_id == rule);
        let examples: Vec<String> =
            matched.iter().take(5).filter_map(|n| n.entity_id.clone()).collect();
        let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
        let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);

        let mut summary = take_representative(&mut matched, resolver);
        summary.entity_type = gtfs_core::EntityType::Feed;
        summary.entity_id = None;
        summary.scope_key = None;
        summary.line = None;
        summary.observed_value = Some(missing.to_string());
        summary.message = if rule == "DQ_003" {
            format!("route_desc is empty on {missing} of {routes} routes; riders get no extra information about them.")
        } else {
            format!("route_url is empty on {missing} of {routes} routes; riders cannot be sent to their web pages.")
        };
        let details = summary.details.get_or_insert_with(Default::default);
        details.insert("message_variant", "feed_summary");
        details.insert("affected_routes", missing.to_string());
        details.insert("total_routes", routes.to_string());
        details.insert("instance_count", missing.to_string());
        details.insert("example_routes", examples.join(","));
        summary.whitespace_derived = whitespace_derived;
        summary.whitespace_candidate = whitespace_candidate;
        let at = first_position.unwrap_or(notices.len()).min(notices.len());
        notices.insert(at, summary);
    }
}

/// RTS_022 judges one route each. Where the long name of at least nine of ten routes repeats the
/// short name, the feed writes its names that way: one summary with an example says so. Fewer
/// routes keep their own findings, which name them.
fn aggregate_repeated_route_names(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let repeated = notices.iter().filter(|n| n.rule_id == "RTS_022").count();
    let routes = records.routes.iter().filter(|route| !route.route_id.is_empty()).count();
    if repeated <= ROUTE_TEXT_FINDINGS || repeated * 10 < routes * 9 {
        return;
    }
    let (first_position, mut matched) = extract_first(notices, |n| n.rule_id == "RTS_022");
    // The first such route of the file is the example.
    matched.sort_by_key(|n| n.line);
    let names: rustc_hash::FxHashMap<_, (&str, &str)> = records
        .routes
        .iter()
        .map(|r| {
            let short = r.route_short_name.as_deref().unwrap_or_default();
            (Some(r.line), (short, r.route_long_name.as_deref().unwrap_or_default()))
        })
        .collect();
    let of = |n: &gtfs_core::Notice| names.get(&n.line).copied().unwrap_or_default();
    let same = matched
        .iter()
        .filter(|n| {
            let (short, long) = of(n);
            short.to_lowercase() == long.to_lowercase()
        })
        .count();
    let examples: Vec<String> =
        matched.iter().take(5).filter_map(|n| n.entity_id.clone()).collect();
    let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
    let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);

    let mut summary = take_representative(&mut matched, resolver);
    let (short, long) = of(&summary);
    let example = summary.entity_id.take().unwrap_or_default();
    summary.message = format!(
        "The long name of {repeated} of {routes} routes contains the short name; on {same} of them the two names are the same (e.g. route '{example}': '{short}' / '{long}')."
    );
    summary.remediation = gtfs_core::intern_notice_text(
        "Describe the route in route_long_name without its short name; where the two names are the same, leave route_long_name empty.",
    );
    summary.entity_type = gtfs_core::EntityType::Feed;
    summary.scope_key = None;
    summary.line = None;
    summary.observed_value = Some(repeated.to_string());
    let details = summary.details.get_or_insert_with(Default::default);
    details.insert("message_variant", "feed_summary");
    details.insert("affected_routes", repeated.to_string());
    details.insert("total_routes", routes.to_string());
    details.insert("same_names", same.to_string());
    details.insert("instance_count", repeated.to_string());
    details.insert("example_route_id", example);
    details.insert("example_short_name", short.to_string());
    details.insert("example_long_name", long.to_string());
    details.insert("example_routes", examples.join(","));
    summary.whitespace_derived = whitespace_derived;
    summary.whitespace_candidate = whitespace_candidate;
    let at = first_position.unwrap_or(notices.len()).min(notices.len());
    notices.insert(at, summary);
}

/// CAL_011 findings a feed may have before one summary replaces them.
const UNUSED_CALENDAR_FINDINGS: usize = 100;

/// CAL_011 judges one calendar each. Where more than [`UNUSED_CALENDAR_FINDINGS`] have no trip, the
/// export writes calendars that nothing uses: one summary says so. A calendar that only looks
/// unused because of padding in its id keeps its own finding, which K7 attributes to the padding.
fn aggregate_unused_calendars(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let unused = |n: &gtfs_core::Notice| {
        n.rule_id == "CAL_011"
            && n.details.as_ref().is_none_or(|details| details.get("whitespace_join_file").is_none())
    };
    let count = notices.iter().filter(|n| unused(n)).count();
    if count <= UNUSED_CALENDAR_FINDINGS {
        return;
    }
    let (first_position, mut matched) = extract_first(notices, unused);
    let examples: Vec<String> = matched.iter().take(5).filter_map(|n| n.entity_id.clone()).collect();
    let calendars = records.calendars.iter().filter(|c| !c.service_id.is_empty()).count();
    let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
    let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);
    let mut summary = take_representative(&mut matched, resolver);
    let example = examples.first().cloned().unwrap_or_default();
    summary.message = format!("{count} of {calendars} calendars are not used by any trip (e.g. '{example}').");
    summary.remediation = gtfs_core::intern_notice_text("Export only the calendars that trips use.");
    summary.entity_type = gtfs_core::EntityType::Feed;
    summary.entity_id = None;
    summary.scope_key = None;
    summary.line = None;
    summary.observed_value = Some(count.to_string());
    let details = summary.details.get_or_insert_with(Default::default);
    details.insert("message_variant", "feed_summary");
    details.insert("affected_services", count.to_string());
    details.insert("total_services", calendars.to_string());
    details.insert("instance_count", count.to_string());
    details.insert("example_service", example);
    details.insert("example_services", examples.join(", "));
    summary.whitespace_derived = whitespace_derived;
    summary.whitespace_candidate = whitespace_candidate;
    let at = first_position.unwrap_or(notices.len()).min(notices.len());
    notices.insert(at, summary);
}

/// RTS_030 judges one route each, but using extended route types is one choice of the feed: more
/// than a few routes give one summary with the most common types.
fn aggregate_extended_route_types(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let count = notices.iter().filter(|n| n.rule_id == "RTS_030").count();
    if count <= ROUTE_TEXT_FINDINGS {
        return;
    }
    let (first_position, mut matched) = extract_first(notices, |n| n.rule_id == "RTS_030");
    let mut types: std::collections::BTreeMap<String, usize> = Default::default();
    for n in &matched {
        *types.entry(n.observed_value.clone().unwrap_or_default()).or_default() += 1;
    }
    let mut types: Vec<(String, usize)> = types.into_iter().collect();
    types.sort_by_key(|(_, routes)| std::cmp::Reverse(*routes));
    let examples: Vec<String> = matched.iter().take(5).filter_map(|n| n.entity_id.clone()).collect();
    let routes = records.routes.iter().filter(|route| !route.route_id.is_empty()).count();
    let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
    let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);
    let mut summary = take_representative(&mut matched, resolver);
    let list = types.iter().take(5).map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(", ");
    summary.message = format!("{count} of {routes} routes use extended (HVT) route types outside the core GTFS enum (most often {list}).");
    summary.entity_type = gtfs_core::EntityType::Feed;
    summary.entity_id = None;
    summary.scope_key = None;
    summary.line = None;
    summary.observed_value = Some(count.to_string());
    let details = summary.details.get_or_insert_with(Default::default);
    details.insert("message_variant", "feed_summary");
    details.insert("affected_routes", count.to_string());
    details.insert("total_routes", routes.to_string());
    details.insert("instance_count", count.to_string());
    details.insert("route_types", list);
    details.insert("type_count", types.len().to_string());
    details.insert("example_routes", examples.join(","));
    summary.whitespace_derived = whitespace_derived;
    summary.whitespace_candidate = whitespace_candidate;
    let at = first_position.unwrap_or(notices.len()).min(notices.len());
    notices.insert(at, summary);
}

/// Short trips that keep their own finding, however few trips the feed has.
const SHORT_TRIP_FINDINGS: usize = 5;

/// STM_029 judges one trip each. Where at least nine of ten trips are too short, the feed has one
/// fault, usually an arrival at the last stop copied from the first departure: one summary with
/// an example says so. Fewer short trips keep their own findings, which name them.
fn aggregate_short_trips(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let short = notices.iter().filter(|n| n.rule_id == "STM_029").count();
    let trips = records.trips.iter().filter(|trip| !trip.trip_id.is_empty()).count();
    if short <= SHORT_TRIP_FINDINGS || short * 10 < trips * 9 {
        return;
    }
    let (first_position, mut matched) = extract_first(notices, |n| n.rule_id == "STM_029");
    // The first short trip of the file is the example, so every run names the same one.
    matched.sort_by_key(|n| n.line);
    let detail = |n: &gtfs_core::Notice, key: &str| {
        n.details.as_ref().and_then(|d| d.get(key)).map(|v| v.to_string()).unwrap_or_default()
    };
    let same = matched.iter().filter(|n| detail(n, "duration_seconds") == "0").count();
    let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
    let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);

    let mut summary = take_representative(&mut matched, resolver);
    let (dep, arr) = (detail(&summary, "first_departure"), detail(&summary, "last_arrival"));
    let example = summary.entity_id.take().unwrap_or_default();
    let limit: String =
        summary.expected_value.iter().flat_map(|v| v.chars()).filter(char::is_ascii_digit).collect();
    summary.message = format!(
        "{short} of {trips} trips take less than {limit} seconds from the first to the last stop; {same} of them end at the time they start (e.g. trip '{example}': {dep} → {arr})."
    );
    summary.remediation = gtfs_core::intern_notice_text(
        "Give the last stop of each trip its real arrival time; it is often a copy of the first departure time.",
    );
    summary.entity_type = gtfs_core::EntityType::Feed;
    summary.scope_key = None;
    summary.line = None;
    summary.observed_value = Some(short.to_string());
    let details = summary.details.get_or_insert_with(Default::default);
    details.insert("message_variant", "feed_summary");
    details.insert("affected_trips", short.to_string());
    details.insert("total_trips", trips.to_string());
    details.insert("same_time_trips", same.to_string());
    details.insert("min_seconds", limit);
    details.insert("instance_count", short.to_string());
    details.insert("example_trip_id", example);
    summary.whitespace_derived = whitespace_derived;
    summary.whitespace_candidate = whitespace_candidate;
    let at = first_position.unwrap_or(notices.len()).min(notices.len());
    notices.insert(at, summary);
}

/// Shapes with one distance at every point that keep their own finding, however few shapes the
/// feed has.
const UNFILLED_SHAPE_FINDINGS: usize = 5;

/// SHP_028 judges one shape each. Where at least nine of ten shapes carry one value at every point,
/// `shape_dist_traveled` was never filled in: one summary with an example says so. Shapes whose
/// distance stands still only in places keep their own findings, which name them.
fn aggregate_unfilled_shape_distances(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let found = notices.iter().filter(|n| n.rule_id == "SHP_028").count();
    let shapes = records.shape_interns.len().saturating_sub(1);
    // Before the points are read: there can be 70 million.
    if found <= UNFILLED_SHAPE_FINDINGS || found * 10 < shapes * 9 {
        return;
    }
    // Per shape: its first distance, or none once another value was seen.
    let mut single: Vec<Option<Option<f64>>> = vec![None; shapes + 1];
    for (point, dist) in records.shapes.iter_with_dist() {
        let Some(dist) = dist else { continue };
        let seen = &mut single[point.shape_idx() as usize];
        match *seen {
            None => *seen = Some(Some(dist)),
            Some(Some(first)) if first != dist => *seen = Some(None),
            _ => {}
        }
    }
    // In the order of the file, so every run names the same example.
    let order: rustc_hash::FxHashMap<&str, usize> = (1..=shapes)
        .filter(|&i| matches!(single[i], Some(Some(_))))
        .map(|i| (records.shape_interns.id_at(i as u32), i))
        .collect();
    let place = |n: &gtfs_core::Notice| n.entity_id.as_deref().and_then(|id| order.get(id)).copied();
    let unfilled =
        notices.iter().filter(|n| n.rule_id == "SHP_028" && place(n).is_some()).count();
    if unfilled * 10 < shapes * 9 {
        return;
    }
    let (first_position, mut matched) =
        extract_first(notices, |n| n.rule_id == "SHP_028" && place(n).is_some());
    matched.sort_by_key(|n| place(n));
    let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
    let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);

    let mut summary = take_representative(&mut matched, resolver);
    let example = summary.entity_id.take().unwrap_or_default();
    let dist = summary
        .details
        .as_ref()
        .and_then(|d| d.get("dist"))
        .map(|v| v.to_string())
        .unwrap_or_default();
    summary.message = format!(
        "In {unfilled} of {shapes} shapes, shape_dist_traveled has the same value at every point (e.g. shape '{example}': {dist}); the column does not look filled in."
    );
    summary.remediation = gtfs_core::intern_notice_text(
        "Write the distance along the shape at each point, or leave shape_dist_traveled empty in shapes.txt and stop_times.txt.",
    );
    summary.entity_type = gtfs_core::EntityType::Feed;
    summary.scope_key = None;
    summary.observed_value = Some(unfilled.to_string());
    let details = summary.details.get_or_insert_with(Default::default);
    details.insert("message_variant", "feed_summary");
    details.insert("affected_shapes", unfilled.to_string());
    details.insert("total_shapes", shapes.to_string());
    details.insert("instance_count", unfilled.to_string());
    details.insert("example_shape_id", example.clone());
    details.insert("example_shapes", example);
    summary.whitespace_derived = whitespace_derived;
    summary.whitespace_candidate = whitespace_candidate;
    let at = first_position.unwrap_or(notices.len()).min(notices.len());
    notices.insert(at, summary);
}

/// SHP_028 or SHP_012 findings a feed may have before one common cause replaces them.
const SHAPE_CAUSE_FINDINGS: usize = 5;
/// A shape this far (km) from every stop of the feed is not drawn badly; it is in the wrong place.
const MISPLACED_SHAPE_KM: f64 = 100.0;

/// The box (min lat, max lat, min lon, max lon) around points.
#[derive(Clone, Copy)]
struct GeoBox(f64, f64, f64, f64);

impl GeoBox {
    const EMPTY: GeoBox = GeoBox(f64::MAX, f64::MIN, f64::MAX, f64::MIN);

    fn add(&mut self, lat: f64, lon: f64) {
        self.0 = self.0.min(lat);
        self.1 = self.1.max(lat);
        self.2 = self.2.min(lon);
        self.3 = self.3.max(lon);
    }

    /// Lower bound of the distance (km) between any point of one box and any point of the other.
    fn gap_km(&self, other: &GeoBox) -> f64 {
        if self.0 > self.1 || other.0 > other.1 {
            return 0.0;
        }
        let lat = (self.0 - other.1).max(other.0 - self.1).max(0.0);
        let lon = (self.2 - other.3).max(other.2 - self.3).max(0.0);
        let lon = lon.min((360.0 - (self.3.max(other.3) - self.2.min(other.2))).max(0.0));
        let widest = self.0.abs().max(self.1.abs()).max(other.0.abs()).max(other.1.abs()).min(90.0);
        lat.hypot(lon * widest.to_radians().cos()) * 111.19
    }
}

/// SHP_012 judges one shape each. Where at least nine of ten used shapes lie far from every stop,
/// the coordinates of shapes.txt are wrong as a whole (mdb-2666: 753 shapes in the Atlantic, the
/// stops in Milan): one summary with an example says so. GEO_009 and SHP_014 measured the same
/// shapes from the stop and from the end of the line, so their findings on these shapes go too.
fn aggregate_misplaced_shapes(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let far = notices.iter().filter(|n| n.rule_id == "SHP_012").count();
    if far <= SHAPE_CAUSE_FINDINGS {
        return;
    }
    let trips = &records.trip_interns;
    let used: rustc_hash::FxHashSet<&str> =
        records.trips.iter().filter_map(|t| trips.shape_id(t)).filter(|id| !id.is_empty()).collect();
    if far * 10 < used.len() * 9 {
        return;
    }
    let mut stops = GeoBox::EMPTY;
    for (lat, lon) in records.stops.iter().filter_map(|s| s.stop_lat.zip(s.stop_lon)) {
        if lat.abs() >= 0.1 || lon.abs() >= 0.1 {
            stops.add(lat, lon);
        }
    }
    let mut boxes = vec![GeoBox::EMPTY; records.shape_interns.len()];
    for point in records.shapes.iter() {
        if let Some((lat, lon)) = point.shape_pt_lat().zip(point.shape_pt_lon()) {
            boxes[point.shape_idx() as usize].add(lat, lon);
        }
    }
    let misplaced: rustc_hash::FxHashMap<&str, f64> = (1..boxes.len())
        .map(|i| (records.shape_interns.id_at(i as u32), boxes[i].gap_km(&stops)))
        .filter(|&(_, km)| km >= MISPLACED_SHAPE_KM)
        .collect();
    let gap = |n: &gtfs_core::Notice| n.entity_id.as_deref().and_then(|id| misplaced.get(id)).copied();
    let count = notices.iter().filter(|n| n.rule_id == "SHP_012" && gap(n).is_some()).count();
    if count <= SHAPE_CAUSE_FINDINGS || count * 10 < used.len() * 9 {
        return;
    }
    let (first_position, mut matched) =
        extract_first(notices, |n| n.rule_id == "SHP_012" && gap(n).is_some());
    let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
    let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);
    let nearest = matched.iter().filter_map(gap).fold(f64::MAX, f64::min);
    let mut stops_concerned = 0usize;
    let mut summary = take_representative(&mut matched, resolver);
    let example = summary.entity_id.take().unwrap_or_default();
    notices.retain(|n| match n.rule_id.as_str() {
        "SHP_014" => gap(n).is_none(),
        "GEO_009" => {
            let on_misplaced = n
                .details
                .as_ref()
                .and_then(|d| d.get("shape_id"))
                .is_some_and(|id| misplaced.contains_key(id.as_str()));
            stops_concerned += usize::from(on_misplaced);
            !on_misplaced
        }
        _ => true,
    });
    let total = used.len();
    summary.message = format!(
        "{count} of the {total} shapes that trips use lie at least {nearest:.0} km from every stop (e.g. shape '{example}'); the coordinates in shapes.txt look wrongly converted."
    );
    summary.remediation = gtfs_core::intern_notice_text(
        "Export shape_pt_lat and shape_pt_lon again as WGS84 degrees, in the same coordinate system as stops.txt.",
    );
    summary.entity_type = gtfs_core::EntityType::Feed;
    summary.scope_key = None;
    summary.observed_value = Some(count.to_string());
    let details = summary.details.get_or_insert_with(Default::default);
    details.insert("message_variant", "feed_summary");
    details.insert("affected_shapes", count.to_string());
    details.insert("total_shapes", total.to_string());
    details.insert("affected_stops", stops_concerned.to_string());
    details.insert("nearest_km", format!("{nearest:.0}"));
    details.insert("instance_count", count.to_string());
    details.insert("example_shape_id", example.clone());
    details.insert("example_shapes", example);
    summary.whitespace_derived = whitespace_derived;
    summary.whitespace_candidate = whitespace_candidate;
    let at = first_position.unwrap_or(notices.len()).min(notices.len());
    notices.insert(at, summary);
}

/// The largest power of ten that every value is a multiple of (1000 to 0.000001).
fn decimal_step(values: &[f64]) -> Option<f64> {
    (-3..=6).map(|digits| 10f64.powi(digits)).find_map(|scale| {
        values
            .iter()
            .all(|v| {
                let scaled = v * scale;
                (scaled - scaled.round()).abs() < 1e-4
            })
            .then(|| 1.0 / scale)
    })
}

/// SHP_028 judges one shape each. Where the distances are written in steps longer than the space
/// between the points (kilometres with two decimals: 10 m), neighbouring points must share a value.
/// If that explains at least nine of ten findings, one summary with an example says so; the shapes
/// it does not explain keep their own findings.
fn aggregate_rounded_shape_distances(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let own = |n: &gtfs_core::Notice| n.rule_id == "SHP_028" && n.entity_id.is_some();
    let found = notices.iter().filter(|n| own(n)).count();
    // Before the points are read: the first pair of a shape is named, and a step is short.
    let close = notices
        .iter()
        .filter(|n| own(n))
        .filter_map(|n| {
            let details = n.details.as_ref()?;
            details.get("apart_m")?.parse::<f64>().ok()
        })
        .filter(|&m| m <= 100.0)
        .count();
    if found <= SHAPE_CAUSE_FINDINGS || close * 10 < found * 9 {
        return;
    }
    let flagged: rustc_hash::FxHashSet<&str> =
        notices.iter().filter(|n| own(n)).filter_map(|n| n.entity_id.as_deref()).collect();
    let wanted: Vec<bool> = (0..records.shape_interns.len())
        .map(|i| i > 0 && flagged.contains(records.shape_interns.id_at(i as u32)))
        .collect();
    let mut points: std::collections::BTreeMap<u32, Vec<(u32, f64, f64, f64)>> = Default::default();
    for (point, dist) in records.shapes.iter_with_dist() {
        if !wanted[point.shape_idx() as usize] {
            continue;
        }
        if let (Some(dist), Some(lat), Some(lon), Some(seq)) =
            (dist, point.shape_pt_lat(), point.shape_pt_lon(), point.shape_pt_sequence())
        {
            points.entry(point.shape_idx()).or_default().push((seq, lat, lon, dist));
        }
    }
    let apart = |a: &(u32, f64, f64, f64), b: &(u32, f64, f64, f64)| {
        k5_derived::haversine_km(a.1, a.2, b.1, b.2) * 1000.0
    };
    // Metres per written unit, and the longest pair with one value, for each shape.
    let mut units = Vec::new();
    let mut longest: Vec<(u32, f64)> = Vec::with_capacity(points.len());
    for (&shape, line) in &mut points {
        line.sort_by_key(|p| p.0);
        let written = line[line.len() - 1].3 - line[0].3;
        let length: f64 = line.windows(2).map(|w| apart(&w[0], &w[1])).sum();
        if written > 0.0 && length > 200.0 {
            units.push(length / written);
        }
        let worst = line.windows(2).filter(|w| (w[0].3 - w[1].3).abs() < 1e-9).map(|w| apart(&w[0], &w[1]));
        longest.push((shape, worst.fold(0.0, f64::max)));
    }
    if units.is_empty() {
        return;
    }
    units.sort_by(f64::total_cmp);
    let unit_m = units[units.len() / 2];
    let values: Vec<f64> = points.values().flatten().map(|p| p.3).collect();
    let Some(step) = decimal_step(&values) else { return };
    let step_m = step * unit_m;
    let rounded: rustc_hash::FxHashMap<&str, u32> = longest
        .iter()
        .filter(|&&(_, m)| m <= step_m * 1.02)
        .map(|&(shape, _)| (records.shape_interns.id_at(shape), shape))
        .collect();
    let explained =
        |n: &gtfs_core::Notice| own(n) && n.entity_id.as_deref().is_some_and(|id| rounded.contains_key(id));
    let count = notices.iter().filter(|n| explained(n)).count();
    if count <= SHAPE_CAUSE_FINDINGS || count * 10 < found * 9 {
        return;
    }
    let (first_position, mut matched) = extract_first(notices, explained);
    // In the order of the file, so every run names the same example.
    matched.sort_by_key(|n| n.entity_id.as_deref().and_then(|id| rounded.get(id)).copied());
    let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
    let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);
    let shapes = records.shape_interns.len().saturating_sub(1);
    let mut summary = take_representative(&mut matched, resolver);
    let example = summary.entity_id.take().unwrap_or_default();
    summary.message = format!(
        "shape_dist_traveled is written in steps of {step} (about {step_m:.0} m), so neighbouring points share a value in {count} of {shapes} shapes (e.g. shape '{example}')."
    );
    summary.remediation = gtfs_core::intern_notice_text(
        "Write shape_dist_traveled with more decimals, so that it grows at every point.",
    );
    summary.entity_type = gtfs_core::EntityType::Feed;
    summary.scope_key = None;
    summary.observed_value = Some(count.to_string());
    let details = summary.details.get_or_insert_with(Default::default);
    details.insert("message_variant", "rounded_distances");
    details.insert("affected_shapes", count.to_string());
    details.insert("total_shapes", shapes.to_string());
    details.insert("step", step.to_string());
    details.insert("step_m", format!("{step_m:.0}"));
    details.insert("instance_count", count.to_string());
    details.insert("example_shape_id", example.clone());
    details.insert("example_shapes", example);
    summary.whitespace_derived = whitespace_derived;
    summary.whitespace_candidate = whitespace_candidate;
    let at = first_position.unwrap_or(notices.len()).min(notices.len());
    notices.insert(at, summary);
}

/// SHP_030 findings a feed may have before they become one.
const SHAPES_WITHOUT_DISTANCE_FINDINGS: usize = 5;

/// SHP_030 judges one shape each. Where at least nine of ten shapes have no distance at all,
/// shapes.txt lacks the column: one summary with an example says so. Shapes with a few empty points
/// keep their own findings, which name them.
fn aggregate_shapes_without_distances(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    resolver: &AgencyResolver,
) {
    let number = |n: &gtfs_core::Notice, key: &str| -> usize {
        n.details.as_ref().and_then(|d| d.get(key)).and_then(|v| v.parse().ok()).unwrap_or(0)
    };
    let empty = |n: &gtfs_core::Notice| {
        n.rule_id == "SHP_030" && number(n, "shape_points_with_dist") == 0
    };
    let found = notices.iter().filter(|n| empty(n)).count();
    if found <= SHAPES_WITHOUT_DISTANCE_FINDINGS {
        return;
    }
    // Index 0 is the empty shape_id.
    let shapes = records.shape_interns.len().saturating_sub(1);
    let mut has_distance = vec![false; shapes + 1];
    if records.shapes.has_dist() {
        for (point, dist) in records.shapes.iter_with_dist() {
            has_distance[point.shape_idx() as usize] |= dist.is_some();
        }
    }
    let without = has_distance[1..].iter().filter(|&&has| !has).count();
    if without * 10 < shapes * 9 {
        return;
    }
    let (first_position, mut matched) = extract_first(notices, empty);
    // Every run names the same example.
    matched.sort_by(|a, b| a.entity_id.cmp(&b.entity_id));
    let trips: usize = matched.iter().map(|n| number(n, "affected_trip_count")).sum();
    let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
    let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);

    let mut summary = take_representative(&mut matched, resolver);
    let example = summary.entity_id.take().unwrap_or_default();
    summary.message = format!(
        "{without} of {shapes} shapes have no shape_dist_traveled in shapes.txt, but {trips} trips on {found} of them use it in stop_times.txt (e.g. shape '{example}')."
    );
    summary.remediation = gtfs_core::intern_notice_text(
        "Write shape_dist_traveled in shapes.txt too, in the unit of stop_times.txt, or remove it from stop_times.txt.",
    );
    summary.entity_type = gtfs_core::EntityType::Feed;
    summary.scope_key = None;
    summary.observed_value = Some(found.to_string());
    let details = summary.details.get_or_insert_with(Default::default);
    details.insert("message_variant", "feed_summary");
    details.insert("affected_shapes", found.to_string());
    details.insert("empty_shapes", without.to_string());
    details.insert("total_shapes", shapes.to_string());
    details.insert("affected_trips", trips.to_string());
    details.insert("instance_count", found.to_string());
    details.insert("example_shape_id", example.clone());
    details.insert("example_shapes", example);
    summary.whitespace_derived = whitespace_derived;
    summary.whitespace_candidate = whitespace_candidate;
    let at = first_position.unwrap_or(notices.len()).min(notices.len());
    notices.insert(at, summary);
}

/// TRP_022 between trips of different agencies: merged feeds often repeat the block numbers of
/// their sources, so the numbers are wrong, not the times. One summary with an example says so.
/// Overlaps inside one agency keep their own findings.
fn aggregate_blocks_shared_by_agencies(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let detail = |n: &gtfs_core::Notice, key: &str| {
        n.details.as_ref().and_then(|d| d.get(key)).map(|v| v.to_string())
    };
    let (first_position, mut matched) =
        extract_first(notices, |n| n.rule_id == "TRP_022" && detail(n, "other_agency_id").is_some());
    // A repeated trip_id gives one trip several findings.
    let mut seen = std::collections::HashSet::new();
    matched.retain(|n| seen.insert(n.entity_id.clone()));
    if matched.is_empty() {
        return;
    }
    let trips = matched.len();
    let blocks = matched
        .iter()
        .filter_map(|n| detail(n, "block_id"))
        .collect::<std::collections::HashSet<_>>()
        .len();
    let whitespace_derived = matched.iter().all(|n| n.whitespace_derived);
    let whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate);

    let mut summary = take_representative(&mut matched, resolver);
    let get = |key: &str| detail(&summary, key).unwrap_or_default();
    let (block, tid_b) = (get("block_id"), get("other_trip_id"));
    let (agency_a, agency_b) = (get("agency_id"), get("other_agency_id"));
    let tid_a = summary.entity_id.take().unwrap_or_default();
    summary.message = format!(
        "{blocks} block_id values are used by several agencies at the same time, so {trips} trips overlap a trip of another agency (e.g. block '{block}': trip '{tid_a}' of '{agency_a}' and trip '{tid_b}' of '{agency_b}')."
    );
    summary.remediation = gtfs_core::intern_notice_text(
        "Give each agency its own block_id values, for example with the agency_id in front. If the agencies do share the vehicle, correct the trip times.",
    );
    summary.entity_type = gtfs_core::EntityType::Feed;
    summary.scope_key = None;
    summary.observed_value = Some(trips.to_string());
    let details = summary.details.get_or_insert_with(Default::default);
    details.insert("message_variant", "shared_by_agencies");
    details.insert("affected_trips", trips.to_string());
    details.insert("affected_blocks", blocks.to_string());
    details.insert("instance_count", trips.to_string());
    details.insert("example_trip_id", tid_a);
    summary.whitespace_derived = whitespace_derived;
    summary.whitespace_candidate = whitespace_candidate;
    let at = first_position.unwrap_or(notices.len()).min(notices.len());
    notices.insert(at, summary);
}

fn aggregate_ggl001(notices: &mut Vec<gtfs_core::Notice>, resolver: &AgencyResolver) {
    let mut retained = std::mem::take(notices);
    let (first_position, mut matched) = extract_first(&mut retained, |n| n.rule_id == "GGL_001");
    if matched.is_empty() {
        *notices = retained;
        return;
    }
    let mut aggregate = take_representative(&mut matched, resolver);
    let affected_transfers = matched.len() + 1;
    let mut types: Vec<String> = aggregate.observed_value.clone().into_iter()
        .chain(matched.iter().filter_map(|notice| notice.observed_value.clone()))
        .collect();
    types.sort_unstable();
    types.dedup();
    aggregate.entity_type = gtfs_core::EntityType::Feed;
    aggregate.entity_id = None;
    aggregate.scope_key = None;
    aggregate.file = Some("transfers.txt".to_string());
    aggregate.line = None;
    aggregate.field = Some("transfer_type".to_string());
    aggregate.observed_value = Some(affected_transfers.to_string());
    aggregate.expected_value = Some("0, 1, 2 or 3".to_string());
    aggregate.message = format!("In transfers.txt, {affected_transfers} records are ignored by Google Transit.");
    aggregate.details = Some({
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_transfers".to_string(), affected_transfers.to_string());
        details.insert("transfer_types".to_string(), types.join(", "));
        details.into()
    });
    aggregate.service_id = None;
    aggregate.whitespace_derived = matched.iter().all(|n| n.whitespace_derived)
        && aggregate.whitespace_derived;
    aggregate.whitespace_candidate = matched.iter().all(|n| n.whitespace_candidate)
        && aggregate.whitespace_candidate;
    retained.insert(first_position.unwrap_or(retained.len()).min(retained.len()), aggregate);
    *notices = retained;
}

pub fn apply_report_scope(
    notices: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    config: &ValidatorConfig,
) {
    // `zone_id` is Optional in the spec; its only consumers are fare_rules zone columns. If
    // fare_rules is absent or no rule fills one of them, a missing zone does not break any fare
    // calculation (including free/single-fare feeds).
    let zones_unused = || {
        records.fare_rules.iter().all(|rule| {
            rule.origin_id.is_none() && rule.destination_id.is_none() && rule.contains_id.is_none()
        })
    };
    if notices.iter().any(|n| n.rule_id == "STP_033")
        && (zones_unused() || has_uniform_fare_coverage(records))
    {
        notices.retain(|notice| notice.rule_id != "STP_033");
    }
    let jp_scope = records.is_gtfs_jp == Some(true);
    let disabled: std::collections::HashSet<&str> = config
        .disabled_rule_ids
        .iter()
        .chain(
            jp_scope
                .then_some(config.disabled_rule_ids_gtfs_jp.iter())
                .into_iter()
                .flatten(),
        )
        .map(String::as_str)
        .collect();
    if !disabled.is_empty() {
        notices.retain(|notice| !disabled.contains(notice.rule_id.as_str()));
    }
    // Every orchestration (native, both WASM paths) calls this before dedup, cap and K7, so
    // the value cap lives here: no path can emit an uncapped feed value.
    notices.iter_mut().for_each(gtfs_core::Notice::cap_long_values);
}

/// Full K1–K7 pipeline—for integration tests and tool integration.
/// Unlike the WASM version, there is no notice limit and `today` is supplied externally.
/// Writes the process's current and peak memory to stderr with `label` (native; silent with
/// `GTFS_QUIET`). For callers outside the pipeline, e.g. the CLI around writing its report.
#[doc(hidden)]
pub fn diagnostic_mem_log(label: &str) {
    crate::timing::mem_log(label);
}

pub fn validate_bytes(zip: &[u8], config: &ValidatorConfig, today: u32) -> ValidateResult {
    validate_bytes_inspected(zip, config, today, &mut |_, _, _, _| {})
}

/// Native CLI variant that skips the optional name lookup index.
///
/// The ordinary [`validate_bytes`] path keeps building the index for SDK/WASM and existing
/// callers. The CLI uses this variant unless `--include-name-index` is requested, avoiding a
/// large allocation that would otherwise be discarded immediately after validation.
pub fn validate_bytes_without_name_index(
    zip: &[u8],
    config: &ValidatorConfig,
    today: u32,
) -> ValidateResult {
    validate_bytes_inspected_with_name_index(zip, config, today.into(), false, &mut |_, _, _, _| {})
}

/// Observer supplied to [`validate_bytes_inspected`]: raw K1–K6 notices and the records,
/// derived data, and whitespace-suppression lists needed to interpret them.
#[doc(hidden)]
pub type NoticeInspector<'a> =
    dyn FnMut(&[gtfs_core::Notice], &EntityRecords, &DerivedData, &WhitespaceSuppressions) + 'a;

/// The same pipeline as [`validate_bytes`]; `inspect` sees K1–K6 notices in raw form, BEFORE
/// feed-level aggregation and report scoping. Intended for audit tools (for example,
/// `examples/scope_audit.rs`): aggregation removes `scope_key`/`entity_id`.
#[doc(hidden)]
pub fn validate_bytes_inspected(
    zip: &[u8],
    config: &ValidatorConfig,
    today: u32,
    inspect: &mut NoticeInspector<'_>,
) -> ValidateResult {
    validate_bytes_inspected_with_name_index(zip, config, today.into(), true, inspect)
}

/// The same pipeline as [`validate_bytes`] / [`validate_bytes_without_name_index`], with the
/// validation date chosen by `clock`: [`ValidationClock::Now`] evaluates "today" in the feed's
/// `agency_timezone`. The resolved date is returned in `ValidationResult::validation_date`.
pub fn validate_bytes_with_clock(
    zip: &[u8],
    config: &ValidatorConfig,
    clock: ValidationClock,
    include_name_index: bool,
) -> ValidateResult {
    validate_bytes_inspected_with_name_index(zip, config, clock, include_name_index, &mut |_, _, _, _| {})
}

/// Above this many stop_times rows, a feed is handled for memory rather than for speed.
pub(crate) const LARGE_STOP_TIMES_ROWS: usize = 15_000_000;

/// Hands freed memory back to the system. glibc keeps much of it: on the largest feeds the process
/// held 2 to 5 GB more than the live data during K6 and K7. Other allocators need no call.
fn return_free_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim takes no pointers and may be called from any thread.
    unsafe {
        libc::malloc_trim(0);
    }
}

fn validate_bytes_inspected_with_name_index(
    zip: &[u8],
    config: &ValidatorConfig,
    clock: ValidationClock,
    include_name_index: bool,
    inspect: &mut NoticeInspector<'_>,
) -> ValidateResult {
    use crate::timing::Timer;

    if let Err(e) = check_rule_scope(config) {
        return ValidateResult::Fatal(e);
    }

    let mut prepared_zip = match k1_parse::prepare_zip(zip) {
        Ok(prepared) => prepared,
        Err(error) => return ValidateResult::Fatal(error),
    };

    let mut k1 = {
        let _t = Timer::start("K1-parse");
        match k1_parse::parse_prepared_with_limits(
            &mut prepared_zip,
            config,
            decompress_guard::DEFAULT_DECOMPRESSION_LIMITS,
            None,
        ) {
            Ok(r) => r,
            Err(e) => return ValidateResult::Fatal(e),
        }
    };
    crate::timing::mem_log("after K1-parse");
    let mut partial = k1.partial;
    let stops_present = k1.present_files.contains("stops.txt");
    let stops_empty = k1
        .files
        .get("stops.txt")
        .is_some_and(|file| file.rows.is_empty());
    let has_gtfs_jp_file = GTFS_JP_FILES
        .iter()
        .any(|file| k1.present_files.contains(*file));
    let has_pattern_jp_file = k1.present_files.contains("pattern_jp.txt");
    let whitespace_root_files: std::collections::HashSet<String> = k1
        .notices
        .iter()
        .filter(|notice| notice.rule_id == "DQ_016")
        .filter_map(|notice| notice.file.clone())
        .collect();
    let mut file_stats = collect_file_stats(&k1.files);

    let mut k2 = {
        let _t = Timer::start("K2-validate");
        validate_k2_with_whitespace_roots(
            k1.files,
            Some(prepared_zip.reader_input()),
            config,
            None,
            Some(has_gtfs_jp_file),
            Some(&whitespace_root_files),
        )
        // #15 W2 + #38: ZIP bytes K2'ye → stop_times stream
    };
    crate::timing::mem_log("after K2-validate");
    // "today" for K4/K6 date rules: fixed by the caller, or "now" in the feed's agency_timezone.
    let resolved_date = resolve_validation_date(&k2.records, clock);
    let today = resolved_date.date;
    if let Err(e) = apply_k2_stream_outcome(&mut partial, &k1.notices, &mut k2) {
        return ValidateResult::Fatal(e);
    }
    reconcile_flex_stop_requirement(
        &mut k1.notices,
        &mut k2.notices,
        &mut partial,
        stops_present,
        stops_empty,
        &k1.valid_geojson_location_ids,
        &k2.records,
    );
    let unavailable_files = partial.unavailable_files.clone();
    let availability = FileAvailability::from_k1(&k1.present_files, &unavailable_files);
    // K1 deliberately drops unknown file bodies after recording their headers;
    // retain that lightweight inventory alongside K2's known-file headers so K4
    // can apply GTFS-JP namespace rules without reopening or retaining payloads.
    k2.records.gtfs_jp_namespace_headers.extend(
        k1.custom_file_headers
            .iter()
            .map(|(name, headers)| (name.clone(), headers.clone())),
    );
    k2.records.has_pattern_jp_file |= has_pattern_jp_file;

    // Normalize trips crossing midnight (00:xx) to service-day notation (24:xx).
    // K2 emits the STM_048 raw Spec finding before this pass; this pass only keeps derived/
    // analytical K3–K6 rules (STM_008/014/028, headway…) consistent.
    // No-op for monotonic trips; only trips containing a midnight rollover shift.
    {
        let _t = Timer::start("K2-service-day-normalize");
        k2.records
            .stop_times_index
            .normalize_service_day(config.service_day_start_hour);
    }

    // K1 rows remain empty for streamed files; overwrite them when K2 has counters.
    // When a new file is streamed, it is enough to add it to k2/mod.rs streaming_row_counts.
    for fi in file_stats.iter_mut() {
        if let Some(&count) = k2.records.streaming_row_counts.get(fi.name.as_str()) {
            fi.rows = count as u32;
        }
    }

    let k3 = {
        let _t = Timer::start("K3-entity-map");
        let mut k3 = build_entity_map(&k2.records);
        // XFL_025: GeoJSON feature IDs were collected in K1; move them to EntityMap.
        k3.entity_map.geojson_location_ids = k1.geojson_location_ids.clone();
        k3.entity_map.geojson_geometries = k1.geojson_geometries.clone();
        k3
    };
    crate::timing::mem_log("after K3-entity-map");

    let k4 = {
        let _t = Timer::start("K4-cross-ref");
        check_cross_ref_with_whitespace_roots(
            &k2.records,
            &k3.entity_map,
            today,
            &availability,
            Some(&whitespace_root_files),
        )
    };
    crate::timing::mem_log("after K4-cross-ref");

    // #15: trip_stop_set (~226 MB in a large feed) is used only by K4; K5/K6/K7 and
    // build_name_index do not use it → release it as soon as K4 finishes (reduces live memory before K6).
    k2.records.stop_times_index.trip_stop_set = Default::default();

    let k5 = {
        let _t = Timer::start("K5-derived");
        // K6 runs right after with this config, so only segments that can exceed a GEO_006
        // threshold are kept (the WASM path re-runs K6 on cached K5 data and keeps them all).
        let jump_floor_km = config.max_shape_jump_km.min(config.max_shape_jump_km_rail);
        build_derived_with_files_jump_floor(&k2.records, &k3.entity_map, &availability, jump_floor_km)
    };
    // Only K4 and K5 read the entity map (it lists every shape point); K6 is where memory peaks.
    let k3_notices = k3.notices;
    drop(k3.entity_map);
    crate::timing::mem_log("after K5-derived");
    let large = k2.records.stop_times_index.total_rows > LARGE_STOP_TIMES_ROWS;
    if large {
        let _t = Timer::start("return-free-memory");
        return_free_memory();
    }

    let k6 = {
        let _t = Timer::start("K6-analytics");
        analyze_k6_with_files(&k2.records, &k5.derived, config, today, &availability)
    };
    crate::timing::mem_log("after K6-analytics");
    if large {
        let _t = Timer::start("return-free-memory");
        return_free_memory();
    }

    // Sized up front: growing it while K6's list was still alive held three buffers at once,
    // 158 MB over the live memory on a feed with 260,000 findings (mdb-2727).
    let mut all = Vec::with_capacity(
        k1.notices.len() + k2.notices.len() + k3_notices.len() + k4.notices.len()
            + k5.notices.len() + k6.notices.len(),
    );
    // `skipped_checks` explains reduced coverage; an ordinary complete feed may
    // legitimately omit optional files and must not become PARTIAL merely because
    // those optional checks have no input. K1's recovery marker is the authority
    // for whether this run should expose the trace.
    if !partial.is_empty() {
        partial.extend_skipped_checks(k4.skipped_checks);
        partial.extend_skipped_checks(k5.skipped_checks);
        partial.extend_skipped_checks(k6.skipped_checks);
    }
    all.extend(k1.notices);
    all.extend(k2.notices);
    all.extend(k3_notices);
    all.extend(k4.notices);
    all.extend(k5.notices);
    all.extend(k6.notices);
    crate::timing::log_notice_memory("K1-K6 notices before K7", &all);

    let mut whitespace_suppressions = k2.whitespace_suppressions;
    whitespace_suppressions.merge(k4.whitespace_suppressions);

    inspect(&all, &k2.records, &k5.derived, &whitespace_suppressions);
    aggregate_feed_level_notices(&mut all, &k2.records, &k5.derived);
    crate::timing::mem_log("after feed-level aggregation");
    apply_report_scope(&mut all, &k2.records, config);

    // issue #133—the publication decision and score must expose loss of COVERAGE. If a required file
    // cannot be read, rules depending on it did not run; absence of a finding is not evidence of absence.
    // ⚠️ Loss of an optional file does NOT LOWER this flag (measured: a malformed `attributions.txt`
    // also makes the run PARTIAL)—blocking a valid feed from publication would be too harsh.
    let coverage_complete = k1_parse::coverage_complete(&partial);

    let (k7, agency_breakdown) = {
        let _t = Timer::start("K7-reporting");
        let prepared =
            prepare_k7_notices(all, &k2.records, &k5.derived, false, whitespace_suppressions);
        // #2201: count AFTER suppression; native has no cap, so the listing is complete.
        let (mut agency_breakdown, resolver) = {
            let _t = Timer::start("K7::agency_breakdown");
            agency_attribution::breakdown(&prepared, &k2.records, true)
        };
        let mut k7 = report_k7_prepared(prepared, &k2.records, &k5.derived, file_stats, coverage_complete);
        k7.metrics.headway_coverage = k6.headway_coverage;
        agency_attribution::index_notices_with(&mut agency_breakdown, &k7.notices, &resolver);
        (k7, agency_breakdown)
    };
    crate::timing::log_notice_memory("K7 canonical notices", &k7.notices);
    crate::timing::log_report_memory("K7 reports", &k7.reports);
    crate::timing::mem_log("after K7-reporting");

    // name_index filters map data by notices (large-feed mode) → notices must not carry borrowed data.
    let name_index = if include_name_index {
        build_name_index(&k2.records, &k7.notices)
    } else {
        Default::default()
    };
    crate::timing::mem_log("after name index");
    crate::timing::mem_log("after name-index");
    ValidateResult::Ok(ValidationResult {
        status: if partial.is_empty() {
            ValidationStatus::Complete
        } else {
            ValidationStatus::Partial
        },
        partial: (!partial.is_empty()).then_some(partial),
        notices: k7.notices,
        reports: k7.reports,
        metrics: k7.metrics,
        name_index,
        capped_totals: std::collections::BTreeMap::new(),
        agency_breakdown,
        feed_summary: build_feed_summary(&k2.records),
        validation_date: today,
        validation_timezone: resolved_date.timezone,
    })
}

/// Removes the group's representative and writes the agency distribution of ALL raw notices in the
/// group to it (#2201). Called BEFORE aggregation removes the representative's `scope_key`/`entity_id`;
/// the distribution total is the group size, i.e. the number of affected records carried by the summary.
fn take_representative(
    group: &mut Vec<gtfs_core::Notice>,
    resolver: &AgencyResolver,
) -> gtfs_core::Notice {
    let mut distribution = gtfs_core::agency::AgencyDistribution::new();
    for notice in group.iter() {
        *distribution.entry(resolver.attribute_member(notice)).or_default() += 1;
    }
    let mut representative = group.swap_remove(0);
    representative.agency_distribution = Some(Box::new(distribution));
    representative
}

/// Reduces K1–K6 notices to feed-level summaries. Native `validate_bytes` and WASM orchestrators
/// MUST call the same function before `apply_report_scope`: the registry defines these rules at
/// `Feed` dedup level, and locale text reads `observed_value` as the affected-record count. If
/// aggregation is skipped, deduplication selects one raw-row notice and the count is lost.
/// STM_003/004 come once per trip with the trip's malformed rows in `instance_count` (K2). All
/// rows belong to that trip, so the agency breakdown counts them under its agency, as it counted
/// the notice of each row before.
fn weigh_time_groups(all: &mut [gtfs_core::Notice], records: &EntityRecords, resolver: &AgencyResolver) {
    for notice in all.iter_mut().filter(|n| n.rule_id == "STM_003" || n.rule_id == "STM_004") {
        let rows = notice
            .details
            .as_ref()
            .and_then(|d| d.get("instance_count"))
            .and_then(|v| v.parse::<u64>().ok());
        let Some(rows) = rows.filter(|&rows| rows > 1) else { continue };
        if notice.entity_type == gtfs_core::EntityType::Feed {
            // The whole-file summary stands for every stop_times row: weigh each trip's rows by
            // its agency, so the summary is listed under every agency it concerns.
            notice.agency_distribution = Some(Box::new(whole_file_distribution(records, resolver, rows)));
        } else {
            let attribution = resolver.attribute_member(notice);
            notice.agency_distribution = Some(Box::new([(attribution, rows)].into_iter().collect()));
        }
    }
}

/// Agency distribution of a finding on every stop_times row; rows the index does not hold
/// (none expected) stay feed-level, so the total remains `rows`.
fn whole_file_distribution(
    records: &EntityRecords,
    resolver: &AgencyResolver,
    rows: u64,
) -> gtfs_core::agency::AgencyDistribution {
    let mut distribution = gtfs_core::agency::AgencyDistribution::default();
    let mut counted = 0u64;
    for (trip_id, trip_rows) in records.stop_times_index.iter_trips() {
        let n = (trip_rows.len() as u64).min(rows - counted);
        if n == 0 {
            break;
        }
        *distribution.entry(resolver.attribute_trip(trip_id)).or_default() += n;
        counted += n;
    }
    if counted < rows {
        *distribution
            .entry(gtfs_core::agency::AgencyAttribution::Unattributed(
                gtfs_core::agency::UnattributedReason::FeedLevelSummary,
            ))
            .or_default() += rows - counted;
    }
    distribution
}

pub fn aggregate_feed_level_notices(
    all: &mut Vec<gtfs_core::Notice>,
    records: &EntityRecords,
    derived: &DerivedData,
) {
    // K7's whitespace-join resolution uses entity_id; mark which file contains the padding before
    // feed-level aggregation removes it.
    annotate_whitespace_join_provenance(all, records, derived);
    let resolver = AgencyResolver::new(records);

    // STM_036's K2 sequence regression and K6 scattered-row subcases belong to the same
    // feed-level unsorted_stop_times signal; show the user one summary.
    // Each summary step rebuilds the whole list, which takes 0.2 s on a feed with many findings:
    // skip the steps whose rule has none.
    let present: std::collections::HashSet<String> =
        all.iter().map(|n| n.rule_id.as_str()).collect::<std::collections::HashSet<_>>()
            .into_iter()
            .map(str::to_string)
            .collect();
    macro_rules! timed_aggregate {
        ($name:literal, $function:ident $(, $records:ident)?) => {{
            if present.contains($name) {
                let _t = crate::timing::Timer::start(concat!("aggregate::", $name));
                $function(all, $($records,)? &resolver);
            }
        }};
    }
    if present.contains("STM_003") || present.contains("STM_004") {
        weigh_time_groups(all, records, &resolver);
    }
    timed_aggregate!("STM_036", aggregate_stm036);
    timed_aggregate!("DQ_021", aggregate_dq021);
    timed_aggregate!("ARC_012", aggregate_arc012);
    timed_aggregate!("CLD_003", aggregate_cld003);
    timed_aggregate!("SHP_005", aggregate_shp005);
    timed_aggregate!("STM_008", aggregate_stm008);
    timed_aggregate!("STM_047", aggregate_stm047);
    timed_aggregate!("PTH_007", aggregate_pth007);
    timed_aggregate!("TRP_003", aggregate_trp003);
    timed_aggregate!("TRP_026", aggregate_trp026);
    timed_aggregate!("TRN_001", aggregate_trn001, records);
    relax_trn002(all, records);
    timed_aggregate!("STP_004", aggregate_stp004);
    timed_aggregate!("STP_005", aggregate_stp005);
    timed_aggregate!("TRF_005", aggregate_trf005);
    timed_aggregate!("PTH_012", aggregate_pth012);
    timed_aggregate!("STP_042", aggregate_stp042);
    timed_aggregate!("STP_032", aggregate_stp032);
    timed_aggregate!("TRP_005", aggregate_trp005);
    timed_aggregate!("STM_022", aggregate_stm022);
    timed_aggregate!("STM_021", aggregate_stm021);
    timed_aggregate!("STM_035", aggregate_stm035);
    timed_aggregate!("FRQ_007", aggregate_frq007);
    timed_aggregate!("TRF_019", aggregate_trf019);
    timed_aggregate!("CAL_008", aggregate_cal008);
    timed_aggregate!("GGL_001", aggregate_ggl001);
    timed_aggregate!("TRP_022", aggregate_blocks_shared_by_agencies);
    {
        let _t = crate::timing::Timer::start("aggregate::unused_calendars");
        aggregate_unused_calendars(all, records, &resolver);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::extended_route_types");
        aggregate_extended_route_types(all, records, &resolver);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::route_texts");
        aggregate_missing_route_texts(all, records, &resolver);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::route_names");
        aggregate_repeated_route_names(all, records, &resolver);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::short_trips");
        aggregate_short_trips(all, records, &resolver);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::unfilled_shape_distances");
        aggregate_unfilled_shape_distances(all, records, &resolver);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::rounded_shape_distances");
        aggregate_rounded_shape_distances(all, records, &resolver);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::misplaced_shapes");
        aggregate_misplaced_shapes(all, records, &resolver);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::shapes_without_distances");
        aggregate_shapes_without_distances(all, records, &resolver);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::calendar_usage");
        aggregate_calendar_exceptions(all, &resolver);
        annotate_calendar_usage(all, records);
        drop_calendar_exception_lists(all);
    }
    annotate_arc033_groups(all, records);
    {
        let _t = crate::timing::Timer::start("aggregate::stop_context");
        annotate_stop_context(all, records);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::shape_context");
        annotate_shape_context(all, records);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::route_context");
        annotate_route_context(all, records);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::pathway_context");
        annotate_pathway_context(all, records);
    }
    {
        let _t = crate::timing::Timer::start("aggregate::translation_context");
        annotate_translation_context(all, records);
    }
}

/// Planner context for translation findings (`TRN_*` on a `translations.txt` row): which list and
/// field the row translates, into which language, for which record or text, and the translation
/// written. Rows are found by line (every row is kept as a record). Keys already on a finding are
/// kept. Shared native/WASM step; details only, counts are unchanged.
fn annotate_translation_context(all: &mut [gtfs_core::Notice], records: &EntityRecords) {
    use rustc_hash::FxHashMap;
    let wanted = |n: &gtfs_core::Notice| {
        n.rule_id.starts_with("TRN_")
            && n.line.is_some()
            && n.file.as_deref() == Some("translations.txt")
    };
    if !all.iter().any(wanted) {
        return;
    }
    let by_line: FxHashMap<u64, &crate::k2::translations::TranslationRecord> =
        records.translations.iter().map(|t| (t.line, t)).collect();
    for notice in all.iter_mut().filter(|n| wanted(n)) {
        let Some(rec) = notice.line.and_then(|line| by_line.get(&line)) else {
            continue;
        };
        let details = notice.details.get_or_insert_with(Default::default);
        for (key, value) in [
            ("table_name", Some(rec.table_name.as_str())),
            ("field_name", Some(rec.field_name.as_str())),
            ("language", Some(rec.language.as_str())),
            ("record_id", rec.record_id.as_deref()),
            ("record_sub_id", rec.record_sub_id.as_deref()),
            ("field_value", rec.field_value.as_deref()),
            ("translation", Some(rec.translation.as_str())),
        ] {
            if let Some(value) = value.filter(|v| !v.is_empty()) {
                if !details.contains_key(key) {
                    details.insert(key.to_string(), value.to_string());
                }
            }
        }
    }
}

/// Planner context for station pathway findings (`PTH_*` naming a pathway): its two ends, its
/// station and the values written on the pathway row (mode, direction, length, time, stairs,
/// slope, width). Runs after aggregation, so the PTH_007 summary gets it too. Keys already on a
/// finding are kept. Shared native/WASM step; details only, counts are unchanged.
fn annotate_pathway_context(all: &mut [gtfs_core::Notice], records: &EntityRecords) {
    use crate::k2::common::get_trimmed_field;
    use rustc_hash::FxHashMap;
    if !all
        .iter()
        .any(|n| n.rule_id.starts_with("PTH_") && n.entity_id.is_some())
    {
        return;
    }
    let mut pathways: FxHashMap<&str, &crate::k2::pathways::PathwayRecord> = FxHashMap::default();
    for rec in &records.pathways {
        pathways.entry(rec.pathway_id.as_str()).or_insert(rec);
    }
    let stops: FxHashMap<&str, &crate::k2::stops::StopRecord> = records
        .stops
        .iter()
        .map(|s| (s.stop_id.as_str(), s))
        .collect();
    let parent = |stop_id: &str| -> Option<String> {
        let stop = stops.get(stop_id)?;
        if stop.location_type == Some(1) {
            return Some(stop.stop_id.clone());
        }
        get_trimmed_field(&stop.row, "parent_station")
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    let mut stations: FxHashMap<&str, Option<String>> = FxHashMap::default();
    // Only findings whose code IS a pathway: PTH_019 (node) and PTH_012/013 (station) name a
    // stop, which could share its code with an unrelated pathway.
    let names_pathway = |n: &gtfs_core::Notice| {
        n.rule_id.starts_with("PTH_")
            && matches!(
                n.entity_type,
                gtfs_core::EntityType::Pathway | gtfs_core::EntityType::Row
            )
    };
    for notice in all.iter_mut().filter(|n| names_pathway(n)) {
        let Some(rec) = notice.entity_id.as_deref().and_then(|id| pathways.get(id)) else {
            continue;
        };
        let station = stations
            .entry(rec.from_stop_id.as_str())
            .or_insert_with(|| parent(&rec.from_stop_id).or_else(|| parent(&rec.to_stop_id)))
            .clone();
        let details = notice.details.get_or_insert_with(Default::default);
        let mut put = |key: &str, value: Option<&str>| {
            if let Some(value) = value.filter(|v| !v.is_empty()) {
                if !details.contains_key(key) {
                    details.insert(key.to_string(), value.to_string());
                }
            }
        };
        put("from_stop_id", Some(rec.from_stop_id.as_str()));
        put("to_stop_id", Some(rec.to_stop_id.as_str()));
        put("station_id", station.as_deref());
        for key in [
            "pathway_mode",
            "is_bidirectional",
            "length",
            "traversal_time",
            "stair_count",
            "max_slope",
            "min_width",
        ] {
            put(key, get_trimmed_field(&rec.row, key));
        }
    }
}

/// Route findings whose planner card names the route's trips and draws an example trip.
const ROUTE_CONTEXT_RULES: [&str; 27] = [
    "RTS_001", "RTS_002", "RTS_003", "RTS_004", "RTS_005", "RTS_006", "RTS_007", "RTS_008",
    "RTS_010", "RTS_011", "RTS_013", "RTS_016", "RTS_017", "RTS_018", "RTS_019", "RTS_020",
    "RTS_021", "RTS_022", "RTS_023", "RTS_024", "RTS_025", "RTS_026", "RTS_027", "RTS_028",
    "RTS_029", "RTS_030", "XFL_012",
];

/// Planner context for route findings: how many trips the route has (`trip_count`) and an
/// `example_trip_id` to draw (smallest trip code with stop times and a shape, then with stop
/// times). A finding about several routes (`conflicting_routes`) carries the same per route
/// (`route_<i>_route_id`, `route_<i>_trips`, `route_<i>_example_trip_id`). Shared native/WASM
/// step; details only, counts are unchanged.
fn annotate_route_context(all: &mut [gtfs_core::Notice], records: &EntityRecords) {
    use rustc_hash::FxHashMap;
    if !all
        .iter()
        .any(|n| ROUTE_CONTEXT_RULES.contains(&n.rule_id.as_str()))
    {
        return;
    }
    let ti = &records.trip_interns;
    let has_times = &records.stop_times_index.trip_id_set;
    // route → (trips, best example (rank, trip)); rank 2 = times + shape, 1 = times, 0 = neither.
    type RouteUse<'a> = (usize, Option<(u8, &'a str)>);
    let mut usage: FxHashMap<&str, RouteUse<'_>> = FxHashMap::default();
    for t in &records.trips {
        let e = usage.entry(ti.route_id(t)).or_default();
        e.0 += 1;
        let timed = has_times.contains(t.trip_id.as_str());
        let shaped = ti.shape_id(t).is_some_and(|s| !s.is_empty());
        let rank = u8::from(timed) + u8::from(timed && shaped);
        let better = match e.1 {
            None => true,
            Some((r, id)) => rank > r || (rank == r && t.trip_id.as_str() < id),
        };
        if better {
            e.1 = Some((rank, t.trip_id.as_str()));
        }
    }
    for n in all.iter_mut() {
        if !ROUTE_CONTEXT_RULES.contains(&n.rule_id.as_str()) {
            continue;
        }
        let group: Vec<String> = n
            .details
            .as_ref()
            .and_then(|d| d.get("conflicting_routes"))
            .map(|v| {
                v.as_str()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let own = n.entity_id.as_deref().and_then(|id| usage.get(id)).copied();
        let d = n.details.get_or_insert_with(Default::default);
        if let Some((trips, example)) = own {
            d.insert("trip_count".to_string(), trips.to_string());
            if let Some((_, trip)) = example {
                d.insert("example_trip_id".to_string(), trip.to_string());
            }
        }
        for (i, route) in group.iter().take(ROUTE_GROUP_LISTED).enumerate() {
            d.insert(format!("route_{i}_route_id"), route.clone());
            let (trips, example) = usage.get(route.as_str()).copied().unwrap_or((0, None));
            d.insert(format!("route_{i}_trips"), trips.to_string());
            if let Some((_, trip)) = example {
                d.insert(format!("route_{i}_example_trip_id"), trip.to_string());
            }
        }
    }
}

/// Routes described per finding about several routes.
const ROUTE_GROUP_LISTED: usize = 10;

/// Shape findings whose planner card names the routes drawn with the shape and an example trip.
const SHAPE_CONTEXT_RULES: [&str; 30] = [
    "SHP_001", "SHP_002", "SHP_003", "SHP_004", "SHP_005", "SHP_006", "SHP_008", "SHP_009",
    "SHP_010", "SHP_012", "SHP_014", "SHP_015", "SHP_016", "SHP_017", "SHP_018", "SHP_019",
    "SHP_020", "SHP_021", "SHP_022", "SHP_023", "SHP_024", "SHP_025", "SHP_026", "SHP_028",
    "SHP_029", "SHP_030", "GEO_006", "GEO_007", "GEO_017", "GEO_020",
];
/// Shape point findings (one row of the point list): the row's neighbours in the file.
const SHAPE_POINT_RULES: [&str; 7] = [
    "SHP_001", "SHP_002", "SHP_003", "SHP_004", "SHP_008", "SHP_021", "GEO_017",
];
/// Shape jump findings: `details.segment_index` names a stretch between two points with a
/// position, in order; its two points are added as `from_*` and `to_*`.
const SHAPE_JUMP_RULES: [&str; 2] = ["GEO_006", "GEO_007"];
/// How far up and down the file a point's neighbours with a position are looked for.
const SHAPE_NEIGHBOUR_SCAN: usize = 50;

/// Planner context for shape findings: the routes drawn with the shape (`trip_count`,
/// `route_count`, `routes` most trips first) and an `example_trip_id` (smallest trip code with
/// stop times). Summaries (`example_shapes`) carry it per example (`example_<i>_shape_id`,
/// `example_<i>_*`). A point row (SHP_001–004/008) also gets its position (`lat`, `lon`) and
/// the nearest rows of the same shape with a position before and after it in the file
/// (`prev_lat`, `prev_lon`, `prev_line`, `next_*`); SHP_001 (no shape code) the shape codes of
/// the rows around it (`prev_shape_id`, `next_shape_id`) and that shape's routes (`shape_`);
/// SHP_008 the row that first used the order number (`first_line`, `first_lat`, `first_lon`).
/// GEO_006/007 the two points of the long stretch (`from_lat`, `from_lon`, `from_seq`,
/// `from_line`, `to_*`), counted as the geometry step counts them: in order, points without a
/// position break the line.
/// Shared native/WASM step; details only, counts are unchanged.
fn annotate_shape_context(all: &mut [gtfs_core::Notice], records: &EntityRecords) {
    use rustc_hash::FxHashMap;
    if !all
        .iter()
        .any(|n| SHAPE_CONTEXT_RULES.contains(&n.rule_id.as_str()))
    {
        return;
    }
    let ti = &records.trip_interns;
    let has_times = &records.stop_times_index.trip_id_set;
    // shape → (trips, routes → trips, example trip (has times, id)).
    type ShapeUse<'a> = (usize, FxHashMap<&'a str, usize>, Option<(bool, &'a str)>);
    let mut usage: FxHashMap<&str, ShapeUse<'_>> = FxHashMap::default();
    for t in &records.trips {
        let Some(shape) = ti.shape_id(t).filter(|s| !s.is_empty()) else {
            continue;
        };
        let e = usage.entry(shape).or_default();
        e.0 += 1;
        *e.1.entry(ti.route_id(t)).or_insert(0) += 1;
        let cand = (has_times.contains(t.trip_id.as_str()), t.trip_id.as_str());
        let better = match e.2 {
            None => true,
            Some((timed, id)) => (cand.0 && !timed) || (cand.0 == timed && cand.1 < id),
        };
        if better {
            e.2 = Some(cand);
        }
    }
    let describe = |shape: &str, prefix: &str| -> Vec<(String, String)> {
        let Some((trips, routes, example)) = usage.get(shape) else {
            return Vec::new();
        };
        let mut ranked: Vec<(&str, usize)> = routes.iter().map(|(&r, &c)| (r, c)).collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let top: Vec<&str> = ranked
            .iter()
            .take(STOP_CONTEXT_ROUTES)
            .map(|(r, _)| *r)
            .filter(|r| !r.is_empty())
            .collect();
        let mut out = vec![
            (format!("{prefix}trip_count"), trips.to_string()),
            (format!("{prefix}route_count"), routes.len().to_string()),
        ];
        if !top.is_empty() {
            out.push((format!("{prefix}routes"), top.join(",")));
        }
        if let Some((_, trip)) = example {
            out.push((format!("{prefix}example_trip_id"), trip.to_string()));
        }
        out
    };
    // Point rows: file line → record index (only the lines asked for).
    let wanted_lines: rustc_hash::FxHashSet<u64> = all
        .iter()
        .filter(|n| SHAPE_POINT_RULES.contains(&n.rule_id.as_str()))
        .filter_map(|n| n.line)
        .collect();
    let line_idx: FxHashMap<u64, usize> = records
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, p)| wanted_lines.contains(&p.line_u64()))
        .map(|(i, p)| (p.line_u64(), i))
        .collect();
    // Jump findings: shape → wanted segment indexes; then each shape's points in order.
    let mut jumps: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
    for n in all.iter() {
        if !SHAPE_JUMP_RULES.contains(&n.rule_id.as_str()) {
            continue;
        }
        let seg = n
            .details
            .as_ref()
            .and_then(|d| d.get("segment_index"))
            .and_then(|v| v.as_str().parse::<usize>().ok());
        // The feed summary names its example shape in `details.shape_id`.
        let named = n.details.as_ref().and_then(|d| d.get("shape_id")).map(|v| v.as_str());
        if let (Some(shape), Some(seg)) = (n.entity_id.as_deref().or(named), seg) {
            jumps.entry(shape).or_default().push(seg);
        }
    }
    // (shape, segment) → (from point, to point) as record indexes.
    let mut jump_points: FxHashMap<(String, usize), (usize, usize)> = FxHashMap::default();
    if !jumps.is_empty() {
        let mut points: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
        for (i, p) in records.shapes.iter().enumerate() {
            let id = records.shape_interns.id(p);
            if let Some((&key, _)) = jumps.get_key_value(id) {
                points.entry(key).or_default().push(i);
            }
        }
        for (shape, mut idx) in points {
            // Same order as the geometry step (sequence, then file order).
            idx.sort_by_key(|&i| records.shapes[i].shape_pt_sequence().unwrap_or(0));
            let wanted = &jumps[shape];
            let mut prev: Option<usize> = None;
            let mut seg = 0usize;
            for i in idx {
                let p = &records.shapes[i];
                if p.shape_pt_lat().is_none() || p.shape_pt_lon().is_none() {
                    prev = None;
                    continue;
                }
                if let Some(j) = prev {
                    if wanted.contains(&seg) {
                        jump_points.insert((shape.to_string(), seg), (j, i));
                    }
                    seg += 1;
                }
                prev = Some(i);
            }
        }
    }
    let shape_of = |i: usize| records.shape_interns.id(&records.shapes[i]);
    let coord_of = |i: usize| {
        let p = &records.shapes[i];
        p.shape_pt_lat().zip(p.shape_pt_lon())
    };
    // The nearest row of the same shape with a position, walking from `i` in one direction.
    let neighbour = |i: usize, up: bool| -> Option<usize> {
        let shape = shape_of(i);
        (1..=SHAPE_NEIGHBOUR_SCAN)
            .map_while(|k| if up { i.checked_sub(k) } else { Some(i + k) })
            .take_while(|&j| j < records.shapes.len() && shape_of(j) == shape)
            .find(|&j| coord_of(j).is_some())
    };
    for n in all.iter_mut() {
        if !SHAPE_CONTEXT_RULES.contains(&n.rule_id.as_str()) {
            continue;
        }
        let mut adds: Vec<(String, String)> = Vec::new();
        // A trip or stop finding about a shape (SHP_017/022) names it in `details.shape_id`.
        let shape_id: Option<String> = if n.entity_type == gtfs_core::EntityType::Shape {
            n.entity_id.clone()
        } else {
            n.details
                .as_ref()
                .and_then(|d| d.get("shape_id"))
                .map(|v| v.to_string())
        };
        match shape_id.as_deref() {
            Some(shape) => adds.extend(describe(shape, "")),
            None => {
                let examples: Vec<String> = n
                    .details
                    .as_ref()
                    .and_then(|d| d.get("example_shapes"))
                    .map(|v| {
                        v.as_str()
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                for (i, shape) in examples.iter().enumerate() {
                    adds.push((format!("example_{i}_shape_id"), shape.clone()));
                    adds.extend(describe(shape, &format!("example_{i}_")));
                }
            }
        }
        if let Some(&i) = n
            .line
            .filter(|_| SHAPE_POINT_RULES.contains(&n.rule_id.as_str()))
            .and_then(|l| line_idx.get(&l))
        {
            if let Some((la, lo)) = coord_of(i) {
                adds.push(("lat".to_string(), la.to_string()));
                adds.push(("lon".to_string(), lo.to_string()));
            }
            if shape_of(i).is_empty() {
                // SHP_001: the shape codes of the rows around the code-less one.
                let around = |j: Option<usize>| j.map(shape_of).filter(|s| !s.is_empty());
                let prev = around(i.checked_sub(1));
                let next = around(Some(i + 1).filter(|&j| j < records.shapes.len()));
                if let Some(p) = prev {
                    adds.push(("prev_shape_id".to_string(), p.to_string()));
                }
                if let Some(x) = next {
                    adds.push(("next_shape_id".to_string(), x.to_string()));
                }
                if let Some(shape) = prev.or(next) {
                    adds.extend(describe(shape, "shape_"));
                }
            } else {
                for (up, prefix) in [(true, "prev"), (false, "next")] {
                    if let Some(j) = neighbour(i, up) {
                        let (la, lo) = coord_of(j).unwrap_or_default();
                        adds.push((format!("{prefix}_lat"), la.to_string()));
                        adds.push((format!("{prefix}_lon"), lo.to_string()));
                        adds.push((
                            format!("{prefix}_line"),
                            records.shapes[j].line_u64().to_string(),
                        ));
                    }
                }
                if n.rule_id == SHP008_RULE {
                    // The row that first used this order number in the same shape.
                    let seq = records.shapes[i].shape_pt_sequence();
                    let first = records.shapes[..i]
                        .iter()
                        .rev()
                        .take_while(|p| records.shape_interns.id(p) == shape_of(i))
                        .find(|p| p.shape_pt_sequence() == seq && seq.is_some());
                    if let Some(p) = first {
                        adds.push(("first_line".to_string(), p.line_u64().to_string()));
                        if let (Some(la), Some(lo)) = (p.shape_pt_lat(), p.shape_pt_lon()) {
                            adds.push(("first_lat".to_string(), la.to_string()));
                            adds.push(("first_lon".to_string(), lo.to_string()));
                        }
                    }
                }
            }
        }
        if SHAPE_JUMP_RULES.contains(&n.rule_id.as_str()) {
            let seg = n
                .details
                .as_ref()
                .and_then(|d| d.get("segment_index"))
                .and_then(|v| v.as_str().parse::<usize>().ok());
            let pair = shape_id
                .as_deref()
                .zip(seg)
                .and_then(|(shape, seg)| jump_points.get(&(shape.to_string(), seg)));
            if let Some(&(a, b)) = pair {
                for (prefix, i) in [("from", a), ("to", b)] {
                    let p = &records.shapes[i];
                    let (la, lo) = coord_of(i).unwrap_or_default();
                    adds.push((format!("{prefix}_lat"), la.to_string()));
                    adds.push((format!("{prefix}_lon"), lo.to_string()));
                    adds.push((format!("{prefix}_line"), p.line_u64().to_string()));
                    if let Some(seq) = p.shape_pt_sequence() {
                        adds.push((format!("{prefix}_seq"), seq.to_string()));
                    }
                }
            }
        }
        if adds.is_empty() {
            continue;
        }
        let d = n.details.get_or_insert_with(Default::default);
        for (k, v) in adds {
            d.insert(k, v);
        }
    }
}

/// Stop findings whose planner card names the trips, routes and neighbouring stops of the stop.
const STOP_CONTEXT_RULES: [&str; 34] = [
    "STP_001", "STP_003", "STP_006", "STP_007", "STP_008", "STP_009", "STP_010", "STP_012",
    "STP_013", "STP_014", "STP_015", "STP_016", "STP_017", "STP_019", "STP_022", "STP_023",
    "STP_024", "STP_026", "STP_028", "STP_029", "STP_031", "STP_033", "STP_036", "STP_039",
    "STP_040", "STP_041", "STP_044", "GEO_002", "GEO_009", "GEO_012", "GEO_015", "GEO_016",
    "GEO_019", "GEO_022",
];
/// STP_032 summary: per example platform, the nearest station within this distance (a likely
/// parent).
const STP032_STATION_KM: f64 = 1.0;
/// STP_033 (stop without fare zone): zones of the stops before and after it, and for the
/// summary how many stops do have a zone.
const STP033_RULE: &str = "STP_033";
const SHP008_RULE: &str = "SHP_008";
// Rule ids of the context tables above, named apart from their `details` keys.
const STP032_RULE: &str = "STP_032";
const STP039_RULE: &str = "STP_039";
const STP045_RULE: &str = "STP_045";
/// Stop findings about a second stop, which gets the same context under a prefix: the other stop
/// of a close pair (`other_`), the used stop near an unused one (`nearest_`).
const STOP_CONTEXT_OTHER: [(&str, &str, &str); 4] = [
    ("STP_016", "other_stop_id", "other_"),
    ("STP_017", "other_stop_id", "other_"),
    (STP039_RULE, "other_stop_id", "other_"),
    ("STP_020", "nearest_used_stop_id", "nearest_"),
];
/// Findings whose example stops (`example_stop_ids`) get the same context, per example: the
/// STP_004/005 feed summaries, the other stops of a GEO_012 cluster (its own stop gets the
/// plain context too), the far stops of GEO_014 and the first stops of GEO_018.
const STOP_CONTEXT_SUMMARIES: [&str; 5] = ["STP_004", "STP_005", "GEO_012", "GEO_014", "GEO_018"];
/// Routes listed per stop (most trips first).
const STOP_CONTEXT_ROUTES: usize = 5;

/// Planner context for stop findings: how many trips and routes call at the stop (`trip_count`,
/// `route_count`, `routes` most trips first) and one trip through it with the stops before and
/// after (`example_trip_id`, `prev_stop_id`, `next_stop_id`, `stop_sequence`) — where a stop
/// without a usable position belongs on the map. STP_004/005 summaries carry the same keys per
/// example stop (`example_<i>_stop_id`, `example_<i>_*`). The example trip is the smallest trip
/// code calling at the stop. Shared native/WASM step; details only, counts are unchanged.
fn annotate_stop_context(all: &mut [gtfs_core::Notice], records: &EntityRecords) {
    use rustc_hash::{FxHashMap, FxHashSet};
    let summary_stops = |n: &gtfs_core::Notice| -> Vec<String> {
        n.details
            .as_ref()
            .and_then(|d| d.get("example_stop_ids"))
            .map(|v| {
                v.as_str()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };
    let other_stop = |n: &gtfs_core::Notice| -> Option<(String, &'static str)> {
        let (_, key, prefix) = STOP_CONTEXT_OTHER
            .iter()
            .find(|(rule, _, _)| *rule == n.rule_id.as_str())?;
        let id = n.details.as_ref()?.get(key)?.to_string();
        Some((id, prefix))
    };
    let mut wanted: FxHashSet<String> = FxHashSet::default();
    for n in all.iter() {
        if let Some((id, _)) = other_stop(n) {
            wanted.insert(id);
        }
        if STOP_CONTEXT_RULES.contains(&n.rule_id.as_str()) {
            if let Some(id) = n.entity_id.as_deref().filter(|v| !v.is_empty()) {
                wanted.insert(id.to_string());
            }
        }
        if STOP_CONTEXT_SUMMARIES.contains(&n.rule_id.as_str()) {
            wanted.extend(summary_stops(n));
        }
    }
    // STP_032: per example platform (they belong to no station), the nearest station.
    // Platform summaries whose example platforms (`details[key]`) get the nearest station.
    const PLATFORM_STATION_SUMMARIES: [(&str, &str); 2] = [
        (STP032_RULE, "example_platforms"),
        (STP045_RULE, "example_stops"),
    ];
    for n in all.iter_mut() {
        let Some(&(_, key)) = PLATFORM_STATION_SUMMARIES
            .iter()
            .find(|(rule, _)| *rule == n.rule_id.as_str())
        else {
            continue;
        };
        let examples: Vec<String> = n
            .details
            .as_ref()
            .and_then(|d| d.get(key))
            .map(|v| {
                v.as_str()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let mut adds = Vec::new();
        for (i, id) in examples.iter().enumerate() {
            adds.push((format!("example_{i}_stop_id"), id.clone()));
            let Some((lat, lon)) = records
                .stops
                .iter()
                .find(|s| &s.stop_id == id)
                .and_then(|s| s.stop_lat.zip(s.stop_lon))
            else {
                continue;
            };
            let nearest = records
                .stops
                .iter()
                .filter(|s| s.location_type == Some(1))
                .filter_map(|s| {
                    let (sla, slo) = s.stop_lat.zip(s.stop_lon)?;
                    Some((
                        crate::k5_derived::haversine_km(lat, lon, sla, slo),
                        s.stop_id.as_str(),
                    ))
                })
                .filter(|(km, _)| *km <= STP032_STATION_KM)
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
            if let Some((km, sid)) = nearest {
                adds.push((format!("example_{i}_nearest_station_id"), sid.to_string()));
                adds.push((
                    format!("example_{i}_nearest_station_m"),
                    format!("{:.0}", km * 1000.0),
                ));
            }
        }
        let d = n.details.get_or_insert_with(Default::default);
        for (k, v) in adds {
            d.insert(k, v);
        }
    }
    // STP_033: which stops do carry a fare zone (the summary says how many; a stop finding
    // reads its neighbours' zones at the end).
    let zone_of: FxHashMap<&str, &str> = records
        .stops
        .iter()
        .filter_map(|s| {
            let z = s
                .row
                .get("zone_id")
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())?;
            Some((s.stop_id.as_str(), z))
        })
        .collect();
    for n in all
        .iter_mut()
        .filter(|n| n.rule_id == STP033_RULE && n.entity_id.is_none())
    {
        n.details
            .get_or_insert_with(Default::default)
            .insert("zoned_stops".to_string(), zone_of.len().to_string());
    }
    // STP_014: the feed's own timezone, the likely value for a stop.
    let agency_timezone = records
        .agencies
        .iter()
        .map(|a| a.agency_timezone.trim())
        .find(|tz| !tz.is_empty())
        .map(str::to_string);
    if let Some(tz) = &agency_timezone {
        for n in all.iter_mut().filter(|n| n.rule_id == "STP_014") {
            n.details
                .get_or_insert_with(Default::default)
                .insert("agency_timezone".to_string(), tz.clone());
        }
    }
    if wanted.is_empty() {
        return;
    }
    let idx = &records.stop_times_index;
    // Wanted stop → its place in `ctx`; `slot_at` finds it by stop number for the stop_times rows.
    let mut slot_of: FxHashMap<&str, usize> = FxHashMap::default();
    let mut slot_at: Vec<u32> = vec![u32::MAX; idx.stop_intern.len()];
    for stop in &wanted {
        if let Some(&i) = idx.stop_id_to_idx.get(stop.as_str()) {
            slot_at[i as usize] = slot_of.len() as u32;
            slot_of.insert(stop.as_str(), slot_of.len());
        }
    }
    if slot_of.is_empty() {
        return;
    }
    let ti = &records.trip_interns;
    // Routes by their number in `trip_interns`.
    let trip_route: FxHashMap<&str, u32> = records
        .trips
        .iter()
        .map(|t| (t.trip_id.as_str(), t.route_idx))
        .collect();
    // Per wanted stop: (trips, routes → trips, example (trip, prev, next, sequence)).
    type Example<'a> = (&'a str, &'a str, &'a str, u32);
    type StopContext<'a> = (usize, FxHashMap<u32, usize>, Option<Example<'a>>);
    let mut ctx: Vec<StopContext<'_>> = vec![Default::default(); slot_of.len()];
    let mut last_trip: Vec<usize> = vec![usize::MAX; slot_of.len()];
    for (trip_no, (trip, &(start, end))) in idx.trip_ranges.iter().enumerate() {
        let rows = &idx.rows[start as usize..end as usize];
        let mut route_of_trip: Option<Option<u32>> = None;
        for (k, st) in rows.iter().enumerate() {
            let slot = match slot_at.get(st.stop_idx as usize) {
                Some(&slot) if slot != u32::MAX => slot as usize,
                _ => continue,
            };
            // A stop repeated within one trip counts that trip once.
            if std::mem::replace(&mut last_trip[slot], trip_no) == trip_no {
                continue;
            }
            let entry = &mut ctx[slot];
            entry.0 += 1;
            let route =
                *route_of_trip.get_or_insert_with(|| trip_route.get(trip.as_str()).copied());
            if let Some(route) = route {
                *entry.1.entry(route).or_insert(0) += 1;
            }
            if entry.2.is_none_or(|e| trip.as_str() < e.0) {
                let prev = k
                    .checked_sub(1)
                    .map(|p| idx.stop_id_of_idx(rows[p].stop_idx))
                    .unwrap_or("");
                let next = rows
                    .get(k + 1)
                    .map(|r| idx.stop_id_of_idx(r.stop_idx))
                    .unwrap_or("");
                entry.2 = Some((trip.as_str(), prev, next, st.sequence));
            }
        }
    }
    let describe = |sid: &str, prefix: &str| -> Vec<(String, String)> {
        let Some((trips, routes, example)) =
            slot_of.get(sid).map(|&slot| &ctx[slot]).filter(|c| c.0 > 0)
        else {
            return Vec::new();
        };
        let mut out = vec![
            (format!("{prefix}trip_count"), trips.to_string()),
            (format!("{prefix}route_count"), routes.len().to_string()),
        ];
        let mut ranked: Vec<(&str, usize)> = routes
            .iter()
            .map(|(&r, &c)| (ti.route_ids.get(r as usize).map_or("", |id| id.as_str()), c))
            .collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let top: Vec<&str> = ranked
            .iter()
            .take(STOP_CONTEXT_ROUTES)
            .map(|(r, _)| *r)
            .filter(|r| !r.is_empty())
            .collect();
        if !top.is_empty() {
            out.push((format!("{prefix}routes"), top.join(",")));
        }
        if let Some((trip, prev, next, seq)) = example {
            out.push((format!("{prefix}example_trip_id"), trip.to_string()));
            if !prev.is_empty() {
                out.push((format!("{prefix}prev_stop_id"), prev.to_string()));
            }
            if !next.is_empty() {
                out.push((format!("{prefix}next_stop_id"), next.to_string()));
            }
            if *seq != u32::MAX {
                out.push((format!("{prefix}stop_sequence"), seq.to_string()));
            }
        }
        out
    };
    let examples = |n: &gtfs_core::Notice| -> Vec<(String, String)> {
        summary_stops(n)
            .iter()
            .enumerate()
            .flat_map(|(i, sid)| {
                let mut v = vec![(format!("example_{i}_stop_id"), sid.clone())];
                v.extend(describe(sid, &format!("example_{i}_")));
                v
            })
            .collect()
    };
    for n in all.iter_mut() {
        let other: Vec<(String, String)> = other_stop(n)
            .map(|(id, prefix)| describe(&id, prefix))
            .unwrap_or_default();
        let summary = STOP_CONTEXT_SUMMARIES.contains(&n.rule_id.as_str());
        let adds: Vec<(String, String)> = if STOP_CONTEXT_RULES.contains(&n.rule_id.as_str()) {
            match n.entity_id.as_deref() {
                Some(id) => {
                    let mut v: Vec<(String, String)> =
                        describe(id, "").into_iter().chain(other).collect();
                    if summary {
                        v.extend(examples(n));
                    }
                    v
                }
                None => continue,
            }
        } else if n.rule_id == "STP_020" {
            other
        } else if summary {
            examples(n)
        } else {
            continue;
        };
        if adds.is_empty() {
            continue;
        }
        let d = n.details.get_or_insert_with(Default::default);
        for (k, v) in adds {
            d.insert(k, v);
        }
    }
    // STP_033: the fare zones around the stop on its example trip.
    for n in all
        .iter_mut()
        .filter(|n| n.rule_id == STP033_RULE && n.entity_id.is_some())
    {
        let d = n.details.get_or_insert_with(Default::default);
        for (key, out) in [("prev_stop_id", "prev_zone"), ("next_stop_id", "next_zone")] {
            let zone = d.get(key).and_then(|id| zone_of.get(id.as_str()).copied());
            if let Some(zone) = zone {
                d.insert(out.to_string(), zone.to_string());
            }
        }
    }
}

/// Calendar findings whose planner card names the trips and routes running on the calendar(s).
const CALENDAR_USAGE_RULES: [&str; 32] = [
    "CAL_001", "CAL_002", "CAL_003", "CAL_004", "CAL_005", "CAL_006", "CAL_007", "CAL_008",
    "CAL_009", "CAL_010", "CAL_011", "CAL_012", "CAL_013", "CAL_014", "CAL_015", "CAL_016",
    "CAL_017", "CAL_018", "CAL_021", "CAL_023", "CAL_024", "CAL_025", "OPR_011", "OPR_012",
    "OPR_016", "TRP_023", "TRP_026", "CLD_002", "CLD_004", "CLD_005", "CLD_006", "CLD_007",
];
/// ARC_033 groups (one per distinct broken value) carry their rows' record ids. Here:
/// - trip files: the trips become `group_<i>_routes` (most rows first) and one `group_<i>_trip`
///   for the map; the id list itself is dropped.
/// - `group_<i>_stop` is kept only when the broken value IS that stop's name (quotes and spacing
///   aside): the planner then fixes ONE stop name, not hundreds of rows (mdb-1151: a stop name
///   with quotes repeated as stop_headsign on 216 rows). In stops.txt a broken stop_name names
///   its own stop.
///
/// Details only: counts, texts and severities are unchanged.
fn annotate_arc033_groups(all: &mut [gtfs_core::Notice], records: &EntityRecords) {
    use rustc_hash::FxHashMap;
    if !all.iter().any(|n| n.rule_id == "ARC_033") {
        return;
    }
    let norm = |s: &str| s.replace('"', "").split_whitespace().collect::<Vec<_>>().join(" ");
    let stop_names: FxHashMap<&str, &str> = records
        .stops
        .iter()
        .filter_map(|s| s.stop_name.as_deref().map(|n| (s.stop_id.as_str(), n)))
        .collect();
    let ti = &records.trip_interns;
    let route_of: FxHashMap<&str, &str> = if all.iter().any(|n| {
        n.rule_id == "ARC_033" && matches!(n.file.as_deref(), Some("stop_times.txt" | "trips.txt" | "frequencies.txt"))
    }) {
        records.trips.iter().map(|t| (t.trip_id.as_str(), ti.route_id(t))).collect()
    } else {
        FxHashMap::default()
    };
    for n in all.iter_mut().filter(|n| n.rule_id == "ARC_033") {
        let trip_file = matches!(n.file.as_deref(), Some("stop_times.txt" | "trips.txt" | "frequencies.txt"));
        let stops_file = n.file.as_deref() == Some("stops.txt");
        let Some(d) = n.details.as_mut() else { continue };
        for i in 0.. {
            let Some(value) = d.get(&format!("group_{i}_value")).cloned() else { break };
            let ids_key = format!("group_{i}_ids");
            let ids: Vec<String> = d
                .get(&ids_key)
                .map(|v| v.split(',').map(str::to_string).collect())
                .unwrap_or_default();
            if trip_file {
                let mut count: FxHashMap<&str, usize> = FxHashMap::default();
                for id in &ids {
                    if let Some(r) = route_of.get(id.as_str()).filter(|r| !r.is_empty()) {
                        *count.entry(r).or_default() += 1;
                    }
                }
                let mut routes: Vec<(&str, usize)> = count.into_iter().collect();
                routes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
                if !routes.is_empty() {
                    d.insert(
                        format!("group_{i}_routes"),
                        routes.iter().map(|(r, _)| *r).collect::<Vec<_>>().join(","),
                    );
                }
                if let Some(first) = ids.first() {
                    d.insert(format!("group_{i}_trip"), first.clone());
                }
                d.remove(&ids_key);
            }
            let field = d.get(&format!("group_{i}_field")).cloned().unwrap_or_default();
            let stop_key = format!("group_{i}_stop");
            if stops_file && field == "stop_name" {
                if let Some(first) = ids.first() {
                    d.insert(stop_key, first.clone());
                }
            } else if let Some(stop) = d.get(&stop_key).cloned() {
                let same = stop_names
                    .get(stop.as_str())
                    .is_some_and(|name| !value.ends_with('…') && norm(name) == norm(&value));
                if !same {
                    d.remove(&stop_key);
                }
            }
        }
    }
}

/// Routes listed per calendar finding (most trips first).
const CALENDAR_USAGE_ROUTES: usize = 10;

/// Runs `annotate` once for every notice, on all cores where the build has threads. It may change
/// only the notice it is given, so the order does not matter.
pub(crate) fn for_each_notice(
    notices: &mut [gtfs_core::Notice],
    annotate: impl Fn(&mut gtfs_core::Notice) + Send + Sync,
) {
    #[cfg(feature = "parallel")]
    {
        use rayon::prelude::*;
        notices.par_iter_mut().with_min_len(1024).for_each(annotate);
    }
    #[cfg(not(feature = "parallel"))]
    notices.iter_mut().for_each(annotate);
}

/// Planner context for the calendar findings (CAL_001–CAL_025 but CAL_020/022, and the CLD calendar exceptions): which trips and routes run on the
/// calendar(s) the finding is about — `trip_count`, `route_count`, the routes with the most trips
/// (`route_<i>_{route_id,trips,example_trip_id}`) and one `example_trip_id` to draw on the map
/// (a trip with stop times first, in file order). A service finding is about its own calendar;
/// CAL_007/008/012/013/016 summaries about the calendars in `details.services`; CAL_009 about every
/// calendar, CAL_015/OPR_016 about every calendar with trips; OPR_011/012 about their calendar; CAL_025 (a calendar row) about its own. Runs after aggregation (the summaries carry their full calendar list then) in the
/// shared native/WASM step. Details only: counts, texts and severities are unchanged.
fn annotate_calendar_usage(all: &mut [gtfs_core::Notice], records: &EntityRecords) {
    use rustc_hash::FxHashMap;
    if !all
        .iter()
        .any(|n| CALENDAR_USAGE_RULES.contains(&n.rule_id.as_str()))
    {
        return;
    }
    let ti = &records.trip_interns;
    let has_times = &records.stop_times_index.trip_id_set;
    // service → route → (trips, example trip, example has stop times); trips in file order.
    let mut usage: FxHashMap<&str, FxHashMap<&str, (usize, &str, bool)>> = FxHashMap::default();
    for t in &records.trips {
        let service = ti.service_id(t);
        if service.is_empty() {
            continue;
        }
        let entry = usage
            .entry(service)
            .or_default()
            .entry(ti.route_id(t))
            .or_insert((0, "", false));
        entry.0 += 1;
        let timed = has_times.contains(t.trip_id.as_str());
        if entry.1.is_empty() || (timed && !entry.2) {
            entry.1 = t.trip_id.as_str();
            entry.2 = timed;
        }
    }
    for_each_notice(all, |n| {
        if !CALENDAR_USAGE_RULES.contains(&n.rule_id.as_str()) {
            return;
        }
        let mut services: Vec<String> = if n.rule_id == "CAL_009" {
            records
                .calendars
                .iter()
                .filter(|c| !c.service_id.is_empty())
                .map(|c| c.service_id.clone())
                .collect()
        } else if n.rule_id == "CAL_015" || n.rule_id == "OPR_016" || n.rule_id == "TRP_023" {
            // No calendar runs yet: every trip of the feed waits for the first service date.
            usage.keys().map(|s| s.to_string()).collect()
        } else if n.rule_id == "TRP_026" {
            // A trip finding about its calendar: the calendar is the observed service_id.
            n.observed_value.clone().into_iter().collect()
        } else if n.entity_type == gtfs_core::EntityType::Service || n.rule_id == "CAL_025" {
            // CAL_025 is a calendar row finding: its record is the calendar itself.
            n.entity_id.clone().into_iter().collect()
        } else {
            n.details
                .as_ref()
                .and_then(|d| d.get("services"))
                .map(|list| {
                    list.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default()
        };
        services.sort_unstable();
        services.dedup();
        if services.is_empty() {
            return;
        }
        // Routes across the calendars: summed trips; the example comes from the first calendar
        // (sorted) that has one, preferring a trip with stop times.
        let mut routes: std::collections::BTreeMap<&str, (usize, &str, bool)> =
            std::collections::BTreeMap::new();
        for service in &services {
            let Some(by_route) = usage.get(service.as_str()) else {
                continue;
            };
            for (&route, &(trips, example, timed)) in by_route {
                let entry = routes.entry(route).or_insert((0, "", false));
                entry.0 += trips;
                if entry.1.is_empty() || (timed && !entry.2) {
                    entry.1 = example;
                    entry.2 = timed;
                }
            }
        }
        let trip_count: usize = routes.values().map(|v| v.0).sum();
        let mut ranked: Vec<_> = routes.into_iter().collect();
        ranked.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(b.0)));
        let details = n.details.get_or_insert_with(Default::default);
        details.insert("trip_count", trip_count.to_string());
        details.insert("route_count", ranked.len().to_string());
        let example = ranked.iter().find(|(_, v)| v.2).or(ranked.first());
        if let Some((_, (_, trip, _))) = example {
            details.insert("example_trip_id", trip.to_string());
        }
        for (i, (route, (trips, trip, _))) in
            ranked.into_iter().take(CALENDAR_USAGE_ROUTES).enumerate()
        {
            details.insert(format!("route_{i}_route_id"), route.to_string());
            details.insert(format!("route_{i}_trips"), trips.to_string());
            details.insert(format!("route_{i}_example_trip_id"), trip.to_string());
        }
    });
}

pub fn build_name_index(
    records: &EntityRecords,
    notices: &[gtfs_core::Notice],
) -> gtfs_core::NameIndex {
    const LARGE_FEED_TRIP_CAP: usize = 60_000;
    build_name_index_impl(records, notices, records.trips.len() > LARGE_FEED_TRIP_CAP)
}

/// Implementation of [`build_name_index`], separated so tests can force `large_feed_mode`
/// (the 60,000-trip threshold is impractical to construct in a unit test).
pub(crate) fn build_name_index_impl(
    records: &EntityRecords,
    notices: &[gtfs_core::Notice],
    large_feed_mode: bool,
) -> gtfs_core::NameIndex {
    use std::collections::BTreeMap;

    // ── LARGE-FEED MEMORY MODE (#15 large_feed_memory_mode) ──────────────────────
    // On a very large feed, name_index's heavy fields cause an OOM while serializing to JS (to_js)
    // (100+ MB JSON, exceeding the 4 GB ceiling). DETERMINISTIC threshold (entity count—not
    // runtime memory—for reproducibility).
    //
    // 2026-07-25 FIX—the maps were completely emptied above the threshold, justified by
    // "a map cannot be drawn at that scale". That was wrong: a map opens for ONE notice,
    // not the whole feed. On VBB (282k trips), the result was that stops disappeared for shape
    // rules and the map icon never appeared for trip/route rules.
    //
    // Now FILTER instead of emptying: populate only entities mentioned by a notice.
    // Memory is bounded by the number of notices (not feed size)—a few thousand instead of
    // 282k trips on VBB. Behavior is UNCHANGED for small/normal feeds (the filter means "all").
    const SHAPE_PT_CAP: usize = 800_000;
    // ⚠️ IDS ARE CHEAP, GEOMETRY IS EXPENSIVE (2026-07-25 measurement). I tried filtering
    // shape_coords by notices before serialization: on VBB, a ROUTE notice (OPR_001=3004) pulled
    // all trips for that route, which pulled all their shapes, turning the filter into "all"; to_js
    // jumped from 3,079 → 3,591 MB (+512 MB, dangerously close to the 4 GB ceiling)—4.7M shape points.
    // Geometry is NEVER serialized for a large feed; the UI fetches it on demand for one notice
    // (rerunning requestShapeCoords + buildMapOptions). Filtering applies only to ID maps:
    // trip_stops/trip_shapes/shape_trips/route_shapes are a few hundred KB, and they already
    // restore the map icon and stops.
    let skip_shape_coords = records.shapes.len() > SHAPE_PT_CAP || large_feed_mode;

    // ALL ID candidates mentioned by notices (entity_id + details values). No rule-specific
    // knowledge is needed: SHP_014's details.trip_id and OPR_008's bad_seg stops always arrive here.
    // The candidate pool is then intersected with the real ID sets.
    let mut cand: std::collections::HashSet<&str> = std::collections::HashSet::new();
    if large_feed_mode {
        for n in notices {
            if let Some(e) = n.entity_id.as_deref() {
                cand.insert(e);
            }
            if let Some(d) = &n.details {
                for v in d.values() {
                    // Comma-separated ID lists (ctx_a/ctx_b/stops/pattern_trips).
                    for part in v.split(',') {
                        let p = part.trim();
                        if !p.is_empty() {
                            cand.insert(p);
                        }
                    }
                }
            }
        }
    }
    // Interest sets—notice-referenced entities in large-feed mode, otherwise "all".
    let ti_f = &records.trip_interns;
    let mut want_trip: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut want_shape: std::collections::HashSet<&str> = std::collections::HashSet::new();
    if large_feed_mode {
        // 1) Notices with a direct shape entity (SHP_*/GEO_006/007). Intersect in one pass—scanning
        //    shapes.txt per candidate would be O(candidate × point) (4.7M points on VBB).
        for p in &records.shapes {
            let sid = records.shape_interns.id(p);
            if cand.contains(sid) {
                want_shape.insert(sid);
            }
        }
        // 2) Trips: keep a trip if a notice touches the trip, route, or shape. For shape-entity
        //    rules, stops are drawn through shape_trips → trip_stops, so the representative trip
        //    for that shape must also be kept (otherwise "shape exists, no stops" would remain).
        for t in &records.trips {
            let tid = t.trip_id.as_str();
            let sid = ti_f.shape_id(t).unwrap_or("");
            // Do NOT pull in route-candidate trips: the UI's route map draws only route_shapes →
            // shapes and does not show stops. It would pull hundreds of trips and shapes for one
            // route notice, making the filter meaningless.
            let shape_hit = !sid.is_empty() && (cand.contains(sid) || want_shape.contains(sid));
            if cand.contains(tid) || shape_hit {
                want_trip.insert(tid);
                if !sid.is_empty() {
                    want_shape.insert(sid);
                }
            }
        }
        // 3) Route candidates: only SHAPE IDs (no trips; geometry is not serialized anyway).
        //    The UI route map draws at most 4 shapes → limit to 4 per route.
        //    Trips were decided in step 2, so this pass is SEPARATE: shapes added here must not
        //    pull in new trips.
        let mut per_route: std::collections::BTreeMap<&str, u8> = std::collections::BTreeMap::new();
        for t in &records.trips {
            let rid = ti_f.route_id(t);
            if !cand.contains(rid) {
                continue;
            }
            let Some(sid) = ti_f.shape_id(t).filter(|s| !s.is_empty()) else {
                continue;
            };
            if want_shape.contains(sid) {
                continue;
            }
            let n = per_route.entry(rid).or_insert(0);
            if *n >= 4 {
                continue;
            }
            *n += 1;
            want_shape.insert(sid);
        }
    }
    let keep_trip = |id: &str| !large_feed_mode || want_trip.contains(id);
    let keep_shape = |id: &str| !large_feed_mode || want_shape.contains(id);

    let stops: BTreeMap<String, String> = records
        .stops
        .iter()
        .filter_map(|r| r.stop_name.as_ref().map(|n| (r.stop_id.clone(), n.clone())))
        .collect();

    let routes: BTreeMap<String, String> = records
        .routes
        .iter()
        .map(|r| {
            let name = r
                .route_short_name
                .as_deref()
                .or(r.route_long_name.as_deref())
                .unwrap_or("")
                .to_string();
            (r.route_id.clone(), name)
        })
        .filter(|(_, n)| !n.is_empty())
        .collect();

    let ti = &records.trip_interns;

    // Per-trip label maps (#15): skipped in large-feed mode → notices show raw trip_id values.
    let trips: BTreeMap<String, String> = records
        .trips
        .iter()
        .filter(|r| keep_trip(r.trip_id.as_str()))
        .filter_map(|r| {
            ti.headsign(r)
                .map(|h| (r.trip_id.to_string(), h.to_string()))
        })
        .collect();

    let trip_routes: BTreeMap<String, String> = records
        .trips
        .iter()
        .filter(|r| keep_trip(r.trip_id.as_str()))
        .map(|r| (r.trip_id.to_string(), ti.route_id(r).to_string()))
        .collect();

    // trip_id → direction_id ("0"/"1"); trips without direction information are excluded.
    let trip_directions: BTreeMap<String, String> = records
        .trips
        .iter()
        .filter(|r| keep_trip(r.trip_id.as_str()))
        .filter_map(|r| {
            r.direction_id
                .map(|d| (r.trip_id.to_string(), d.to_string()))
        })
        .collect();

    let stop_coords: BTreeMap<String, [f64; 2]> = records
        .stops
        .iter()
        .filter_map(|r| {
            if let (Some(lat), Some(lon)) = (r.stop_lat, r.stop_lon) {
                Some((r.stop_id.clone(), [lat, lon]))
            } else {
                None
            }
        })
        .collect();

    // trip_id → first departure time "HH:MM" (skipped in large-feed mode).
    let trip_first_dep: BTreeMap<String, String> = records
        .stop_times_index
        .iter_trips()
        .filter(|(trip_id, _)| keep_trip(trip_id.as_str()))
        .filter_map(|(trip_id, stops)| {
            stops
                .first()
                .and_then(|s| s.departure_time())
                .map(|(h, m, _)| (trip_id.to_string(), format!("{:02}:{:02}", h % 24, m)))
        })
        .collect();

    // shape_id → unique [[route_id, direction]] list (map; skipped in large-feed mode).
    let shape_routes: BTreeMap<String, Vec<[String; 2]>> = {
        let mut seen: std::collections::HashSet<(String, String, String)> =
            std::collections::HashSet::new();
        let mut map: BTreeMap<String, Vec<[String; 2]>> = BTreeMap::new();
        for trip in &records.trips {
            let Some(shape_id) = ti.shape_id(trip) else {
                continue;
            };
            if !keep_shape(shape_id) {
                continue;
            }
            let rid = ti.route_id(trip);
            // The direction is the raw direction_id, the same value as `trip_directions`: the
            // planner map compares the two to pick a route's shape in the trip's direction.
            // ("Gidiş"/"Dönüş" here never matched "0"/"1", so that lookup always failed.)
            let dir = match trip.direction_id {
                Some(0) => "0",
                Some(1) => "1",
                _ => "",
            };
            let key = (shape_id.to_string(), rid.to_string(), dir.to_string());
            if seen.insert(key) {
                map.entry(shape_id.to_string())
                    .or_default()
                    .push([rid.to_string(), dir.to_string()]);
            }
        }
        map
    };

    // shape_id → ordered [[lat, lon]] point list (for map rendering).
    // #15: skipped for very large feeds (serialization OOM prevention).
    let shape_coords: BTreeMap<String, Vec<[f64; 2]>> = if skip_shape_coords {
        BTreeMap::new()
    } else {
        let mut pts: Vec<(&str, u32, f64, f64)> = records
            .shapes
            .iter()
            .filter(|s| keep_shape(records.shape_interns.id(s)))
            .filter_map(|s| {
                let lat = s.shape_pt_lat()?;
                let lon = s.shape_pt_lon()?;
                Some((
                    records.shape_interns.id(s),
                    s.shape_pt_sequence().unwrap_or(0),
                    lat,
                    lon,
                ))
            })
            .collect();
        pts.sort_unstable_by_key(|&(id, seq, _, _)| (id, seq));
        let mut map: BTreeMap<String, Vec<[f64; 2]>> = BTreeMap::new();
        for (id, _, lat, lon) in pts {
            map.entry(id.to_string()).or_default().push([lat, lon]);
        }
        map
    };

    // trip_id → shape_id (map; skipped in large-feed mode).
    let trip_shapes: BTreeMap<String, String> = records
        .trips
        .iter()
        .filter(|t| keep_trip(t.trip_id.as_str()))
        .filter_map(|t| {
            ti.shape_id(t)
                .map(|s| (t.trip_id.to_string(), s.to_string()))
        })
        .collect();

    // trip_id → [stop_id, ...] ordered by stop_sequence (map; in large feeds, trips touched by notices).
    let trip_stops: BTreeMap<String, Vec<String>> = records
        .stop_times_index
        .iter_trips()
        .filter(|(trip_id, _)| keep_trip(trip_id.as_str()))
        .map(|(trip_id, stops)| {
            let stm_idx = &records.stop_times_index;
            let mut ids: Vec<String> = stops
                .iter()
                .filter(|s| s.stop_idx != u32::MAX)
                .map(|s| stm_idx.stop_id_of(s).to_string())
                .collect();
            ids.dedup();
            (trip_id.to_string(), ids)
        })
        .collect();

    // The map uses one pin per physical stop, but retains the source stop_sequence
    // alongside it so planner popups can identify the exact position in the trip.
    let trip_stop_sequences: BTreeMap<String, Vec<u32>> = records
        .stop_times_index
        .iter_trips()
        .filter(|(trip_id, _)| keep_trip(trip_id.as_str()))
        .map(|(trip_id, stops)| {
            let stm_idx = &records.stop_times_index;
            let mut ids: Vec<String> = Vec::new();
            let mut sequences: Vec<u32> = Vec::new();
            for stop in stops.iter().filter(|s| s.stop_idx != u32::MAX) {
                let id = stm_idx.stop_id_of(stop).to_string();
                if ids.last().map(String::as_str) == Some(id.as_str()) {
                    continue;
                }
                ids.push(id);
                sequences.push(stop.sequence);
            }
            (trip_id.to_string(), sequences)
        })
        .collect();

    // shape_id → first trip_id (map; skipped in large-feed mode).
    let shape_trips: BTreeMap<String, String> = {
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        for t in &records.trips {
            if let Some(shape_id) = ti.shape_id(t) {
                if !keep_shape(shape_id) || !keep_trip(t.trip_id.as_str()) {
                    continue;
                }
                map.entry(shape_id.to_string())
                    .or_insert_with(|| t.trip_id.to_string());
            }
        }
        map
    };

    // route_id → [distinct shape_ids] (terminus map; skipped in large-feed mode).
    let route_shapes: BTreeMap<String, Vec<String>> = {
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for t in &records.trips {
            if let Some(shape_id) = ti.shape_id(t) {
                if !keep_shape(shape_id) {
                    continue;
                }
                let v = map.entry(ti.route_id(t).to_string()).or_default();
                if !v.iter().any(|s: &String| s == shape_id) {
                    v.push(shape_id.to_string());
                }
            }
        }
        map
    };

    // route_id → [route_color, route_text_color]; invalid hex is omitted, and missing text color stays empty.
    let is_hex6 = |v: &str| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit());
    let route_colors: BTreeMap<String, [String; 2]> = records
        .routes
        .iter()
        .filter_map(|r| {
            let bg = r.route_color.as_deref().map(str::trim).filter(|v| is_hex6(v))?;
            let fg = r
                .route_text_color
                .as_deref()
                .map(str::trim)
                .filter(|v| is_hex6(v))
                .unwrap_or("");
            Some((r.route_id.clone(), [bg.to_string(), fg.to_string()]))
        })
        .collect();

    // service_id → [day mask, start, end, exception count]; for a service defined only in
    // calendar_dates, the mask is empty and the range is the first/last added date.
    let ymd = |d: (u32, u32, u32)| format!("{:04}{:02}{:02}", d.0, d.1, d.2);
    let cd = &records.calendar_dates;
    let exceptions = |sid: &str| cd.exception_count.get(sid).copied().unwrap_or(0).to_string();
    let mut service_days: BTreeMap<String, [String; 4]> = records
        .calendars
        .iter()
        .map(|c| {
            let mask: String = c.days.iter().map(|d| if *d == Some(1) { '1' } else { '0' }).collect();
            let start = c.start_date.map(ymd).unwrap_or_default();
            let end = c.end_date.map(ymd).unwrap_or_default();
            (c.service_id.clone(), [mask, start, end, exceptions(c.service_id.as_str())])
        })
        .collect();
    for (sid, dates) in &cd.added {
        if service_days.contains_key(sid.as_str()) || dates.is_empty() {
            continue;
        }
        let (first, last) = (dates[0], dates[dates.len() - 1]);
        service_days.insert(
            sid.to_string(),
            [String::new(), first.to_string(), last.to_string(), exceptions(sid.as_str())],
        );
    }

    let route_long_names: BTreeMap<String, String> = records
        .routes
        .iter()
        .filter_map(|r| {
            let short = r.route_short_name.as_deref().map(str::trim).filter(|v| !v.is_empty())?;
            let long = r.route_long_name.as_deref().map(str::trim).filter(|v| !v.is_empty() && *v != short)?;
            Some((r.route_id.clone(), long.to_string()))
        })
        .collect();
    let stop_codes: BTreeMap<String, String> = records
        .stops
        .iter()
        .filter_map(|r| {
            let code = r.stop_code.as_deref().map(str::trim).filter(|v| !v.is_empty())?;
            Some((r.stop_id.clone(), code.to_string()))
        })
        .collect();

    gtfs_core::NameIndex {
        stops,
        routes,
        trips,
        trip_routes,
        trip_directions,
        stop_coords,
        trip_first_dep,
        shape_routes,
        shape_coords,
        trip_shapes,
        trip_stops,
        trip_stop_sequences,
        shape_trips,
        route_shapes,
        route_colors,
        service_days,
        route_long_names,
        stop_codes,
        map_data_deferred: skip_shape_coords,
    }
}

pub fn collect_file_stats(files: &RawFiles) -> Vec<FileInfo> {
    let mut stats: Vec<FileInfo> = files
        .values()
        .map(|f| FileInfo {
            name: f.name.clone(),
            rows: f.rows.len() as u32,
            bytes: f.bytes,
        })
        .collect();
    stats.sort_by(|a, b| a.name.cmp(&b.name));
    stats
}

#[cfg(test)]
mod name_index_tests {
    use super::*;
    use crate::k2::shapes::ShapeInternTable;
    use crate::k2::stop_times::{StopTimeRecord, StopTimesIndex};
    use crate::k2::trips::TripInternTable;

    /// Two trips (T1/T2) + two shapes (SH1/SH2); only T1 has a notice.
    fn records() -> EntityRecords {
        let mut recs = EntityRecords::default();
        let mut ti = TripInternTable::new();
        for (tid, sid) in [("T1", "SH1"), ("T2", "SH2")] {
            let ri = ti.route_ids.len() as u32;
            ti.route_ids.push("R1".into());
            let si = ti.service_ids.len() as u32;
            ti.service_ids.push("SVC".into());
            let sh = ti.shape_ids.len() as u32;
            ti.shape_ids.push(sid.into());
            recs.trips.push(crate::k2::trips::TripRecord {
                trip_id: tid.into(),
                route_idx: ri,
                service_idx: si,
                shape_idx: sh,
                headsign_idx: 0,
                short_name_idx: 0,
                block_idx: 0,
                jp_office_idx: 0,
                jp_pattern_idx: 0,
                direction_id: None,
                wheelchair_accessible: None,
                bikes_allowed: None,
                cars_allowed: None,
                safe_duration_factor: None,
                safe_duration_offset: None,
                line: 2,
            });
        }
        recs.trip_interns = ti;
        recs.stop_times_index = StopTimesIndex::from_records(&[
            StopTimeRecord {
                trip_id: "T1".into(),
                stop_id: "S1".into(),
                stop_sequence: Some(1),
                line: 2,
                ..Default::default()
            },
            StopTimeRecord {
                trip_id: "T1".into(),
                stop_id: "S2".into(),
                stop_sequence: Some(2),
                line: 3,
                ..Default::default()
            },
            StopTimeRecord {
                trip_id: "T2".into(),
                stop_id: "S3".into(),
                stop_sequence: Some(1),
                line: 4,
                ..Default::default()
            },
        ]);
        recs
    }

    fn notice_for(entity: &str) -> gtfs_core::Notice {
        gtfs_core::Notice {
            id: "n1".into(),
            rule_id: "STM_017".into(),
            severity: gtfs_core::Severity::Bilgi,
            rule_class: gtfs_core::RuleClass::Quality,
            entity_type: gtfs_core::EntityType::Trip,
            entity_id: Some(entity.to_string()),
            scope_key: None,
            file: None,
            line: None,
            field: None,
            observed_value: None,
            expected_value: None,
            details: None,
            whitespace_derived: false,
            whitespace_candidate: false,
            title: String::new().into(),
            message: String::new(),
            remediation: String::new().into(),
            blocks: vec![],
            base_effort: 1,
            service_id: None,
            agency_distribution: None,
        }
    }

    #[test]
    fn shape_direction_uses_the_same_values_as_trip_directions() {
        let mut recs = records();
        recs.trips[0].direction_id = Some(0);
        recs.trips[1].direction_id = Some(1);
        let idx = build_name_index_impl(&recs, &[], false);
        assert_eq!(idx.shape_routes.get("SH1"), Some(&vec![["R1".to_string(), "0".to_string()]]));
        assert_eq!(idx.shape_routes.get("SH2"), Some(&vec![["R1".to_string(), "1".to_string()]]));
        // The map matches these against trip_directions: the values must be comparable.
        assert_eq!(idx.trip_directions.get("T1").map(String::as_str), Some("0"));
        assert_eq!(idx.trip_directions.get("T2").map(String::as_str), Some("1"));
    }

    /// A long list is annotated on several cores: every finding must get exactly what it gets when
    /// it is the only one, and the order must stay.
    #[test]
    fn a_long_list_of_calendar_findings_is_annotated_like_single_ones() {
        let recs = records();
        let finding = |i: usize| {
            let mut n = notice_for(if i.is_multiple_of(3) { "NO_TRIPS" } else { "SVC" });
            n.id = i.to_string();
            n.rule_id = if i.is_multiple_of(5) { "STM_017" } else { "CAL_010" }.into();
            n.entity_type = gtfs_core::EntityType::Service;
            n
        };
        let mut long: Vec<_> = (0..10_000).map(finding).collect();
        annotate_calendar_usage(&mut long, &recs);
        for (i, n) in long.iter().enumerate() {
            let mut alone = [finding(i)];
            annotate_calendar_usage(&mut alone, &recs);
            assert_eq!((&n.id, &n.details), (&alone[0].id, &alone[0].details));
        }
        let trips = |i: usize| long[i].details.as_ref().and_then(|d| d.get("trip_count")).map(String::as_str);
        assert_eq!((trips(1), trips(3), trips(5)), (Some("2"), Some("0"), None));
    }

    #[test]
    fn small_feed_keeps_every_map_entry() {
        let recs = records();
        let idx = build_name_index_impl(&recs, &[], false);
        assert!(
            idx.trip_stops.contains_key("T1") && idx.trip_stops.contains_key("T2"),
            "small feed must not be filtered"
        );
        assert!(!idx.map_data_deferred);
    }

    #[test]
    fn large_feed_keeps_only_entities_referenced_by_notices() {
        // OLD BEHAVIOR: these maps were completely EMPTY → the map icon never appeared.
        let recs = records();
        let idx = build_name_index_impl(&recs, &[notice_for("T1")], true);
        assert!(
            idx.trip_stops.contains_key("T1"),
            "trip with a notice must be drawable on the map"
        );
        assert_eq!(idx.trip_stops.get("T1").map(|v| v.len()), Some(2));
        assert_eq!(idx.trip_stop_sequences.get("T1").map(|v| v.as_slice()), Some([1, 2].as_slice()));
        assert!(
            !idx.trip_stops.contains_key("T2"),
            "trip without a notice must be excluded to save memory"
        );
        assert_eq!(idx.trip_shapes.get("T1").map(String::as_str), Some("SH1"));
        assert!(!idx.trip_shapes.contains_key("T2"));
    }

    #[test]
    fn large_feed_resolves_shape_entity_to_its_trip_stops() {
        // Shape-entity rule (SHP_012/GEO_006): stops are drawn through shape_trips → trip_stops;
        // the shape's representative trip must also be retained.
        let recs = records();
        let mut n = notice_for("SH2");
        n.rule_id = "SHP_012".into();
        let idx = build_name_index_impl(&recs, &[n], true);
        assert_eq!(
            idx.shape_trips.get("SH2").map(String::as_str),
            Some("T2"),
            "the shape must have a representative trip"
        );
        assert!(
            idx.trip_stops.contains_key("T2"),
            "that trip must have stops (otherwise 'shape exists, no stops')"
        );
        assert!(!idx.trip_stops.contains_key("T1"), "unrelated trip is excluded");
    }

    #[test]
    fn large_feed_never_serializes_shape_geometry() {
        let mut shape_ti = ShapeInternTable::new();
        // MEMORY PROTECTION: geometry does not enter JSON for large feeds (+512 MB measured on VBB).
        // The UI fetches missing geometry on demand; map_data_deferred is its flag.
        let mut recs = records();
        recs.shapes = vec![crate::k2::shapes::ShapePointRecord::new(
            shape_ti.intern("SH1"),
            Some(41.0),
            Some(29.0),
            Some(1),
            None,
            2,
        )].into();
        recs.shape_interns = shape_ti.clone();
        let idx = build_name_index_impl(&recs, &[notice_for("T1")], true);
        assert!(
            idx.shape_coords.is_empty(),
            "geometry must not be serialized for a large feed"
        );
        assert!(
            idx.map_data_deferred,
            "the UI must see the flag to fetch on demand"
        );
        // Geometry remains available for a small feed:
        let small = build_name_index_impl(&recs, &[], false);
        assert!(small.shape_coords.contains_key("SH1"));
    }

    #[test]
    fn large_feed_route_notice_does_not_drag_in_trips() {
        // If a route notice pulls in HUNDREDS of trips, the filter loses its meaning (on VBB,
        // route notice OPR_001=3004 pulled in the entire feed).
        let recs = records();
        let mut n = notice_for("R1");
        n.rule_id = "RTS_012".into();
        let idx = build_name_index_impl(&recs, &[n], true);
        assert!(
            idx.trip_stops.is_empty(),
            "route notice must not pull trip stops: {:?}",
            idx.trip_stops.keys().collect::<Vec<_>>()
        );
        assert!(
            !idx.route_shapes.is_empty(),
            "but the route's shape IDs must remain (map icon)"
        );
    }

    #[test]
    fn large_feed_resolves_route_entity_to_its_shapes() {
        // Route-entity rule (OPR_001/RTS_*): the icon never appears if route_shapes is empty.
        let recs = records();
        let mut n = notice_for("R1");
        n.rule_id = "RTS_012".into();
        let idx = build_name_index_impl(&recs, &[n], true);
        let shapes = idx.route_shapes.get("R1").cloned().unwrap_or_default();
        assert!(
            shapes.contains(&"SH1".to_string()) && shapes.contains(&"SH2".to_string()),
            "the route's shapes must be resolved: {shapes:?}"
        );
    }

    #[test]
    fn route_colors_keep_only_valid_hex_values() {
        let route = |id: &str, color: Option<&str>, text: Option<&str>| crate::k2::routes::RouteRecord {
            route_id: id.into(),
            agency_id: None,
            route_short_name: None,
            route_long_name: None,
            route_desc: None,
            route_type: Some(3),
            route_url: None,
            route_color: color.map(Into::into),
            route_text_color: text.map(Into::into),
            route_sort_order: None,
            continuous_pickup: None,
            continuous_drop_off: None,
            network_id: None,
            route_cemv_support: None,
            jp_office_id: None,
            row: Default::default(),
            line: 2,
        };
        let mut recs = records();
        recs.routes = vec![
            route("A", Some("B5121B"), Some("FFFFFF")),
            route("B", Some("0067a5"), Some("bad")),
            route("C", Some("#B5121B"), None),
            route("D", None, Some("000000")),
        ];
        let idx = build_name_index_impl(&recs, &[], false);
        assert_eq!(idx.route_colors.get("A"), Some(&["B5121B".to_string(), "FFFFFF".to_string()]));
        assert_eq!(idx.route_colors.get("B"), Some(&["0067a5".to_string(), String::new()]));
        assert!(!idx.route_colors.contains_key("C"), "# önekli değer GTFS hex biçimi değil");
        assert!(!idx.route_colors.contains_key("D"));
    }

    #[test]
    fn route_long_names_and_stop_codes_keep_only_useful_values() {
        let route = |id: &str, short: Option<&str>, long: Option<&str>| crate::k2::routes::RouteRecord {
            route_id: id.into(),
            agency_id: None,
            route_short_name: short.map(Into::into),
            route_long_name: long.map(Into::into),
            route_desc: None,
            route_type: Some(3),
            route_url: None,
            route_color: None,
            route_text_color: None,
            route_sort_order: None,
            continuous_pickup: None,
            continuous_drop_off: None,
            network_id: None,
            route_cemv_support: None,
            jp_office_id: None,
            row: Default::default(),
            line: 2,
        };
        let mut recs = records();
        recs.routes = vec![
            route("A", Some("K701"), Some("İstasyon - Hisar Köy")),
            route("B", None, Some("Yalnız uzun ad")),
            route("C", Some("12"), Some("12")),
        ];
        recs.stops = vec![
            crate::k2::stops::StopRecord { stop_id: "S1".into(), stop_code: Some(" 1204 ".into()), ..Default::default() },
            crate::k2::stops::StopRecord { stop_id: "S2".into(), stop_code: Some("  ".into()), ..Default::default() },
        ];
        let idx = build_name_index_impl(&recs, &[], false);
        assert_eq!(idx.route_long_names.get("A").map(String::as_str), Some("İstasyon - Hisar Köy"));
        assert!(!idx.route_long_names.contains_key("B"), "kısa ad yoksa uzun ad zaten routes'ta");
        assert!(!idx.route_long_names.contains_key("C"), "aynı ad tekrar yazılmaz");
        assert_eq!(idx.stop_codes.get("S1").map(String::as_str), Some("1204"));
        assert!(!idx.stop_codes.contains_key("S2"));
    }

    #[test]
    fn service_days_summarise_weekdays_and_date_only_services() {
        let mut recs = records();
        recs.calendars = vec![crate::k2::calendar::CalendarRecord {
            service_id: "HI".into(),
            days: [Some(1), Some(1), Some(1), Some(1), Some(1), Some(0), Some(0)],
            start_date: Some((2026, 1, 1)),
            end_date: Some((2026, 12, 31)),
            row: Default::default(),
            line: 2,
        }];
        recs.calendar_dates.added.insert("BAYRAM".into(), vec![20260520, 20260521]);
        recs.calendar_dates.exception_count.insert("BAYRAM".into(), 2);
        let idx = build_name_index_impl(&recs, &[], false);
        assert_eq!(
            idx.service_days.get("HI"),
            Some(&["1111100".to_string(), "20260101".into(), "20261231".into(), "0".into()])
        );
        assert_eq!(
            idx.service_days.get("BAYRAM"),
            Some(&[String::new(), "20260520".into(), "20260521".into(), "2".into()])
        );
    }
}

#[cfg(test)]
mod aggregation_tests {
    use super::*;

    fn pth007(pathway_id: &str, id: &str) -> gtfs_core::Notice {
        gtfs_core::Notice {
            id: id.into(),
            rule_id: "PTH_007".into(),
            severity: gtfs_core::Severity::Bilgi,
            rule_class: gtfs_core::RuleClass::Quality,
            entity_type: gtfs_core::EntityType::Pathway,
            entity_id: Some(pathway_id.into()),
            scope_key: Some(pathway_id.into()),
            file: Some("pathways.txt".into()),
            line: Some(1),
            field: Some("traversal_time".into()),
            observed_value: Some("0".into()),
            expected_value: Some("> 0".into()),
            details: None,
            whitespace_derived: false,
            whitespace_candidate: false,
            title: String::new().into(),
            message: String::new(),
            remediation: String::new().into(),
            blocks: vec![],
            base_effort: 1,
            service_id: None,
            agency_distribution: None,
        }
    }

    fn other(id: &str) -> gtfs_core::Notice {
        let mut notice = pth007("other", id);
        notice.rule_id = "PTH_006".into();
        notice
    }

    #[test]
    fn stop_context_counts_a_trip_once_however_often_it_calls() {
        use crate::k2::stop_times::{StopTimeRecord, StopTimesIndex};
        let row = |trip: &str, stop: &str, seq: u32| StopTimeRecord {
            trip_id: trip.into(),
            stop_id: stop.into(),
            stop_sequence: Some(seq),
            ..Default::default()
        };
        let rows =
            [row("T1", "A", 1), row("T1", "B", 2), row("T1", "A", 3), row("T2", "B", 1), row("T2", "A", 2)];
        let records = EntityRecords {
            stop_times_index: StopTimesIndex::from_records(&rows),
            ..Default::default()
        };
        let mut notice = pth007("A", "n1");
        notice.rule_id = "STP_007".into();
        let mut all = vec![notice];
        annotate_stop_context(&mut all, &records);
        let d = all[0].details.as_ref().unwrap();
        let get = |key: &str| d.get(key).map(|v| v.to_string());
        assert_eq!(get("trip_count").as_deref(), Some("2"));
        assert_eq!(get("example_trip_id").as_deref(), Some("T1"));
        assert_eq!((get("prev_stop_id"), get("next_stop_id").as_deref()), (None, Some("B")));
    }

    #[test]
    fn pth007_aggregates_at_first_occurrence_without_quadratic_inserts() {
        let mut notices = vec![
            pth007("B", "b1"),
            pth007("A", "a1"),
            other("x"),
            pth007("B", "b2"),
        ];

        let records = EntityRecords::default();
        aggregate_pth007(&mut notices, &AgencyResolver::new(&records));

        assert_eq!(
            notices
                .iter()
                .map(|notice| notice.entity_id.as_deref())
                .collect::<Vec<_>>(),
            vec![Some("B"), Some("A"), Some("other")]
        );
        assert_eq!(notices[0].observed_value.as_deref(), Some("2"));
        assert_eq!(notices[1].observed_value.as_deref(), Some("1"));
    }
}
