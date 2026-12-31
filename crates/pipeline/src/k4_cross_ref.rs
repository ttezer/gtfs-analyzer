use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use gtfs_config::GtfsJpProfile;
use gtfs_core::{EntityType, Notice};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::k2::common::RowMap;
use crate::k2::{detect_gtfs_jp, EntityRecords, StopTimesIndex, GTFS_JP_FILES};
use crate::k3_entity_graph::EntityMap;
use crate::recovery::FileAvailability;
use crate::timing::Timer;
use crate::WhitespaceSuppressions;

// ── K4 output ─────────────────────────────────────────────────────────────────

#[derive(Debug, Default)]
pub struct K4Result {
    pub notices: Vec<Notice>,
    pub skipped_checks: Vec<String>,
    pub whitespace_suppressions: WhitespaceSuppressions,
}

// ── Main function ─────────────────────────────────────────────────────────────

pub fn check(records: &EntityRecords, entity_map: &EntityMap, today: u32) -> K4Result {
    check_with_files(records, entity_map, today, &FileAvailability::complete())
}

pub fn check_with_files(
    records: &EntityRecords,
    entity_map: &EntityMap,
    today: u32,
    availability: &FileAvailability<'_>,
) -> K4Result {
    check_with_files_and_whitespace_roots(records, entity_map, today, availability, None)
}

/// The pipeline enables early suppression only for files whose DQ_016 root K1 has proven.
/// Direct K4 calls preserve the legacy notice flow through the API above.
pub fn check_with_files_and_whitespace_roots(
    records: &EntityRecords,
    entity_map: &EntityMap,
    today: u32,
    availability: &FileAvailability<'_>,
    whitespace_root_files: Option<&HashSet<String>>,
) -> K4Result {
    let mut notices = Vec::new();
    let mut skipped_checks = Vec::new();
    let mut whitespace_suppressions = WhitespaceSuppressions::default();
    let mut ctr = 0u32;
    let map = entity_map;

    macro_rules! gate {
        ($name:literal, $condition:expr, $body:block) => {
            if $condition {
                $body
            } else {
                skipped_checks.push($name.to_string());
            }
        };
    }

    // stop_times pass → through StopTimesIndex (Vec<StopTimeRecord> is not scanned)
    let (
        stm_used_stop_ids,
        stm_trip_continuous,
        stm_trips_in_stm,
        stm_trip_stm_count,
        stm_flex_window_trips,
    ) = if availability.available("stop_times.txt") {
        let _t = Timer::start("K4::stop_times");
        let idx = &records.stop_times_index;

        // STM_001: trip_id exists in stop_times but not in trips.txt.
        if availability.available("trips.txt") {
            for trip_id in &idx.trip_id_set {
                if !map.trips.contains_key(trip_id.as_str()) {
                    let line = idx.trip_first_line.get(trip_id).copied();
                    let mut finding = notice(
                        &mut ctr,
                        "STM_001",
                        EntityType::Trip,
                        Some(trip_id.to_string()),
                        Some(trip_id.to_string()),
                        "stop_times.txt",
                        line,
                        Some("trip_id"),
                        Some(trip_id.to_string()),
                        None,
                        format!("Trip code '{}' is not defined in trips.txt.", trip_id),
                        "Use a valid trip_id.",
                    );
                    finding.details = Some(stm001_details(idx, trip_id).into());
                    notices.push(finding);
                }
            }
        } else {
            skipped_checks.push("K4::stop_times::trip_cross_reference".to_string());
        }

        // STM_002: stop_id exists in stop_times but not in stops.txt.
        // One notice per distinct stop_id — even if the same missing stop appears in thousands
        // of rows, emit one record (see the same pattern in FRL_001).
        if availability.available("stops.txt") {
            let missing_stops: HashSet<&str> = idx
                .stop_id_set
                .iter()
                .filter(|stop_id| !map.stops.contains_key(stop_id.as_str()))
                .map(|stop_id| stop_id.as_str())
                .collect();
            let trip_contexts = stm002_trip_contexts(records, &missing_stops);
            for stop_id in &idx.stop_id_set {
                if !map.stops.contains_key(stop_id.as_str()) {
                    let line = idx.stop_first_line.get(stop_id).copied();
                    let mut finding = notice(
                        &mut ctr,
                        "STM_002",
                        EntityType::Stop,
                        Some(stop_id.to_string()),
                        Some(stop_id.to_string()),
                        "stop_times.txt",
                        line,
                        Some("stop_id"),
                        Some(stop_id.to_string()),
                        None,
                        format!("Stop '{}' is not defined in stops.txt.", stop_id),
                        "Use a valid stop_id.",
                    );
                    finding.details = trip_contexts
                        .get(stop_id.as_str())
                        .cloned()
                        .map(Into::into);
                    if map.geojson_location_ids.contains(stop_id.as_str()) {
                        finding
                            .details
                            .get_or_insert_with(gtfs_core::NoticeDetails::new)
                            .insert("geojson_location".to_string(), "true".to_string());
                    }
                    notices.push(finding);
                }
            }
        } else {
            skipped_checks.push("K4::stop_times::stop_cross_reference".to_string());
        }

        // XFL_024: stop_times.location_group_id → location_groups (GTFS-Flex)
        // idx.rows is populated in both tests and production; rows without flex are cheap to skip.
        let mut xfl024_seen: HashSet<&str> = HashSet::new();
        let mut xfl025_seen: HashSet<&str> = HashSet::new();
        // Feature IDs written with whitespace around them, without it.
        let padded_locations: HashSet<&str> = map
            .geojson_location_ids
            .iter()
            .map(|id| (id, crate::whitespace_fk::bare(id)))
            .filter(|(id, bare)| id.as_str() != *bare)
            .map(|(_, bare)| bare)
            .collect();
        // Planner context: (row index, notice index) of each XFL_024/025 finding, resolved to its trip
        // after the loop in one pass over the trip ranges.
        let mut xfl_rows: Vec<(u32, usize)> = Vec::new();
        for (row_i, st) in idx.rows.iter().enumerate() {
            let Some(flex) = idx.flex_of(st) else {
                continue;
            };
            if availability.available("location_groups.txt") {
                if let Some(lg) = &flex.location_group_id {
                    if !lg.is_empty()
                        && !map.location_group_ids.contains(lg.as_str())
                        && xfl024_seen.insert(lg.as_str())
                    {
                        notices.push(notice(
                            &mut ctr, "XFL_024", EntityType::Row,
                            Some(lg.to_string()), Some(lg.to_string()),
                            "stop_times.txt", Some(st.line as u64), Some("location_group_id"),
                            Some(lg.to_string()), None,
                            format!("Location group '{}' is not defined in location_groups.txt.", lg),
                            "Use a valid location_group_id or define the group in location_groups.txt.",
                        ));
                        xfl_rows.push((row_i as u32, notices.len() - 1));
                    }
                }
            } else {
                skipped_checks.push("K4::stop_times::location_group_cross_reference".to_string());
            }
            // XFL_025: stop_times.location_id → locations.geojson feature id
            if availability.available("locations.geojson") {
                if let Some(loc) = &flex.location_id {
                    if !loc.is_empty()
                        && !map.geojson_location_ids.contains(loc.as_str())
                        && xfl025_seen.insert(loc.as_str())
                    {
                        notices.push(notice(
                            &mut ctr, "XFL_025", EntityType::Row,
                            Some(loc.to_string()), Some(loc.to_string()),
                            "stop_times.txt", Some(st.line as u64), Some("location_id"),
                            Some(loc.to_string()), None,
                            format!("Location '{}' is not defined in locations.geojson.", loc),
                            "Use a valid location_id or add the location to locations.geojson.",
                        ));
                        // Only whitespace keeps the ID from matching: K7 declares the finding
                        // under the DQ_016 of the file that carries it.
                        let bare = crate::whitespace_fk::bare(loc);
                        if map.geojson_location_ids.contains(bare)
                            || padded_locations.contains(bare)
                        {
                            let file = if bare == loc.as_str() {
                                "locations.geojson"
                            } else {
                                "stop_times.txt"
                            };
                            if let Some(n) = notices.last_mut() {
                                n.details
                                    .get_or_insert_with(Default::default)
                                    .insert("whitespace_join_file".to_string(), file.to_string());
                            }
                        }
                        xfl_rows.push((row_i as u32, notices.len() - 1));
                    }
                }
            } else {
                skipped_checks.push("K4::stop_times::geojson_location_cross_reference".to_string());
            }
        }
        attach_trip_context(idx, xfl_rows, &mut notices);

        // Temporary &str-view collections from the index (without changing function signatures).
        let used_stop_ids: HashSet<&str> = idx.stop_id_set.iter().map(|s| s.as_str()).collect();
        let trip_continuous: HashSet<&str> =
            idx.continuous_trips.iter().map(|s| s.as_str()).collect();
        let trips_in_stm: HashSet<&str> = idx.trip_id_set.iter().map(|s| s.as_str()).collect();
        let trip_stm_count: HashMap<&str, u32> = idx
            .iter_trips()
            .map(|(k, v)| (k.as_str(), v.len() as u32))
            .collect();

        // RTS_028: trips with a Flex window (start/end_pickup_drop_off_window populated).
        // flex_map is empty in ~99% of feeds → the gate skips scanning millions of rows
        // entirely (zero cost on VBB's 6.1M stop_times).
        let flex_window_trips: HashSet<&str> = if idx.flex_map.is_empty() {
            HashSet::new()
        } else {
            idx.iter_trips()
                .filter(|(_, stops)| {
                    stops.iter().any(|st| {
                        idx.flex_of(st).is_some_and(|f| {
                            f.start_pickup_drop_off_window.is_some()
                                || f.end_pickup_drop_off_window.is_some()
                        })
                    })
                })
                .map(|(tid, _)| tid.as_str())
                .collect()
        };

        (
            used_stop_ids,
            trip_continuous,
            trips_in_stm,
            trip_stm_count,
            flex_window_trips,
        )
    } else {
        skipped_checks.push("K4::stop_times".to_string());
        (
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
            HashMap::new(),
            HashSet::new(),
        )
    };

    gate!("K4::agency", availability.available("agency.txt"), {
        check_agencies(records, map, &mut notices, &mut ctr);
    });
    gate!(
        "K4::stops",
        availability.all(&["stops.txt", "stop_times.txt"]),
        {
            check_stops(records, map, &mut notices, &mut ctr, &stm_used_stop_ids);
        }
    );
    gate!(
        "K4::routes",
        availability.all(&["routes.txt", "trips.txt", "stop_times.txt"]),
        {
            check_routes(records, map, &mut notices, &mut ctr, &stm_flex_window_trips);
        }
    );
    gate!(
        "K4::trips",
        availability.all(&["trips.txt", "routes.txt"]),
        {
            check_trips(
                records,
                map,
                &mut notices,
                &mut ctr,
                &stm_trip_continuous,
                availability.available("shapes.txt"),
            );
        }
    );
    gate!(
        "K4::pathways",
        availability.all(&["pathways.txt", "stops.txt"]),
        {
            check_pathways(records, map, &mut notices, &mut ctr);
        }
    );
    gate!(
        "K4::booking_rules",
        availability.available("booking_rules.txt"),
        {
            check_booking_rules(records, map, &mut notices, &mut ctr);
        }
    );
    gate!("K4::calendar", availability.available("calendar.txt"), {
        check_calendar(records, map, &mut notices, &mut ctr, today);
    });
    gate!(
        "K4::calendar_dates",
        availability.available("calendar_dates.txt"),
        {
            check_calendar_dates(records, map, &mut notices, &mut ctr);
        }
    );
    gate!(
        "K4::frequencies",
        availability.all(&["frequencies.txt", "trips.txt"]),
        {
            check_frequencies(records, map, &mut notices, &mut ctr, &stm_trips_in_stm);
        }
    );
    gate!(
        "K4::transfers",
        availability.all(&["transfers.txt", "stops.txt", "trips.txt", "stop_times.txt"]),
        {
            check_transfers(
                records,
                map,
                &mut notices,
                &mut ctr,
                &stm_trips_in_stm,
                &records.stop_times_index.trip_stop_set,
                &records.stop_times_index.stop_id_to_idx,
            );
        }
    );
    gate!(
        "K4::fare_attributes",
        availability.available("fare_attributes.txt"),
        {
            check_fare_attributes(
                records,
                map,
                &mut notices,
                &mut ctr,
                whitespace_root_files.is_some_and(|files| files.contains("fare_attributes.txt")),
                &mut whitespace_suppressions,
            );
        }
    );
    gate!(
        "K4::fare_rules",
        availability.all(&["fare_rules.txt", "stops.txt"]),
        {
            check_fare_rules(
                records,
                map,
                &mut notices,
                &mut ctr,
                whitespace_root_files.is_some_and(|files| files.contains("fare_rules.txt")),
                &mut whitespace_suppressions,
            );
        }
    );
    gate!(
        "K4::fares_v2",
        availability.any(&["fare_products.txt", "fare_media.txt", "fare_leg_rules.txt"]),
        {
            check_fares_v2(records, map, &mut notices, &mut ctr);
        }
    );
    gate!(
        "K4::levels",
        availability.all(&["levels.txt", "stops.txt", "pathways.txt"]),
        {
            check_levels(records, map, &mut notices, &mut ctr);
        }
    );
    gate!(
        "K4::translations",
        availability.all(&["translations.txt", "feed_info.txt"]),
        {
            check_translations(records, map, &mut notices, &mut ctr, availability);
        }
    );
    gate!(
        "K4::rider_notices",
        availability.any(&["notices.txt", "notice_assignments.txt", "trip_segments.txt"]),
        {
            check_rider_notices(records, map, &mut notices, &mut ctr, availability);
        }
    );
    {
        let _t = Timer::start("K4::gtfs_jp");
        check_gtfs_jp(records, map, &mut notices, &mut ctr, availability);
    }
    gate!(
        "K4::attributions",
        availability.available("attributions.txt"),
        {
            check_attributions(records, map, &mut notices, &mut ctr);
        }
    );
    gate!(
        "K4::route_networks",
        availability.all(&["routes.txt", "networks.txt", "route_networks.txt"]),
        {
            check_route_networks(records, map, &mut notices, &mut ctr);
        }
    );
    gate!(
        "K4::flex_zone_overlap",
        availability.all(&["stop_times.txt", "locations.geojson"]),
        {
            check_flex_zone_overlap(records, map, &mut notices, &mut ctr);
        }
    );
    gate!(
        "K4::fare_leg_join_rules",
        availability.any(&["fare_leg_join_rules.txt", "fare_leg_rules.txt"]),
        {
            check_fare_leg_join_rules(records, map, &mut notices, &mut ctr);
        }
    );
    gate!(
        "K4::xfl",
        availability.all(&["routes.txt", "trips.txt", "stop_times.txt"]),
        {
            check_xfl(
                records,
                map,
                &mut notices,
                &mut ctr,
                &stm_trips_in_stm,
                &stm_trip_stm_count,
                availability,
            );
        }
    );
    // XFL_027-030: cemv_support ↔ Fares v2 contactless media consistency (feed-level).
    {
        let _t = Timer::start("K4::cemv_fares");
        let has_agency_cemv1 = records
            .agencies
            .iter()
            .any(|a| a.agency_cemv_support == Some(1));
        let has_route_cemv1 = records
            .routes
            .iter()
            .any(|r| r.route_cemv_support == Some(1));
        let has_route_cemv2 = records
            .routes
            .iter()
            .any(|r| r.route_cemv_support == Some(2));
        let has_any_cemv1 = has_agency_cemv1 || has_route_cemv1;
        let has_fares_v2 = !records.fare_products.is_empty();
        let type3_media: HashSet<&str> = records
            .fare_media
            .iter()
            .filter(|m| m.fare_media_type == Some(3))
            .map(|m| m.fare_media_id.as_str())
            .collect();
        let has_type3 = !type3_media.is_empty();

        // Feed-level (XFL_028/029/030): cemv ↔ contactless media ENTITY consistency.
        {
            let mut feed_cemv = |rule: &str, msg: String, rem: &str| {
                notices.push(notice(
                    &mut ctr,
                    rule,
                    EntityType::Feed,
                    None,
                    None,
                    "",
                    None,
                    None,
                    None,
                    None,
                    msg,
                    rem,
                ));
            };
            if has_agency_cemv1 && has_fares_v2 && !has_type3 {
                feed_cemv("XFL_028",
                    "agency cemv_support=1 but Fares v2 has no contactless fare media.".to_string(),
                    "Define a fare_media_type=3 media in fare_media.txt and link it to fare products.");
            }
            if has_route_cemv1 && has_fares_v2 && !has_type3 {
                feed_cemv("XFL_029",
                    "route cemv_support=1 but Fares v2 has no contactless fare media.".to_string(),
                    "Define a fare_media_type=3 media in fare_media.txt and link it to fare products.");
            }
            if has_type3 && !has_any_cemv1 {
                feed_cemv("XFL_030",
                    "Contactless fare media defined but no cemv_support=1 anywhere.".to_string(),
                    "Consider setting cemv_support=1 at agency or route level.");
            }
        }

        // Route-level (XFL_027): is there a contactless fare product APPLICABLE to the route?
        // Yol: fare_media(type=3) → fare_products → fare_leg_rules → (network_id | from/to_area_id | global)
        if has_type3 && has_route_cemv2 {
            let type3_products: HashSet<&str> = records
                .fare_products
                .iter()
                .filter(|p| {
                    p.fare_media_id
                        .as_deref()
                        .is_some_and(|id| type3_media.contains(id))
                })
                .map(|p| p.fare_product_id.as_str())
                .collect();
            // Scope of type3 leg rules: global / network / area.
            let mut global_type3 = false;
            let mut type3_networks: HashSet<&str> = HashSet::new();
            let mut type3_areas: HashSet<&str> = HashSet::new();
            for lr in &records.fare_leg_rules {
                if !type3_products.contains(lr.fare_product_id.as_str()) {
                    continue;
                }
                let net = lr.network_id.as_deref().filter(|s| !s.is_empty());
                let fa = lr.from_area_id.as_deref().filter(|s| !s.is_empty());
                let ta = lr.to_area_id.as_deref().filter(|s| !s.is_empty());
                if net.is_none() && fa.is_none() && ta.is_none() {
                    global_type3 = true;
                }
                if let Some(n) = net {
                    type3_networks.insert(n);
                }
                if let Some(a) = fa {
                    type3_areas.insert(a);
                }
                if let Some(a) = ta {
                    type3_areas.insert(a);
                }
            }
            // route → area set (compute only when an area-based type3 leg rule exists — cost guard).
            let route_areas: HashMap<&str, HashSet<&str>> = if !type3_areas.is_empty() {
                let mut stop_to_areas: HashMap<&str, Vec<&str>> = HashMap::new();
                for sa in &records.stop_areas {
                    if !sa.stop_id.is_empty() && !sa.area_id.is_empty() {
                        stop_to_areas
                            .entry(sa.stop_id.as_str())
                            .or_default()
                            .push(sa.area_id.as_str());
                    }
                }
                let idx = &records.stop_times_index;
                let ti_fa = &records.trip_interns;
                let mut ra: HashMap<&str, HashSet<&str>> = HashMap::new();
                for trip in &records.trips {
                    let trip_route_id = ti_fa.route_id(trip);
                    if trip_route_id.is_empty() {
                        continue;
                    }
                    if let Some(stops) = idx.trip_stop_set.get(trip.trip_id.as_str()) {
                        for &stop_idx in stops {
                            let stop_id = idx.stop_id_of_idx(stop_idx);
                            if let Some(areas) = stop_to_areas.get(stop_id) {
                                let e = ra.entry(trip_route_id).or_default();
                                for a in areas {
                                    e.insert(a);
                                }
                            }
                        }
                    }
                }
                ra
            } else {
                HashMap::new()
            };

            for r in &records.routes {
                let cemv = r.route_cemv_support;
                if cemv != Some(2) {
                    continue;
                }
                let rnet = r.network_id.as_deref().filter(|s| !s.is_empty());
                let rareas = route_areas.get(r.route_id.as_str());
                let network_match = rnet.is_some_and(|n| type3_networks.contains(n));
                let area_match =
                    rareas.is_some_and(|set| set.iter().any(|a| type3_areas.contains(a)));
                let covered = global_type3 || network_match || area_match;
                // FP guard: can the route's scope be resolved? (global / network info / area info)
                if cemv == Some(2) && covered {
                    notices.push(notice(
                        &mut ctr, "XFL_027", EntityType::Route,
                        Some(r.route_id.clone()), Some(r.route_id.clone()),
                        "routes.txt", None, Some("cemv_support"), None, None,
                        format!("On route '{}' the cEMV flag and the Fares v2 information differ; by GTFS precedence the Fares v2 information applies.", r.route_id),
                        "This is informational only: Fares v2 takes precedence over the cEMV flag.",
                    ));
                }
            }
        }
    }

    crate::recovery::drop_unprovable_findings(records, availability, "K4", &mut notices, &mut skipped_checks);
    K4Result {
        notices,
        skipped_checks,
        whitespace_suppressions,
    }
}

/// Planner context for findings anchored on a stop time row (XFL_024/025, BKR_017/018): the trip
/// and stop sequence of each `(row index, notice index)` pair, resolved in one pass over the trip
/// ranges. Only `details` keys are added.
fn attach_trip_context(idx: &StopTimesIndex, mut rows: Vec<(u32, usize)>, notices: &mut [Notice]) {
    if rows.is_empty() {
        return;
    }
    rows.sort_unstable();
    for (trip, &(start, end)) in &idx.trip_ranges {
        let from = rows.partition_point(|&(row, _)| row < start);
        for &(row, at) in rows[from..].iter().take_while(|&&(row, _)| row < end) {
            let d = notices[at].details.get_or_insert_with(Default::default);
            d.insert("trip_id".to_string(), trip.to_string());
            d.insert(
                "stop_sequence".to_string(),
                idx.rows[row as usize].sequence.to_string(),
            );
        }
    }
}

fn stm002_trip_contexts(
    records: &EntityRecords,
    missing_stops: &HashSet<&str>,
) -> BTreeMap<String, BTreeMap<String, String>> {
    const MAX_EXAMPLES: usize = 5;
    let idx = &records.stop_times_index;
    let mut contexts = BTreeMap::<String, BTreeMap<String, String>>::new();
    if missing_stops.is_empty() {
        return contexts;
    }
    let calendar_names: HashMap<&str, &str> = records
        .calendars
        .iter()
        .filter_map(|calendar| {
            let name = calendar.row.get("service_name")?.trim();
            (!name.is_empty()).then_some((calendar.service_id.as_str(), name))
        })
        .collect();
    for trip in &records.trips {
        let trip_id = trip.trip_id.as_str();
        let Some(rows) = idx.sorted_stops(trip_id) else {
            continue;
        };
        let mut seen_missing_stops = HashSet::new();
        let route_id = records.trip_interns.route_id(trip);
        let service_id = records.trip_interns.service_id(trip);
        for row in rows {
            let stop_id = idx.stop_id_of(row);
            if !missing_stops.contains(stop_id) || !seen_missing_stops.insert(stop_id) {
                continue;
            }
            let details = contexts.entry(stop_id.to_string()).or_default();
            let count = details
                .entry("trip_count".to_string())
                .or_insert_with(|| "0".to_string());
            *count = count
                .parse::<u32>()
                .unwrap_or(0)
                .saturating_add(1)
                .to_string();
            let example_index = details
                .keys()
                .filter_map(|key| {
                    key.strip_prefix("example_")?
                        .split('_')
                        .next()?
                        .parse::<u32>()
                        .ok()
                })
                .max()
                .unwrap_or(0);
            if example_index as usize >= MAX_EXAMPLES {
                continue;
            }
            let next = example_index + 1;
            let insert = |key: &str, value: &str, target: &mut BTreeMap<String, String>| {
                if !value.is_empty() {
                    target.insert(format!("example_{next}_{key}"), value.to_string());
                }
            };
            insert("trip_id", trip_id, details);
            insert("route_id", route_id, details);
            insert("service_id", service_id, details);
            if let Some(name) = calendar_names.get(service_id) {
                insert("service_name", name, details);
            }
            if let Some(direction) = trip.direction_id {
                insert("direction_id", &direction.to_string(), details);
            }
            if let Some(departure) = row.departure_time() {
                insert("departure", &format_stm002_time(departure), details);
            }
            if let Some(flex) = idx.flex_of(row) {
                if let Some(start) = flex
                    .start_pickup_drop_off_window
                    .or(flex.context_window_start)
                {
                    insert("window_start", &format_stm002_time(start), details);
                }
                if let Some(end) = flex.end_pickup_drop_off_window.or(flex.context_window_end) {
                    insert("window_end", &format_stm002_time(end), details);
                }
            }
        }
    }
    contexts
}

fn format_stm002_time((hours, minutes, seconds): (u32, u32, u32)) -> String {
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// Evidence available from the complete stop-time sequence, even when the trip
/// record itself is missing from the feed.
fn stm001_details(idx: &StopTimesIndex, trip_id: &str) -> BTreeMap<String, String> {
    let mut details = BTreeMap::new();
    let stops = idx.sorted_stops(trip_id).unwrap_or(&[]);
    let first = stops.first();
    let last = stops.last();
    details.insert(
        "first_stop_id".to_string(),
        first
            .map(|row| idx.stop_id_of(row))
            .unwrap_or_default()
            .to_string(),
    );
    details.insert(
        "last_stop_id".to_string(),
        last.map(|row| idx.stop_id_of(row))
            .unwrap_or_default()
            .to_string(),
    );
    details.insert(
        "first_departure".to_string(),
        first
            .and_then(|row| row.departure_time())
            .map(format_stm001_time)
            .unwrap_or_default(),
    );
    details.insert(
        "last_arrival".to_string(),
        last.and_then(|row| row.arrival_time())
            .map(format_stm001_time)
            .unwrap_or_default(),
    );
    details.insert("stop_count".to_string(), stops.len().to_string());
    details
}

fn format_stm001_time((hours, minutes, seconds): (u32, u32, u32)) -> String {
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

// ── Notice helper ─────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn notice(
    ctr: &mut u32,
    rule_id: &str,
    entity_type: EntityType,
    entity_id: Option<String>,
    scope_key: Option<String>,
    file: &str,
    line: Option<u64>,
    field: Option<&str>,
    observed: Option<String>,
    expected: Option<String>,
    message: String,
    remediation: &str,
) -> Notice {
    let whitespace_candidate = observed.as_deref().is_some_and(|value| {
        value
            .split('|')
            .any(|part| !part.is_empty() && part != part.trim())
    });
    let mut notice = crate::notice_factory::build(
        "K4",
        Some("k4"),
        ctr,
        rule_id,
        entity_type,
        entity_id,
        scope_key,
        Some(file.to_string()),
        line,
        field.map(str::to_string),
        observed,
        expected,
        message,
        remediation,
    );
    if whitespace_candidate {
        notice.whitespace_candidate = true;
    }
    notice
}

fn append_jpn022_missing_records(notices: &mut Vec<Notice>, pending: Vec<Notice>) {
    let mut grouped: std::collections::BTreeMap<(String, String), Vec<Notice>> =
        std::collections::BTreeMap::new();
    for finding in pending {
        let key = (
            finding.file.clone().unwrap_or_default(),
            finding.field.clone().unwrap_or_default(),
        );
        grouped.entry(key).or_default().push(finding);
    }

    for ((file, field), mut findings) in grouped {
        if findings.len() == 1 {
            let mut finding = findings.pop().expect("group contains one finding");
            finding.observed_value = Some("1".to_string());
            finding.expected_value = None;
            let details = finding.details.get_or_insert_with(Default::default);
            details.insert("affected_records".to_string(), "1".to_string());
            if let Some(entity_id) = finding.entity_id.as_deref() {
                details.insert("example_record_ids".to_string(), entity_id.to_string());
            }
            finding.message =
                format!("GTFS-JP v4: the {field} field in {file} is missing or empty on 1 record.");
            notices.push(finding);
            continue;
        }

        let affected = findings.len();
        let examples = findings
            .iter()
            .filter_map(|finding| finding.entity_id.as_deref())
            .take(5)
            .map(str::to_string)
            .collect::<Vec<_>>();
        let mut summary = findings.remove(0);
        summary.entity_type = EntityType::Feed;
        summary.entity_id = None;
        summary.scope_key = None;
        summary.line = None;
        summary.observed_value = Some(affected.to_string());
        summary.expected_value = None;
        summary.message = format!(
            "GTFS-JP v4: the {field} field in {file} is missing or empty on {affected} records."
        );
        summary.remediation =
            format!("Fill in the required field in {file} for every record.").into();
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_records".to_string(), affected.to_string());
        if !examples.is_empty() {
            details.insert("example_record_ids".to_string(), examples.join(", "));
        }
        summary.details = Some(details.into());
        notices.push(summary);
    }
}

// ── Helper: raw row field ─────────────────────────────────────────────────────

fn row_field<'a>(row: &'a RowMap, key: &str) -> &'a str {
    row.get(key).unwrap_or("").trim()
}

fn date_to_u32(t: (u32, u32, u32)) -> u32 {
    t.0 * 10000 + t.1 * 100 + t.2
}

// ── AGN_005: multiple agencies with different timezones ───────────────────────

fn check_agencies(
    records: &EntityRecords,
    _map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    // AGN_013: feed_info.feed_lang does not match agency.agency_lang
    if let Some(fi) = records.feed_info.first() {
        let feed_lang = fi.feed_lang.as_str();
        if !feed_lang.is_empty() {
            for rec in &records.agencies {
                if let Some(ref alang) = rec.agency_lang {
                    if !alang.is_empty() && alang.to_lowercase() != feed_lang.to_lowercase() {
                        notices.push(notice(
                            ctr,
                            "AGN_013",
                            EntityType::Agency,
                            rec.agency_id.clone(),
                            rec.agency_id.clone(),
                            "agency.txt",
                            None,
                            Some("agency_lang"),
                            Some(alang.clone()),
                            Some(feed_lang.to_string()),
                            format!(
                                "agency_lang '{}' does not match feed_lang '{}' in feed_info.txt.",
                                alang, feed_lang
                            ),
                            "Align the feed_lang value in feed_info.txt with the agency_lang value in agency.txt.",
                        ));
                    }
                }
            }
        }
    }

    if records.agencies.len() < 2 {
        return;
    }

    // AGN_017: inconsistency between agencies' agency_lang values (inconsistent_agency_lang).
    // At least two agencies are guaranteed (see the return above). Warn when more than one
    // case-insensitive language value exists.
    {
        let mut langs: Vec<String> = records
            .agencies
            .iter()
            .filter_map(|a| a.agency_lang.as_deref())
            .filter(|l| !l.is_empty())
            .map(|l| l.to_lowercase())
            .collect();
        langs.sort();
        langs.dedup();
        if langs.len() > 1 {
            notices.push(notice(
                ctr, "AGN_017", EntityType::Feed,
                None, None, "agency.txt", None, Some("agency_lang"),
                Some(langs.join(", ")), None,
                format!("The agencies in the feed carry different agency_lang values ({}) — inconsistent languages.", langs.join(", ")),
                "Make agency_lang consistent across agencies (or ignore for a genuinely multilingual network).",
            ));
        }
    }
    // AGN_005 must report only a REAL multi-time-zone disagreement.
    // It used to compare raw strings with `agencies[0]`; an empty or malformed value alone
    // produced an "inconsistency". All FOUR corpus feeds that triggered the rule had this
    // shape, with no real time-zone difference:
    //   · mdb-1003 / mdb-1004 — a header row is repeated in the MIDDLE of agency.txt,
    //     making a phantom agency's zone "agency_timezone" (all real agencies use Europe/Madrid).
    //     The same defect also triggers TRP_006 in mdb-1004.
    //   · mdb-2946 — 10 agencies use Europe/Kyiv; one zone is EMPTY.
    //   · mdb-2119 — one agency; unbalanced quotes in agency_name shift the columns.
    // Empty and invalid values already belong to AGN_004, which fires in all four feeds.
    // The AGN_017 (agency_lang) check immediately above has always filtered empty values.
    let mut zones: Vec<&str> = records
        .agencies
        .iter()
        .map(|r| r.agency_timezone.trim())
        .filter(|tz| !tz.is_empty() && crate::k2::common::looks_like_iana_timezone(tz))
        .collect();
    zones.sort_unstable();
    zones.dedup();
    if zones.len() > 1 {
        notices.push(notice(
            ctr,
            "AGN_005",
            EntityType::Agency,
            None,
            None,
            "agency.txt",
            None,
            Some("agency_timezone"),
            Some(zones.join(", ")),
            None,
            "Timezone inconsistency across agencies.".to_string(),
            "Use the same IANA timezone for all agencies.",
        ));
    }

    // AGN_011: when multiple agencies exist, every route in routes.txt requires agency_id.
    let routes_without_agency = records
        .routes
        .iter()
        .filter(|r| !r.route_id.is_empty() && r.agency_id.is_none())
        .count();
    if routes_without_agency > 0 {
        notices.push(notice(
            ctr,
            "AGN_011",
            EntityType::Feed,
            None,
            None,
            "routes.txt",
            None,
            Some("agency_id"),
            Some(format!("{routes_without_agency} routes")),
            Some("non-empty".to_string()),
            format!(
                "The feed has {} agencies; {routes_without_agency} routes have no agency_id — it cannot be told which agency runs them.",
                records.agencies.len()
            ),
            "When several agencies are defined, fill in agency_id on every route.",
        ));
    }

    // AGN_011 applies the same provision to fare_attributes.txt: the spec defines both fields
    // "Conditionally Required: Required if multiple agencies are defined in agency.txt" diye
    // as conditionally required. Until 2026-08-02, only routes.txt was checked; the same
    // provision on the fare side was unchecked. One rule, two files (the DQ_021 precedent).
    let fares_without_agency = records
        .fare_attributes
        .iter()
        // agency_id is conditionally required for every fare_attributes row.
        // Keep this independent from fare_id validity: FAR_012 owns the empty
        // fare_id defect, while AGN_011 must still report the missing agency
        // attribution on the same row when multiple agencies are defined.
        .filter(|f| f.agency_id.is_none())
        .count();
    if fares_without_agency > 0 {
        notices.push(notice(
            ctr,
            "AGN_011",
            EntityType::Feed,
            None,
            None,
            "fare_attributes.txt",
            None,
            Some("agency_id"),
            Some(fares_without_agency.to_string()),
            Some("non-empty".to_string()),
            format!(
                "The feed has {} agencies; {fares_without_agency} fare records have no agency_id — it cannot be told whose fare they are.",
                records.agencies.len()
            ),
            "When several agencies are defined, fill in agency_id on every fare_attributes record.",
        ));
    }
}

// ── STP_009-012, STP_026-027: stop cross-ref ──────────────────────────────────

fn check_stops(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    used_in_stm: &HashSet<&str>,
) {
    // Find pathway endpoints (for STP_032).
    let station_has_pathway: HashSet<String> = {
        let mut s = HashSet::new();
        for pw in &records.pathways {
            s.insert(pw.from_stop_id.clone());
            s.insert(pw.to_stop_id.clone());
        }
        s
    };

    for rec in &records.stops {
        if rec.stop_id.is_empty() {
            continue;
        }
        let eid = Some(rec.stop_id.clone());
        // 🔴 TWO DISTINCT QUESTIONS, TWO DISTINCT READS:
        //   • "is the field populated?" → ALWAYS `parent.trim()` (whitespace-only is EMPTY)
        //   • "which record does it reference?" → ALWAYS RAW `parent` (PK/FK values are lexical)
        // Skipping half of this distinction causes regressions: after `row_field` stopped
        // trimming, the three `is_empty()` checks below began seeing raw values and a
        // whitespace-only `parent_station` was treated as populated — STP_036 went 0 -> 14 in `tfs-535`.
        //
        // 🔴 Compare the FK using the RAW value, not `row_field`.
        // `row_field` trims; `map.stops` keys use raw `stop_id`. If the two sides are read
        // differently, an ID with trailing whitespace does not match: in mdb-2003,
        // `stop_id = "Station Charles Schaumann "` was genuinely DEFINED, but the trimmed
        // `parent_station` could not find it and fabricated a Spec·KRİTİK FK violation.
        // Decision #85: PK/FK values are raw lexical values. Keep the populated check trimmed;
        // a whitespace-only field must not count as populated.
        let parent = rec
            .row
            .get("parent_station")
            .unwrap_or("");
        let loc_type = rec.location_type;

        // STP_009: parent_station references a valid stop_id.
        if !parent.trim().is_empty() && !map.stops.contains_key(parent) {
            let mut n009 = notice(
                ctr,
                "STP_009",
                EntityType::Stop,
                eid.clone(),
                eid.clone(),
                "stops.txt",
                Some(rec.line),
                Some("parent_station"),
                Some(parent.to_string()),
                None,
                format!("parent_station '{parent}' is not defined in stops.txt."),
                "Use a valid stop_id as parent_station.",
            );
            // Planner context: the nearest station within 1 km, a likely intended parent.
            insert_nearest_station(&mut n009, nearest_station(records, rec));
            notices.push(n009);
        } else if !parent.trim().is_empty() {
            // STP_010: parent_station must have location_type = 1 (station).
            // Exception: a location_type=4 (Boarding Area) parent must be a PLATFORM
            // (location_type=0); STP_021 checks that and excludes it from STP_010.
            if let Some(&pidx) = map.stops.get(parent) {
                let ptype = records.stops[pidx].location_type;
                if ptype != Some(1) && loc_type != Some(4) {
                    let mut n010 = notice(
                        ctr,
                        "STP_010",
                        EntityType::Stop,
                        eid.clone(),
                        eid.clone(),
                        "stops.txt",
                        Some(rec.line),
                        Some("parent_station"),
                        ptype.map(|v| v.to_string()),
                        Some("1".to_string()),
                        format!("The location_type of station '{parent}' must be 1 (station)."),
                        "Only reference stops with location_type=1 as parent_station.",
                    );
                    // Planner context: the stop it is attached to (its type is the observed value).
                    n010.details
                        .get_or_insert_with(Default::default)
                        .insert("parent_station".to_string(), parent.to_string());
                    notices.push(n010);
                }
            }
        }

        // STP_011: parent_station is required for location_type 2, 3, and 4.
        if matches!(loc_type, Some(2) | Some(3) | Some(4)) && parent.trim().is_empty() {
            let mut n011 = notice(
                ctr,
                "STP_011",
                EntityType::Stop,
                eid.clone(),
                eid.clone(),
                "stops.txt",
                Some(rec.line),
                Some("parent_station"),
                None,
                Some("must be set".to_string()),
                format!(
                    "parent_station is required for a stop with location_type={}.",
                    loc_type.unwrap()
                ),
                "Assign a station (location_type=1) as parent_station for this stop type.",
            );
            // Planner context: the record's type and the nearest station within 1 km.
            n011.details.get_or_insert_with(Default::default).insert(
                "location_type".to_string(),
                loc_type.unwrap_or(0).to_string(),
            );
            insert_nearest_station(&mut n011, nearest_station(records, rec));
            notices.push(n011);
        }

        // STP_036: location_type=1 (station) must not have parent_station.
        if loc_type == Some(1) && !parent.trim().is_empty() {
            let mut n036 = notice(
                ctr,
                "STP_036",
                EntityType::Stop,
                eid.clone(),
                eid.clone(),
                "stops.txt",
                Some(rec.line),
                Some("parent_station"),
                Some(parent.to_string()),
                Some("must be empty".to_string()),
                format!("Station '{}' (location_type=1) has parent_station='{}'; stations must not have a parent_station as the parent entity.", rec.stop_id, parent),
                "Remove parent_station from the station record; only entrances, generic nodes and boarding areas may have a parent_station.",
            );
            // Planner context: the record the station is attached to.
            n036.details
                .get_or_insert_with(Default::default)
                .insert("parent_station".to_string(), parent.to_string());
            notices.push(n036);
        }

        // STP_012: stops used in stop_times must have location_type = 0 or empty.
        if used_in_stm.contains(rec.stop_id.as_str()) && !matches!(loc_type, None | Some(0)) {
            let mut n012 = notice(
                ctr,
                "STP_012",
                EntityType::Stop,
                eid.clone(),
                eid.clone(),
                "stops.txt",
                Some(rec.line),
                Some("location_type"),
                loc_type.map(|v| v.to_string()),
                Some("0 or empty".to_string()),
                format!(
                    "stop_id '{}' is used in stop_times but has location_type={} (it must be 0 or empty).",
                    rec.stop_id,
                    loc_type.unwrap_or(0)
                ),
                "Use only location_type=0 (or empty) stops in stop_times.",
            );
            // Planner context: the platforms (stops) inside this station trips could call at.
            let mut platforms: Vec<&str> = records
                .stops
                .iter()
                .filter(|s| {
                    matches!(s.location_type, None | Some(0))
                        && s.row.get("parent_station")
                            == Some(rec.stop_id.as_str())
                })
                .map(|s| s.stop_id.as_str())
                .collect();
            platforms.sort_unstable();
            let platform_count = platforms.len();
            platforms.truncate(STP_CONTEXT_LIST);
            if !platforms.is_empty() {
                let d = n012.details.get_or_insert_with(Default::default);
                d.insert("platforms".to_string(), platforms.join(","));
                d.insert("platform_count".to_string(), platform_count.to_string());
            }
            notices.push(n012);
        }

        // STP_021: a boarding area (location_type=4) must have a platform parent (location_type=0).
        // GTFS: a location_type=2 (Entrance/Exit) parent must be a STATION (location_type=1)
        // (STP_010); the platform-parent requirement applies only to location_type=4 (Boarding Area).
        if matches!(loc_type, Some(4)) && !parent.is_empty() {
            if let Some(&pidx) = map.stops.get(parent) {
                let ptype = records.stops[pidx].location_type;
                if !matches!(ptype, None | Some(0)) {
                    let mut n021 = notice(
                        ctr,
                        "STP_021",
                        EntityType::Stop,
                        eid.clone(),
                        eid.clone(),
                        "stops.txt",
                        Some(rec.line),
                        Some("parent_station"),
                        Some(format!("{parent} (location_type={:?})", ptype)),
                        Some("location_type=0".to_string()),
                        format!(
                            "For boarding area '{}', parent_station '{}' must be a platform (location_type=0).",
                            rec.stop_id, parent
                        ),
                        "Set the boarding area's parent_station to a platform with location_type=0.",
                    );
                    // Planner context: the record it is attached to and that record's type.
                    let d = n021.details.get_or_insert_with(Default::default);
                    d.insert("parent_station".to_string(), parent.to_string());
                    d.insert(
                        "parent_location_type".to_string(),
                        ptype.unwrap_or(0).to_string(),
                    );
                    notices.push(n021);
                }
            }
        }

        // STP_015: level_id not found.
        if let Some(ref lid) = rec.level_id {
            if !map.levels.contains_key(lid.as_str()) {
                let mut n015 = notice(
                    ctr,
                    "STP_015",
                    EntityType::Stop,
                    eid.clone(),
                    eid.clone(),
                    "stops.txt",
                    Some(rec.line),
                    Some("level_id"),
                    Some(lid.clone()),
                    None,
                    format!(
                        "The level_id '{lid}' of stop '{}' is not defined in levels.txt.",
                        rec.stop_id
                    ),
                    "Use a valid level_id or add the level to levels.txt.",
                );
                // Planner context: the levels the feed does define (code and name).
                let mut levels: Vec<String> = records
                    .levels
                    .iter()
                    .map(
                        |l| match l.level_name.as_deref().filter(|v| !v.trim().is_empty()) {
                            Some(name) => format!("{}={name}", l.level_id),
                            None => l.level_id.clone(),
                        },
                    )
                    .collect();
                levels.sort_unstable();
                levels.truncate(STP_CONTEXT_LIST);
                n015.details
                    .get_or_insert_with(Default::default)
                    .insert("known_levels".to_string(), levels.join("|"));
                notices.push(n015);
            }
        }

        // STP_026: stop_access must be a valid enum.
        // ⚠️ The spec defines ONLY 0 and 1; until 2026-08-03 the code also accepted `2`,
        // allowing an invalid value to pass silently (with no rationale in the code).
        let stop_access_raw = row_field(&rec.row, "stop_access");
        if !stop_access_raw.is_empty() && !matches!(stop_access_raw, "0" | "1") {
            notices.push(notice(
                ctr,
                "STP_026",
                EntityType::Stop,
                eid.clone(),
                eid.clone(),
                "stops.txt",
                Some(rec.line),
                Some("stop_access"),
                Some(stop_access_raw.to_string()),
                Some("0 or 1".to_string()),
                format!("stop_access '{stop_access_raw}' is an invalid enum value."),
                "Use 0 or 1 for stop_access.",
            ));
        }

        // STP_043: the spec's conditional-FORBIDDEN provision — "Forbidden for locations which are stations
        // (location_type=1), entrances (2), generic nodes (3) or boarding areas (4). Forbidden
        // if parent_station is empty." STP_026 measures enum VALIDITY; this measures the CONTEXT,
        // and giving both the same identity would repeat ATR_006's mislabeling.
        if !stop_access_raw.is_empty() {
            let bad_type = matches!(loc_type, Some(1) | Some(2) | Some(3) | Some(4));
            let no_parent = parent.is_empty();
            if bad_type || no_parent {
                let why = if bad_type {
                    format!("location_type={}", loc_type.unwrap_or(0))
                } else {
                    "parent_station is empty".to_string()
                };
                let mut n043 = notice(
                    ctr,
                    "STP_043",
                    EntityType::Stop,
                    eid.clone(),
                    eid.clone(),
                    "stops.txt",
                    Some(rec.line),
                    Some("stop_access"),
                    Some(stop_access_raw.to_string()),
                    Some("(empty)".to_string()),
                    format!("stop_access can only be used on platforms with a parent station ({why})."),
                    "Fill in stop_access only on platforms that have a parent_station.",
                );
                // Planner context: why the field is out of place — the record's type, its station.
                let d = n043.details.get_or_insert_with(Default::default);
                d.insert(
                    "location_type".to_string(),
                    loc_type.unwrap_or(0).to_string(),
                );
                if !no_parent {
                    d.insert("parent_station".to_string(), parent.to_string());
                }
                notices.push(n043);
            }
        }

        // STP_032: parent_station is missing for a pathway-linked platform (location_type=0).
        if station_has_pathway.contains(&rec.stop_id)
            && matches!(loc_type, None | Some(0))
            && parent.is_empty()
        {
            notices.push(notice(
                ctr,
                "STP_032",
                EntityType::Stop,
                eid.clone(),
                eid.clone(),
                "stops.txt",
                Some(rec.line),
                Some("parent_station"),
                None,
                None,
                format!(
                    "Platform '{}' is linked to the pathway network but has no parent_station.",
                    rec.stop_id
                ),
                "Assign a station (location_type=1) as parent_station for this pathway-connected platform.",
            ));
        }
    }
}

// ── RTS_002, RTS_012: route cross-ref ─────────────────────────────────────────

fn check_routes(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    flex_window_trips: &HashSet<&str>,
) {
    // RTS_002: agency_id reference.
    for rec in &records.routes {
        if rec.route_id.is_empty() {
            continue;
        }
        let eid = Some(rec.route_id.clone());
        if let Some(ref aid) = rec.agency_id {
            if !map.agencies.contains_key(aid.as_str()) {
                let mut n002 = notice(
                    ctr,
                    "RTS_002",
                    EntityType::Route,
                    eid.clone(),
                    eid.clone(),
                    "routes.txt",
                    Some(rec.line),
                    Some("agency_id"),
                    Some(aid.clone()),
                    None,
                    format!("Agency code '{}' is not defined in agency.txt.", aid),
                    "Use a valid agency_id.",
                );
                // Planner context: the agencies the feed does define (code and name).
                let mut known: Vec<String> = records
                    .agencies
                    .iter()
                    .map(|a| format!("{}={}", a.agency_id.as_deref().unwrap_or(""), a.agency_name))
                    .collect();
                known.sort_unstable();
                known.truncate(STP_CONTEXT_LIST);
                n002.details
                    .get_or_insert_with(Default::default)
                    .insert("known_agencies".to_string(), known.join("|"));
                notices.push(n002);
            }
        }
    }

    // RTS_012: route unused by any trip (orphan).
    let ti_rts012 = &records.trip_interns;
    let used_routes: HashSet<&str> = records
        .trips
        .iter()
        .map(|t| ti_rts012.route_id(t))
        .collect();
    // RTS_012 planner context: route number → routes with trips carrying it (first few, sorted).
    let mut used_by_short_name: HashMap<&str, Vec<&str>> = HashMap::new();
    for rec in &records.routes {
        if let Some(short) = rec.route_short_name.as_deref().filter(|s| !s.is_empty()) {
            if used_routes.contains(rec.route_id.as_str()) {
                used_by_short_name
                    .entry(short)
                    .or_default()
                    .push(rec.route_id.as_str());
            }
        }
    }
    for list in used_by_short_name.values_mut() {
        list.sort_unstable();
        list.truncate(STP_CONTEXT_LIST);
    }
    for rec in &records.routes {
        if rec.route_id.is_empty() {
            continue;
        }
        if !used_routes.contains(rec.route_id.as_str()) {
            let mut n012 = notice(
                ctr,
                "RTS_012",
                EntityType::Route,
                Some(rec.route_id.clone()),
                Some(rec.route_id.clone()),
                "routes.txt",
                Some(rec.line),
                Some("route_id"),
                Some(rec.route_id.clone()),
                None,
                {
                    let label = rec
                        .route_short_name
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(rec.route_id.as_str());
                    format!("Route with code '{}' has no trips.", label)
                },
                "Remove the unused route or assign it a trip.",
            );
            // Planner context: routes with the same number that do have trips — often the
            // record the trips use instead of this one.
            if let Some(same) = rec
                .route_short_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .and_then(|s| used_by_short_name.get(s))
            {
                n012.details
                    .get_or_insert_with(Default::default)
                    .insert("same_name_routes".to_string(), same.join(","));
            }
            notices.push(n012);
        }
    }

    // RTS_028: if ANY trip on the route has a Flex window, routes.continuous_pickup /
    // continuous_drop_off may be only 1 (or empty). GTFS spec [Definitive]: "Any value other than 1
    // or empty is Forbidden if stop_times.start/end_pickup_drop_off_window are defined for any
    // trip of this route." MobilityData's `forbidden_continuous_pickup_drop_off` (ERROR) parity:
    // MD handles both fields in ONE notice → do not split them into field-level rules here.
    // The condition for stop_times.continuous_* is row-scoped and belongs to STM_054/055 (K2).
    if !flex_window_trips.is_empty() {
        let ti = &records.trip_interns;
        // route_id → the first Flex-window trip on that route (shown as the message example).
        // The trips Vec order is deterministic → the output is deterministic.
        let mut flex_routes: HashMap<&str, &str> = HashMap::new();
        for t in &records.trips {
            if flex_window_trips.contains(t.trip_id.as_str()) {
                flex_routes
                    .entry(ti.route_id(t))
                    .or_insert(t.trip_id.as_str());
            }
        }
        for rec in &records.routes {
            if rec.route_id.is_empty() {
                continue;
            }
            let Some(&sample_trip) = flex_routes.get(rec.route_id.as_str()) else {
                continue;
            };
            // Values outside the enum (>3) belong to RTS_013/018; do not emit them twice here.
            let bad = if matches!(rec.continuous_pickup, Some(0) | Some(2) | Some(3)) {
                Some(("continuous_pickup", rec.continuous_pickup.unwrap()))
            } else if matches!(rec.continuous_drop_off, Some(0) | Some(2) | Some(3)) {
                Some(("continuous_drop_off", rec.continuous_drop_off.unwrap()))
            } else {
                None
            };
            if let Some((field, value)) = bad {
                let mut n028 = notice(
                    ctr,
                    "RTS_028",
                    EntityType::Route,
                    Some(rec.route_id.clone()),
                    Some(rec.route_id.clone()),
                    "routes.txt",
                    Some(rec.line),
                    Some(field),
                    Some(value.to_string()),
                    Some("1 or empty".to_string()),
                    format!(
                        "Route '{}' trip '{}' has a Flex window — {field}={value} is forbidden.",
                        rec.route_id, sample_trip
                    ),
                    "Set continuous_pickup/continuous_drop_off to 1 or leave them empty on routes whose trips use Flex windows.",
                );
                // Planner context: the on-demand trip found on the route.
                n028.details
                    .get_or_insert_with(Default::default)
                    .insert("flex_trip_id".to_string(), sample_trip.to_string());
                notices.push(n028);
            }
        }
    }
}

// ── BKR_015: booking_rules.prior_notice_service_id → calendar/calendar_dates ──

/// BKR_015: `prior_notice_service_id`, `calendar.service_id`'ye foreign key'dir
/// (spec booking_rules.txt: "Foreign ID referencing `calendar.service_id`").
/// An undefined reference leaves it unclear which service calendar applies to the notice date.
///
/// When `booking_type` is 0 or 1, the field is already FORBIDDEN and BKR_014 is emitted;
/// BKR_015 stays silent on those rows to avoid a second notice for the same field
/// (type=2 and rows with an unreadable type are checked).
fn check_booking_rules(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    // BKR_017/018: stop_times.pickup/drop_off_booking_rule_id → booking_rules.booking_rule_id.
    // Spec (stop_times.txt): both fields are "Foreign ID referencing booking_rules.booking_rule_id".
    // Same pattern as XFL_024/025: one rule per field, one notice per ID (deduplicated).
    // flex_map is empty in ~99% of feeds → the gate skips the row scan entirely.
    let idx = &records.stop_times_index;
    if !idx.flex_map.is_empty() {
        let known: HashSet<&str> = records
            .booking_rules
            .iter()
            .map(|b| b.booking_rule_id.as_str())
            .filter(|s| !s.is_empty())
            .collect();
        let mut seen_pickup: HashSet<&str> = HashSet::new();
        let mut seen_drop_off: HashSet<&str> = HashSet::new();
        let mut bkr_rows: Vec<(u32, usize)> = Vec::new();
        for (row_i, st) in idx.rows.iter().enumerate() {
            let Some(flex) = idx.flex_of(st) else {
                continue;
            };
            for (rule_id, field, value, seen) in [
                (
                    "BKR_017",
                    "pickup_booking_rule_id",
                    &flex.pickup_booking_rule_id,
                    &mut seen_pickup,
                ),
                (
                    "BKR_018",
                    "drop_off_booking_rule_id",
                    &flex.drop_off_booking_rule_id,
                    &mut seen_drop_off,
                ),
            ] {
                let Some(br) = value.as_ref().map(|s| s.as_str()).filter(|s| !s.is_empty()) else {
                    continue;
                };
                if known.contains(br) || !seen.insert(br) {
                    continue;
                }
                notices.push(notice(
                    ctr,
                    rule_id,
                    EntityType::Row,
                    Some(br.to_string()),
                    Some(br.to_string()),
                    "stop_times.txt",
                    Some(st.line as u64),
                    Some(field),
                    Some(br.to_string()),
                    None,
                    format!("Booking rule '{br}' is not defined in booking_rules.txt."),
                    "Reference an existing booking_rule_id or add the rule to booking_rules.txt.",
                ));
                bkr_rows.push((row_i as u32, notices.len() - 1));
            }
        }
        attach_trip_context(idx, bkr_rows, notices);
    }

    for rec in &records.booking_rules {
        let Some(svc) = rec
            .prior_notice_service_id
            .as_deref()
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if matches!(rec.booking_type, Some(0) | Some(1)) {
            continue; // field forbidden for these types → BKR_014
        }
        if map.services.contains(svc) {
            continue;
        }
        let eid = (!rec.booking_rule_id.is_empty()).then(|| rec.booking_rule_id.clone());
        notices.push(notice(
            ctr,
            "BKR_015",
            EntityType::Row,
            eid.clone(),
            eid,
            "booking_rules.txt",
            Some(rec.line),
            Some("prior_notice_service_id"),
            Some(svc.to_string()),
            None,
            format!("service_id '{svc}' is not defined in calendar or calendar_dates."),
            "Reference an existing service_id or leave prior_notice_service_id empty.",
        ));
        let at = notices.len() - 1;
        crate::k2::common::add_row_fields(
            &rec.row,
            crate::k2::booking_rules::BOOKING_RULE_FIELDS,
            &mut notices[at..],
        );
    }
}

// ── TRP_002-004 / TRP_019: trip cross-ref ─────────────────────────────────────

fn check_trips(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    trip_has_continuous_stm: &HashSet<&str>,
    shapes_available: bool,
) {
    let ti = &records.trip_interns;
    // TRP_004: report a dangling `shape_id` once per ROUTE, not once per TRIP.
    // The rule's `scope_key_field` is already `shape_id`; emitting once per trip contradicted
    // that declaration. Corpus run 16: 70,135 findings across 29 feeds, with 93.5% coming
    // from one root identity mismatch in two feeds (`mdb-3412`/`mdb-2027`, 32,797 each).
    // The defective object is the REFERENCED route, not every trip that uses it.
    // Value: (affected trip count, first trip ID, first trip line).
    let mut dangling_shapes: BTreeMap<&str, (u64, String, u64)> = BTreeMap::new();
    for rec in &records.trips {
        if rec.trip_id.is_empty() {
            continue;
        }
        let eid: Option<String> = Some(rec.trip_id.to_string());
        let rec_route_id = ti.route_id(rec);
        let rec_service_id = ti.service_id(rec);

        // TRP_002: route_id reference
        if !rec_route_id.is_empty() && !map.routes.contains_key(rec_route_id) {
            notices.push(notice(
                ctr,
                "TRP_002",
                EntityType::Trip,
                eid.clone(),
                eid.clone(),
                "trips.txt",
                Some(rec.line),
                Some("route_id"),
                Some(rec_route_id.to_string()),
                None,
                format!("Route '{}' is not defined in routes.txt.", rec_route_id),
                "Use a valid route_id.",
            ));
        }

        // TRP_003: service_id reference
        if !rec_service_id.is_empty() && !map.services.contains(rec_service_id) {
            notices.push(notice(
                ctr,
                "TRP_003",
                EntityType::Trip,
                eid.clone(),
                eid.clone(),
                "trips.txt",
                Some(rec.line),
                Some("service_id"),
                Some(rec_service_id.to_string()),
                None,
                format!(
                    "service_id '{}' is not defined in calendar or calendar_dates.",
                    rec_service_id
                ),
                "Use a valid service_id.",
            ));
        }

        // TRP_004: shape_id reference (when present). Emit after the loop, once per route.
        //
        // ⚠️ A `shape_id` that becomes empty after trimming is NOT a dangling reference; it is
        // an empty field. The field is optional and may be left empty. In `mdb-992`, `shape_id ' '`
        // produced a "' ' route not defined" finding. Surrounding whitespace belongs to `DQ_016`;
        // K7's whitespace suppression cannot see this case because the trimmed counterpart
        // (the empty string) is not in the target set. A NUL character is no id either
        // (`mdb-922`, `tfs-276` write `\0` for "no shape"); `trim` alone keeps it.
        if shapes_available {
            let blank = |s: &str| s.chars().all(|c| c.is_whitespace() || c == '\0');
            if let Some(sid) = ti.shape_id(rec).filter(|s| !blank(s)) {
                if !map.shape_points.contains_key(sid) {
                    let entry = dangling_shapes
                        .entry(sid)
                        .or_insert_with(|| (0, rec.trip_id.to_string(), rec.line));
                    entry.0 += 1;
                }
            }
        }

        // TRP_019: shape_id is required while continuous service is active
        if rec.shape_idx == 0 {
            let route_continuous = map
                .routes
                .get(rec_route_id)
                .and_then(|&idx| records.routes.get(idx))
                .map(|r| {
                    // 🔴 The value set is {0, 2, 3}, NOT 1 (#170).
                    //
                    // Spec for `trips.shape_id`: "Required if the trip has a continuous
                    // pickup or drop-off behavior defined either in routes.txt or in
                    // stop_times.txt." The enum is defined as follows:
                    //   0        → continuous pickup/drop-off YES
                    //   1 / empty → continuous pickup/drop-off NO ← does not trigger the condition
                    //   2        → phone-arranged continuous pickup/drop-off → YES
                    //   3        → driver-arranged continuous pickup/drop-off → YES
                    //
                    // The predicate was `Some(0) | Some(1)`: it demanded shape_id from valid
                    // feeds by including 1 (continuous service NO), while skipping 2/3
                    // (continuous service YES) and missing real violations. Corpus: 215,288
                    // findings across 100 feeds; two of three sampled feeds used value 1
                    // (`tdg-83921`, `tdg-81645`).
                    matches!(r.continuous_pickup, Some(0) | Some(2) | Some(3))
                        || matches!(r.continuous_drop_off, Some(0) | Some(2) | Some(3))
                })
                .unwrap_or(false);

            if route_continuous || trip_has_continuous_stm.contains(rec.trip_id.as_str()) {
                notices.push(notice(
                    ctr,
                    "TRP_019",
                    EntityType::Trip,
                    eid.clone(),
                    eid.clone(),
                    "trips.txt",
                    Some(rec.line),
                    Some("shape_id"),
                    None,
                    None,
                    format!(
                        "trip_id '{}' has active continuous_pickup/drop_off — shape_id is required.",
                        rec.trip_id
                    ),
                    "Add shape geometry to shapes.txt and fill in shape_id in trips.txt.",
                ));
            }
        }
    }

    // TRP_004 emission: ONE finding per route. `BTreeMap` provides deterministic order.
    // The entity is `Shape` (the defective referenced route); the example trip and affected
    // trip count are carried in `details` so consumers can still navigate to a row.
    for (sid, (trips, first_trip, first_line)) in dangling_shapes {
        let message = if trips == 1 {
            format!(
                "Shape '{sid}' is not defined in shapes.txt; trip '{first_trip}' refers to it."
            )
        } else {
            format!(
                "Shape '{sid}' is not defined in shapes.txt; {trips} trips refer to it (e.g. '{first_trip}')."
            )
        };
        let mut n = notice(
            ctr,
            "TRP_004",
            EntityType::Shape,
            Some(sid.to_string()),
            Some(sid.to_string()), // scope_key = shape_id
            "trips.txt",
            Some(first_line),
            Some("shape_id"),
            Some(sid.to_string()),
            None,
            message,
            "Use a valid shape_id or leave the field empty.",
        );
        let mut details: BTreeMap<String, String> = BTreeMap::new();
        details.insert("affected_trips".to_string(), trips.to_string());
        details.insert("example_trip".to_string(), first_trip);
        n.details = Some(details.into());
        notices.push(n);
    }
}

// ── STM_001-002: stop_times cross-ref ─────────────────────────────────────────

// ── PTH_014: pathway_id referential integrity — same-station cross-ref ────────

/// PTH_014: cross-station pathways below this distance are realistic walking connections
/// between neighboring stops and are suppressed (VBB Potsdam "Platz der Einheit" child stops,
/// ~150 m). Above this distance, treat the pathway as a possible wrong stop_id reference and fire.
const PTH014_WALK_MAX_M: f64 = 300.0;
/// Marks the summary just raised when whitespace alone keeps every listed ID from matching; K7
/// declares it under the DQ_016 of the file that carries the whitespace.
fn mark_whitespace_summary(
    notices: &mut [Notice],
    records: &EntityRecords,
    missing: &[&str],
    own_file: &str,
) {
    let file = crate::whitespace_fk::PaddedReferences::new(records).summary_file(missing, own_file);
    if let (Some(file), Some(n)) = (file, notices.last_mut()) {
        n.details
            .get_or_insert_with(Default::default)
            .insert("whitespace_join_file".to_string(), file);
    }
}

/// Cross-file transfer rules that share the TRF planner context (`add_transfer_context`).
/// Kept here, away from the field-name literals, so the emit-identity scan keeps reading these
/// rule IDs at their own emission sites.
const XFL_TRANSFER_RULES: [&str; 2] = ["XFL_020", "XFL_021"];
/// STP_009/011 planner context: a station this close is named as the likely intended parent.
const STP009_STATION_KM: f64 = 1.0;
/// STP_012/015 planner context sizes: a station's platforms named, the levels listed.
const STP_CONTEXT_LIST: usize = 10;
/// SHP_019 planner context: the trips without stop times named per shape.
const SHP019_TRIPS: usize = 5;

/// The nearest station (location_type 1) within `STP009_STATION_KM` of a stop: (km, stop_id).
fn nearest_station<'a>(
    records: &'a EntityRecords,
    rec: &crate::k2::stops::StopRecord,
) -> Option<(f64, &'a str)> {
    let (lat, lon) = (rec.stop_lat?, rec.stop_lon?);
    records
        .stops
        .iter()
        .filter(|s| s.location_type == Some(1) && s.stop_id != rec.stop_id)
        .filter_map(|s| {
            let (slat, slon) = (s.stop_lat?, s.stop_lon?);
            Some((
                crate::k5_derived::haversine_km(lat, lon, slat, slon),
                s.stop_id.as_str(),
            ))
        })
        .filter(|(km, _)| *km <= STP009_STATION_KM)
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)))
}

fn insert_nearest_station(n: &mut Notice, nearest: Option<(f64, &str)>) {
    if let Some((km, id)) = nearest {
        let d = n.details.get_or_insert_with(Default::default);
        d.insert("nearest_station_id".to_string(), id.to_string());
        d.insert(
            "nearest_station_m".to_string(),
            format!("{:.0}", km * 1000.0),
        );
    }
}

/// PTH_014 walking-distance evidence (m). The guard asks "is the WALK short between the
/// endpoints?", so the source order is (#187):
///
/// 1. **Declared `pathways.txt.length`.** The only field measuring the pathway's actual walking
///    length; the producer writes it deliberately.
/// 2. **Endpoint coordinates** (when `length` is absent). Geodesic distance is straight-line,
///    not walking distance — use it only when no better source exists.
/// 3. **`None` when both are absent** → do not apply the guard; continue the normal rule path.
///
/// #187 · MBTA Winter Street Concourse (`dwnxg-385`/`386`): `node-dwnxg-concourse`
/// without coordinates (generic-node coordinates are OPTIONAL), `length=142,3416` m.
///
/// `length` is evidence only when finite and `>= 0`: `PTH_006` reports negative values but
/// still records them; this rule rejects the invalid declaration here.
fn pth014_distance_m(
    rec: &crate::k2::pathways::PathwayRecord,
    stop_coord: &HashMap<&str, (f64, f64)>,
) -> Option<f64> {
    if let Some(length) = rec.length.filter(|v| v.is_finite() && *v >= 0.0) {
        return Some(length);
    }
    match (
        stop_coord.get(rec.from_stop_id.as_str()),
        stop_coord.get(rec.to_stop_id.as_str()),
    ) {
        (Some(&(la, lo)), Some(&(lb, lob))) => {
            Some(crate::k5_derived::haversine_km(la, lo, lb, lob) * 1000.0)
        }
        _ => None,
    }
}

fn check_pathways(
    records: &EntityRecords,
    _map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    if records.pathways.is_empty() {
        return;
    }

    // stop_id → parent_station
    let stop_parent: HashMap<&str, &str> = records
        .stops
        .iter()
        .filter_map(|s| {
            s.row
                .get("parent_station")
                .map(|p| (s.stop_id.as_str(), p.trim()))
        })
        .filter(|(_, p)| !p.is_empty())
        .collect();

    // stop_id → location_type
    let stop_loc: HashMap<&str, Option<u32>> = records
        .stops
        .iter()
        .map(|s| (s.stop_id.as_str(), s.location_type))
        .collect();

    // stop_id → (lat, lon) — for the short-distance guard (only when both are present)
    let stop_coord: HashMap<&str, (f64, f64)> = records
        .stops
        .iter()
        .filter_map(|s| match (s.stop_lat, s.stop_lon) {
            (Some(la), Some(lo)) => Some((s.stop_id.as_str(), (la, lo))),
            _ => None,
        })
        .collect();

    // PTH_014: from_stop_id and to_stop_id resolve to different stations — reference integrity violation
    for rec in &records.pathways {
        if rec.pathway_id.is_empty() {
            continue;
        }
        // A-narrowing (2026-07-24, VBB mdb-782): location_type=2 (entrance/exit) is the
        // station's boundary with the outside world. If one endpoint is an entrance, a pathway
        // may cross the street to a neighboring station — a legitimate transfer walk (VBB rail
        // stations such as Alexanderplatz/Spandau use this pattern), not an error. Crossing the
        // station boundary is a topology issue only when both endpoints are INTERNAL locations
        // (platform=0 / generic node=3 / boarding area=4).
        let from_lt = stop_loc.get(rec.from_stop_id.as_str()).and_then(|l| *l);
        let to_lt = stop_loc.get(rec.to_stop_id.as_str()).and_then(|l| *l);
        if from_lt == Some(2) || to_lt == Some(2) {
            continue;
        }
        let from_station = station_context(rec.from_stop_id.as_str(), &stop_parent, &stop_loc);
        let to_station = station_context(rec.to_stop_id.as_str(), &stop_parent, &stop_loc);
        if let (Some(fs), Some(ts)) = (from_station, to_station) {
            if fs != ts {
                // Short cross-station pathway: a realistic walking connection between neighboring
                // stops (VBB Potsdam "Platz der Einheit/West" ↔ ".../Bildungsforum" ~150 m),
                // not a topology error → skip. Fire only when endpoints are far apart (possible
                // wrong stop_id reference). See `pth014_distance_m` for distance source:
                // declared `length` first, endpoint coordinates otherwise (#187).
                if pth014_distance_m(rec, &stop_coord)
                    .is_some_and(|meters| meters <= PTH014_WALK_MAX_M)
                {
                    continue;
                }
                let mut n = notice(
                    ctr,
                    "PTH_014",
                    EntityType::Pathway,
                    Some(rec.pathway_id.clone()),
                    Some(rec.pathway_id.clone()),
                    "pathways.txt",
                    Some(rec.line),
                    Some("from_stop_id|to_stop_id"),
                    Some(format!("from_station={fs}, to_station={ts}")),
                    Some("must be within the same station".to_string()),
                    format!(
                        "pathway_id '{}' links different stations (from_station='{fs}', to_station='{ts}').",
                        rec.pathway_id
                    ),
                    "Check that both endpoints resolve to the same parent station. If the passage between two stations is intentional, model its outer end as an entrance (location_type=2).",
                );
                let mut d = std::collections::BTreeMap::new();
                d.insert("from_station".to_string(), fs.to_string());
                d.insert("to_station".to_string(), ts.to_string());
                n.details = Some(d.into());
                notices.push(n);
            }
        }
    }

    // PTH_019: generic node (location_type=3) connected to only one pathway → dead end
    {
        // What is counted is the number of NEIGHBORS, not pathway ROWS. Writing two
        // separate pathway rows between the same two stops (e.g. one per direction) does
        // not stop the node from being a dead end: it still opens onto only one place.
        // Counting rows left the rule blind in feeds that use this layout. MobilityData
        // says the same: "A generic node has only one incident location in a pathway graph."
        // A self-loop edge does not count as a neighbor; that is PTH_012's (loop) concern.
        let mut neighbours: HashMap<&str, std::collections::BTreeSet<&str>> = HashMap::new();
        for rec in &records.pathways {
            let (f, t) = (rec.from_stop_id.as_str(), rec.to_stop_id.as_str());
            if f == t {
                continue;
            }
            neighbours.entry(f).or_default().insert(t);
            neighbours.entry(t).or_default().insert(f);
        }
        for stop in &records.stops {
            if stop.location_type != Some(3) {
                continue;
            }
            let count = neighbours
                .get(stop.stop_id.as_str())
                .map(|s| s.len())
                .unwrap_or(0);
            if count == 1 {
                notices.push(notice(
                    ctr,
                    "PTH_019",
                    EntityType::Stop,
                    Some(stop.stop_id.clone()),
                    Some(stop.stop_id.clone()),
                    "stops.txt",
                    Some(stop.line),
                    Some("stop_id"),
                    Some("1".to_string()),
                    Some("≥2".to_string()),
                    format!(
                        "stop_id '{}' (generic node, location_type=3) is linked to only 1 pathway — a dead end in the network.",
                        stop.stop_id
                    ),
                    "Ensure all generic nodes (location_type=3) are connected to at least two pathways.",
                ));
            }
        }
    }

    // LVL_006: level_id missing on one of the end stops of an elevator (pathway_mode=5)
    {
        let stop_level: HashMap<&str, bool> = records
            .stops
            .iter()
            .map(|s| {
                (
                    s.stop_id.as_str(),
                    s.level_id.as_deref().is_some_and(|l| !l.is_empty()),
                )
            })
            .collect();

        let mut seen: HashSet<&str> = HashSet::new();
        for rec in &records.pathways {
            if rec.pathway_mode != Some(5) {
                continue;
            }
            for stop_id in [rec.from_stop_id.as_str(), rec.to_stop_id.as_str()] {
                if seen.contains(stop_id) {
                    continue;
                }
                let has_level = stop_level.get(stop_id).copied().unwrap_or(false);
                if !has_level {
                    seen.insert(stop_id);
                    let stop_rec = records.stops.iter().find(|s| s.stop_id == stop_id);
                    notices.push(notice(
                        ctr,
                        "LVL_006",
                        EntityType::Stop,
                        Some(stop_id.to_string()),
                        Some(stop_id.to_string()),
                        "stops.txt",
                        stop_rec.map(|s| s.line),
                        Some("level_id"),
                        None,
                        Some("non-empty".to_string()),
                        format!(
                            "stop_id '{stop_id}' is linked to an elevator pathway but has no level_id."
                        ),
                        "Add a level_id to stops connected to elevator pathways.",
                    ));
                }
            }
        }
    }
}

// ── CAL_009, CAL_011: calendar cross-ref ──────────────────────────────────────

fn check_calendar(
    records: &EntityRecords,
    _map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    today: u32,
) {
    // CAL_009: the feed's publication window has completely ended (no service is active).
    if !records.calendars.is_empty() {
        let all_expired = records
            .calendars
            .iter()
            .all(|r| r.end_date.map(|d| date_to_u32(d) < today).unwrap_or(false));
        if all_expired {
            let expired_services = records
                .calendars
                .iter()
                .filter(|rec| !rec.service_id.is_empty())
                .count();
            // Planner context: the latest end date any calendar reaches.
            let last_end = records
                .calendars
                .iter()
                .filter_map(|r| r.end_date.map(date_to_u32))
                .max();
            let mut n = notice(
                ctr,
                "CAL_009",
                EntityType::Feed,
                None,
                None,
                "calendar.txt",
                None,
                None,
                Some(expired_services.to_string()),
                None,
                format!(
                    "The end_date of every calendar.txt service in the feed is in the past ({expired_services} services)."
                ),
                "Update the calendar end_date values so at least one service has future active dates.",
            );
            if let Some(last) = last_end {
                n.details
                    .get_or_insert_with(Default::default)
                    .insert("last_end_date", last.to_string());
            }
            notices.push(n);
        }
    }

    // CAL_011: service is unused by any trip (orphan).
    let ti_cal = &records.trip_interns;
    let used_services: HashSet<&str> = records.trips.iter().map(|t| ti_cal.service_id(t)).collect();
    for rec in &records.calendars {
        if rec.service_id.is_empty() {
            continue;
        }
        if !used_services.contains(rec.service_id.as_str()) {
            notices.push(notice(
                ctr,
                "CAL_011",
                EntityType::Service,
                Some(rec.service_id.clone()),
                Some(rec.service_id.clone()),
                "calendar.txt",
                Some(rec.line),
                Some("service_id"),
                Some(rec.service_id.clone()),
                None,
                format!(
                    "Calendar '{}' is not used by any trip.",
                    rec.service_id
                ),
                "Remove the unused service or assign it to at least one trip.",
            ));
        }
    }

    // CAL_018: all weekly days are inactive AND calendar_dates has no exception_type=1 override.
    {
        let services_with_added: HashSet<&str> = records
            .calendar_dates
            .added
            .keys()
            .map(|s| s.as_str())
            .collect();
        for rec in &records.calendars {
            if rec.service_id.is_empty() {
                continue;
            }
            let all_inactive = rec.days.iter().all(|d| d.is_none_or(|v| v == 0));
            if all_inactive && !services_with_added.contains(rec.service_id.as_str()) {
                notices.push(notice(
                    ctr,
                    "CAL_018",
                    EntityType::Service,
                    Some(rec.service_id.clone()),
                    Some(rec.service_id.clone()),
                    "calendar.txt",
                    Some(rec.line),
                    // The condition is all SEVEN day fields being 0 (the same field set as CAL_006).
                    Some("monday|tuesday|wednesday|thursday|friday|saturday|sunday"),
                    None,
                    None,
                    format!(
                        "Calendar '{}' has every weekday inactive (0) and no active day (exception_type=1) in calendar_dates.txt; this service never runs.",
                        rec.service_id
                    ),
                    "Set at least one weekday to active (1) or add calendar_dates entries for this service.",
                ));
            }
        }
    }
}

// ── CLD_004: calendar_dates coverage check ────────────────────────────────────

fn check_calendar_dates(
    records: &EntityRecords,
    _map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    // CLD_004: when calendar.txt is absent, does calendar_dates cover every date?
    // This check verifies that service_ids with exception_type=1 (added day) in
    // calendar_dates have at least one date.
    if records.calendars.is_empty() && !records.calendar_dates.exception_count.is_empty() {
        // added.keys() = service_ids with at least one exception_type=1 record (even invalid date)
        let has_added: HashSet<&str> = records
            .calendar_dates
            .added
            .keys()
            .map(|s| s.as_str())
            .collect();
        // Every service_id in trips must have at least one exception_type=1 record.
        let ti_cld = &records.trip_interns;
        let trip_services: HashSet<&str> =
            records.trips.iter().map(|t| ti_cld.service_id(t)).collect();
        for sid in &trip_services {
            if !has_added.contains(*sid) {
                // No exception_type=1 record exists for this service_id.
                // Without calendar.txt, this service never runs.
                let line = records.calendar_dates.first_line.get(*sid).copied();
                notices.push(notice(
                    ctr,
                    "CLD_004",
                    EntityType::Service,
                    Some(sid.to_string()),
                    Some(sid.to_string()),
                    "calendar_dates.txt",
                    line,
                    Some("service_id"),
                    Some(sid.to_string()),
                    None,
                    format!(
                        "calendar.txt is missing; no exception_type=1 (active day) record was found for service_id '{sid}'.",
                    ),
                    "Add at least one calendar_dates.txt row with exception_type=1 for this service, or add a calendar.txt entry with at least one active day.",
                ));
            }
        }
    }
}

// ── FRQ_001: frequency cross-ref ──────────────────────────────────────────────

fn check_frequencies(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    trips_in_stm: &HashSet<&str>,
) {
    for rec in &records.frequencies {
        if rec.trip_id.is_empty() {
            continue;
        }

        // FRQ_001: trip_id is not defined in trips.txt.
        if !map.trips.contains_key(rec.trip_id.as_str()) {
            notices.push(notice(
                ctr,
                "FRQ_001",
                EntityType::Trip,
                Some(rec.trip_id.clone()),
                Some(rec.trip_id.clone()),
                "frequencies.txt",
                Some(rec.line),
                Some("trip_id"),
                Some(rec.trip_id.clone()),
                None,
                format!("Trip code '{}' is not defined in trips.txt.", rec.trip_id),
                "Use a valid trip_id.",
            ));
            if let Some(finding) = notices.last_mut() {
                crate::k2::frequencies::add_frequency_row_context(
                    std::slice::from_mut(finding),
                    &rec.row,
                );
            }
        }

        // TRP_017: a VALID frequency-based trip in trips.txt is missing from stop_times.
        // A trip absent from trips.txt is the root FK error FRQ_001; do not emit a derivative notice.
        if map.trips.contains_key(rec.trip_id.as_str())
            && !trips_in_stm.contains(rec.trip_id.as_str())
        {
            let mut n = notice(
                ctr,
                "TRP_017",
                EntityType::Trip,
                Some(rec.trip_id.clone()),
                Some(rec.trip_id.clone()),
                "frequencies.txt",
                Some(rec.line),
                Some("trip_id"),
                Some(rec.trip_id.clone()),
                None,
                format!(
                    "The frequency-based trip '{}' has no stops in stop_times.txt.",
                    rec.trip_id
                ),
                "Add stop_times records for this frequency-based trip.",
            );
            // Planner context: the frequency window and headway as written.
            let details = n.details.get_or_insert_with(Default::default);
            let hm = |t: (u32, u32, u32)| format!("{:02}:{:02}", t.0, t.1);
            if let Some(t) = rec.start_time {
                details.insert("start_time", hm(t));
            }
            if let Some(t) = rec.end_time {
                details.insert("end_time", hm(t));
            }
            if let Some(h) = rec.headway_secs {
                details.insert("headway_secs", h.to_string());
            }
            notices.push(n);
        }
    }
}

// ── TRF_006-009, TRF_013-015: transfer cross-ref ──────────────────────────────

/// Planner context on every transfer finding: the two stops (the engine had them only in its
/// Turkish message), the trips/routes the row names, its type and time, and for a repeated row
/// the first one. Only `details` keys are added; findings are unchanged.
fn add_transfer_context(
    findings: &mut [Notice],
    rec: &crate::k2::transfers::TransferRecord,
    first_line: Option<u64>,
) {
    // The XFL transfer rules get the same context; other groups' findings raised in this
    // loop are left untouched.
    for finding in findings.iter_mut().filter(|n| {
        n.rule_id.starts_with("TRF_") || XFL_TRANSFER_RULES.contains(&n.rule_id.as_str())
    }) {
        let details = finding.details.get_or_insert_with(Default::default);
        for (key, value) in [
            ("from_stop_id", Some(rec.from_stop_id.as_str())),
            ("to_stop_id", Some(rec.to_stop_id.as_str())),
            ("from_trip_id", rec.from_trip_id.as_deref()),
            ("to_trip_id", rec.to_trip_id.as_deref()),
            ("from_route_id", rec.from_route_id.as_deref()),
            ("to_route_id", rec.to_route_id.as_deref()),
        ] {
            if let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) {
                details.insert(key.to_string(), value.to_string());
            }
        }
        if let Some(kind) = rec.transfer_type {
            details.insert("transfer_type".to_string(), kind.to_string());
        }
        if let Some(seconds) = rec.min_transfer_time {
            details.insert("min_transfer_time".to_string(), seconds.to_string());
        }
        if let Some(line) = first_line {
            details.insert("first_line".to_string(), line.to_string());
        }
    }
}

fn check_transfers(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    trips_in_stm: &HashSet<&str>,
    // #15/#38: trip_stop_set uses u32 internally (an intern index); convert with stop_id_to_idx.
    trip_stops: &FxHashMap<SmolStr, Vec<u32>>,
    stop_id_to_idx: &FxHashMap<smol_str::SmolStr, u32>,
) {
    let ti_trf = &records.trip_interns;
    for rec in &records.transfers {
        let first_notice = notices.len();
        let ttype = rec.transfer_type;

        // Transfer-row identity: the same `from_stop_id|to_stop_id` key as TRF_004/TRF_011
        // (trimmed like K2's `derive_scope_key`). It remains populated if either side is empty:
        // a `None` root would suppress every transfer finding in the feed.
        let row_scope = format!("{}|{}", rec.from_stop_id.trim(), rec.to_stop_id.trim());

        // TRF_003: from_stop_id or to_stop_id is not found in stops.txt.
        for (field, stop_id) in [
            ("from_stop_id", rec.from_stop_id.as_str()),
            ("to_stop_id", rec.to_stop_id.as_str()),
        ] {
            if !stop_id.is_empty() && !map.stops.contains_key(stop_id) {
                notices.push(notice(
                    ctr,
                    "TRF_003",
                    EntityType::Transfer,
                    None,
                    Some(row_scope.clone()),
                    "transfers.txt",
                    Some(rec.line),
                    Some(field),
                    Some(stop_id.to_string()),
                    None,
                    format!("{field} '{stop_id}' is not defined in stops.txt."),
                    "Use a valid to_leg_group_id.",
                ));
            }
        }

        // TRF_010: min_transfer_time is too long (> 3600 s).
        const MAX_TRANSFER_SEC: u32 = 3600;
        if let Some(mtt) = rec.min_transfer_time {
            if mtt > MAX_TRANSFER_SEC {
                notices.push(notice(
                    ctr, "TRF_010", EntityType::Transfer,
                    None, Some(row_scope.clone()), "transfers.txt", Some(rec.line), Some("min_transfer_time"),
                    Some(format!("{mtt}s")), Some(format!("≤ {MAX_TRANSFER_SEC}s")),
                    format!("The min_transfer_time of transfer '{}' → '{}' is {}s ({:.0} minutes), too long.",
                        rec.from_stop_id, rec.to_stop_id, mtt, mtt as f64 / 60.0),
                    "Review min_transfer_time; enter a realistic transfer duration in seconds.",
                ));
            }
            // min_transfer_time = 0 says the transfer is instant. That holds for the same stop or a few
            // metres; MobilityData 9.0 warns at any distance above 0, which hits producers writing 0
            // for same-platform transfers (local corpus 12-03: 82k rows under 20 m). Beyond
            // TRF020_ZERO_TIME_M (50 s at 2 m/s) a 0 cannot be a rounding: mdb-2898 writes 0 s
            // for 428 m, mdb-771 for 143 m (local corpus: ~6.2k rows, 8 feeds).
            const TRF020_ZERO_TIME_M: f64 = 100.0;
            {
                let pair = map
                    .stops
                    .get(rec.from_stop_id.as_str())
                    .and_then(|&i| records.stops.get(i))
                    .zip(
                        map.stops
                            .get(rec.to_stop_id.as_str())
                            .and_then(|&i| records.stops.get(i)),
                    );
                if let Some((a, b)) = pair {
                    if let (Some(lat1), Some(lon1), Some(lat2), Some(lon2)) =
                        (a.stop_lat, a.stop_lon, b.stop_lat, b.stop_lon)
                    {
                        let p1 = lat1.to_radians();
                        let p2 = lat2.to_radians();
                        let dp = (lat2 - lat1).to_radians();
                        let dl = (lon2 - lon1).to_radians();
                        let h = (dp / 2.0).sin().powi(2)
                            + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
                        let distance_m = 6_371_000.0 * 2.0 * h.sqrt().atan2((1.0 - h).sqrt());
                        if mtt == 0 && distance_m > TRF020_ZERO_TIME_M {
                            notices.push(notice(ctr, "TRF_020", EntityType::Transfer, None, None,
                                "transfers.txt", Some(rec.line), Some("min_transfer_time"),
                                Some(format!("{distance_m:.0} m in 0 s")), Some(format!("≤ {TRF020_ZERO_TIME_M:.0} m when min_transfer_time is 0")),
                                format!("Transfer '{}' → '{}' allows 0s to walk {:.0}m.", rec.from_stop_id, rec.to_stop_id, distance_m),
                                "Raise min_transfer_time, or check the transfer stops."));
                            if let Some(finding) = notices.last_mut() {
                                finding
                                    .details
                                    .get_or_insert_with(Default::default)
                                    .insert("distance_m".to_string(), format!("{distance_m:.0}"));
                            }
                        }
                        let speed = if mtt > 0 { distance_m / mtt as f64 } else { 0.0 };
                        if speed > 2.0 {
                            notices.push(notice(ctr, "TRF_020", EntityType::Transfer, None, None,
                                "transfers.txt", Some(rec.line), Some("min_transfer_time"),
                                Some(format!("{speed:.2} m/s")), Some("≤ 2.00 m/s".to_string()),
                                format!("Transfer '{}' → '{}' needs walking {:.0}m in {}s ({speed:.2} m/s).", rec.from_stop_id, rec.to_stop_id, distance_m, mtt),
                                "Raise min_transfer_time, or check the transfer stops."));
                            if let Some(finding) = notices.last_mut() {
                                finding
                                    .details
                                    .get_or_insert_with(Default::default)
                                    .insert("distance_m".to_string(), format!("{distance_m:.0}"));
                            }
                        }
                    }
                }
            }
        }

        // TRF_018: transfer within the same trip (from_trip_id == to_trip_id).
        if let (Some(ref fti), Some(ref tti)) = (&rec.from_trip_id, &rec.to_trip_id) {
            if fti == tti {
                notices.push(notice(
                    ctr, "TRF_018", EntityType::Transfer,
                    // We have the trip ID; leaving it empty would produce "the same trip ('')".
                    Some(fti.clone()), None, "transfers.txt", Some(rec.line), Some("from_trip_id"),
                    Some(fti.clone()), None,
                    format!("from_trip_id and to_trip_id are the same trip ('{fti}'); the transfer has no meaning."),
                    "from_trip_id and to_trip_id must reference different trips.",
                ));
            }
        }

        // TRF_006: from_trip_id reference.
        if let Some(ref fti) = rec.from_trip_id {
            if !map.trips.contains_key(fti.as_str()) {
                notices.push(notice(
                    ctr,
                    "TRF_006",
                    EntityType::Transfer,
                    None,
                    Some(fti.clone()),
                    "transfers.txt",
                    Some(rec.line),
                    Some("from_trip_id"),
                    Some(fti.clone()),
                    None,
                    format!("from_trip_id '{fti}' is not defined in trips.txt."),
                    "Use a valid trip_id from trips.txt for from_trip_id.",
                ));
            }
        }

        // TRF_007: to_trip_id reference.
        if let Some(ref tti) = rec.to_trip_id {
            if !map.trips.contains_key(tti.as_str()) {
                notices.push(notice(
                    ctr,
                    "TRF_007",
                    EntityType::Transfer,
                    None,
                    Some(tti.clone()),
                    "transfers.txt",
                    Some(rec.line),
                    Some("to_trip_id"),
                    Some(tti.clone()),
                    None,
                    format!("to_trip_id '{tti}' is not defined in trips.txt."),
                    "Use a valid trip_id from trips.txt for to_trip_id.",
                ));
            }
        }

        // TRF_008: from_route_id reference.
        if let Some(ref fri) = rec.from_route_id {
            if !map.routes.contains_key(fri.as_str()) {
                notices.push(notice(
                    ctr,
                    "TRF_008",
                    EntityType::Transfer,
                    None,
                    Some(fri.clone()),
                    "transfers.txt",
                    Some(rec.line),
                    Some("from_route_id"),
                    Some(fri.clone()),
                    None,
                    format!("from_route_id '{fri}' is not defined in routes.txt."),
                    "Use a valid route_id from routes.txt for from_route_id.",
                ));
            }
        }

        // TRF_009: to_route_id reference.
        if let Some(ref tri) = rec.to_route_id {
            if !map.routes.contains_key(tri.as_str()) {
                notices.push(notice(
                    ctr,
                    "TRF_009",
                    EntityType::Transfer,
                    None,
                    Some(tri.clone()),
                    "transfers.txt",
                    Some(rec.line),
                    Some("to_route_id"),
                    Some(tri.clone()),
                    None,
                    format!("to_route_id '{tri}' is not defined in routes.txt."),
                    "Use a valid route_id from routes.txt for to_route_id.",
                ));
            }
        }

        // TRF_013: from_trip_id and to_trip_id are required for transfer_type=4/5.
        if matches!(ttype, Some(4) | Some(5))
            && (rec.from_trip_id.is_none() || rec.to_trip_id.is_none())
        {
            notices.push(notice(
                ctr,
                "TRF_013",
                EntityType::Transfer,
                None,
                None,
                "transfers.txt",
                Some(rec.line),
                Some("from_trip_id|to_trip_id"),
                None,
                Some("both trip_id values are required for type 4/5".to_string()),
                format!(
                    "from_trip_id and to_trip_id are required for transfer_type={}.",
                    ttype.unwrap()
                ),
                "Fill in both from_trip_id and to_trip_id for linked-trip transfers.",
            ));
        }

        // TRF_014: an in-seat transfer has no stop_times record for the trip.
        if matches!(ttype, Some(4) | Some(5)) {
            for (field, trip_id_opt) in [
                ("from_trip_id", &rec.from_trip_id),
                ("to_trip_id", &rec.to_trip_id),
            ] {
                if let Some(tid) = trip_id_opt {
                    if map.trips.contains_key(tid.as_str()) && !trips_in_stm.contains(tid.as_str())
                    {
                        notices.push(notice(
                            ctr, "TRF_014", EntityType::Transfer,
                            None, None, "transfers.txt", Some(rec.line), Some(field),
                            Some(tid.clone()), None,
                            format!("{field} '{tid}' exists in trips.txt but has no record in stop_times.txt; an in-seat transfer cannot happen."),
                            "Add stop_times records for the referenced trip.",
                        ));
                    }
                }
            }
        }

        // TRF_019: different route_type in an in-seat transfer (InconsistentRouteTypeForInSeatTransfer).
        if matches!(ttype, Some(4) | Some(5)) {
            if let (Some(ref fti), Some(ref tti)) = (&rec.from_trip_id, &rec.to_trip_id) {
                let from_rtype = map.trips.get(fti.as_str()).and_then(|&tidx| {
                    let rid = ti_trf.route_id(&records.trips[tidx]);
                    map.routes
                        .get(rid)
                        .and_then(|&ridx| records.routes[ridx].route_type)
                });
                let to_rtype = map.trips.get(tti.as_str()).and_then(|&tidx| {
                    let rid = ti_trf.route_id(&records.trips[tidx]);
                    map.routes
                        .get(rid)
                        .and_then(|&ridx| records.routes[ridx].route_type)
                });
                if let (Some(fr), Some(tr)) = (from_rtype, to_rtype) {
                    if fr != tr {
                        notices.push(notice(
                            ctr, "TRF_019", EntityType::Transfer,
                            None, None, "transfers.txt", Some(rec.line), Some("from_trip_id"),
                            Some(format!("from={fr}, to={tr}")), None,
                            format!(
                                "In-seat aktarma: from_trip_id '{fti}' route_type={fr}, to_trip_id '{tti}' route_type={tr} — uyumsuz."
                            ),
                            "Ensure both trips in an in-seat transfer use the same route_type.",
                        ));
                    }
                }
            }
        }

        // TRF_017: route mismatch in a trip transfer.
        if let (Some(ref fti), Some(ref fri)) = (&rec.from_trip_id, &rec.from_route_id) {
            if let Some(&tidx) = map.trips.get(fti.as_str()) {
                if ti_trf.route_id(&records.trips[tidx]) != fri.as_str() {
                    notices.push(notice(
                        ctr, "TRF_017", EntityType::Transfer,
                        None, None, "transfers.txt", Some(rec.line), Some("from_route_id"),
                        Some(fri.clone()),
                        Some(ti_trf.route_id(&records.trips[tidx]).to_string()),
                        format!(
                            "from_trip_id '{fti}' belongs to route_id '{}', but from_route_id '{fri}' is given.",
                            ti_trf.route_id(&records.trips[tidx])
                        ),
                        "Match from_route_id to the route_id of the related trip.",
                    ));
                }
            }
        }
        if let (Some(ref tti), Some(ref tri)) = (&rec.to_trip_id, &rec.to_route_id) {
            if let Some(&tidx) = map.trips.get(tti.as_str()) {
                if ti_trf.route_id(&records.trips[tidx]) != tri.as_str() {
                    notices.push(notice(
                        ctr, "TRF_017", EntityType::Transfer,
                        None, None, "transfers.txt", Some(rec.line), Some("to_route_id"),
                        Some(tri.clone()),
                        Some(ti_trf.route_id(&records.trips[tidx]).to_string()),
                        format!(
                            "to_trip_id '{tti}' belongs to route_id '{}', but to_route_id '{tri}' is given.",
                            ti_trf.route_id(&records.trips[tidx])
                        ),
                        "Match to_route_id to the route_id of the related trip.",
                    ));
                }
            }
        }

        // XFL_021: from_stop_id is not present in the trip's stop_times records.
        if let Some(ref fti) = rec.from_trip_id {
            let fsid = rec.from_stop_id.as_str();
            if !fsid.is_empty() && map.trips.contains_key(fti.as_str()) {
                let in_trip = stop_id_to_idx
                    .get(fsid)
                    .and_then(|idx| {
                        trip_stops
                            .get(fti.as_str())
                            .map(|s| s.binary_search(idx).is_ok())
                    })
                    .unwrap_or(false);
                if !in_trip {
                    notices.push(notice(
                        ctr, "XFL_021", EntityType::Transfer,
                        None, None, "transfers.txt", Some(rec.line), Some("from_stop_id"),
                        Some(fsid.to_string()), None,
                        format!("from_stop_id '{fsid}' is not in the stop_times records of from_trip_id '{fti}'."),
                        "Replace from_stop_id with a stop that from_trip_id actually serves.",
                    ));
                }
            }
        }
        if let Some(ref tti) = rec.to_trip_id {
            let tsid = rec.to_stop_id.as_str();
            if !tsid.is_empty() && map.trips.contains_key(tti.as_str()) {
                let in_trip = stop_id_to_idx
                    .get(tsid)
                    .and_then(|idx| {
                        trip_stops
                            .get(tti.as_str())
                            .map(|s| s.binary_search(idx).is_ok())
                    })
                    .unwrap_or(false);
                if !in_trip {
                    notices.push(notice(
                        ctr, "XFL_021", EntityType::Transfer,
                        None, None, "transfers.txt", Some(rec.line), Some("to_stop_id"),
                        Some(tsid.to_string()), None,
                        format!("to_stop_id '{tsid}' is not in the stop_times records of to_trip_id '{tti}'."),
                        "Replace to_stop_id with a stop that to_trip_id actually serves.",
                    ));
                }
            }
        }

        // XFL_020: invalid (trip_id, route_id) pair in the transfer — the trip is not on the specified route.
        for (trip_opt, route_opt, trip_field, route_field) in [
            (
                &rec.from_trip_id,
                &rec.from_route_id,
                "from_trip_id",
                "from_route_id",
            ),
            (
                &rec.to_trip_id,
                &rec.to_route_id,
                "to_trip_id",
                "to_route_id",
            ),
        ] {
            if let (Some(ref tid), Some(ref rid)) = (trip_opt, route_opt) {
                if let Some(&tidx) = map.trips.get(tid.as_str()) {
                    let actual_route = ti_trf.route_id(&records.trips[tidx]);
                    if actual_route != rid.as_str() {
                        notices.push(notice(
                            ctr, "XFL_020", EntityType::Transfer,
                            None, None, "transfers.txt", Some(rec.line), Some(route_field),
                            Some(rid.clone()), Some(actual_route.to_string()),
                            format!(
                                "The actual route of {trip_field} '{tid}' is '{}', but {route_field} '{rid}' is given.",
                                actual_route
                            ),
                            "Correct the (from_trip_id/to_trip_id, route_id) pair so the route matches the referenced trip.",
                        ));
                    }
                }
            }
        }

        // TRF_021: a transfers endpoint may only be a stop (0) or station (1). Spec:
        // "Identifies a stop (location_type=0) or a station (location_type=1) where a
        // connection between routes begins." An entrance/exit (2), generic node (3), or boarding
        // area (4) cannot be a transfer reference. Empty location_type counts as 0 in the spec.
        // This does not overlap TRF_015, which forbids location_type=1 for type=4/5 — a different set.
        for (field, stop_id) in [
            ("from_stop_id", rec.from_stop_id.as_str()),
            ("to_stop_id", rec.to_stop_id.as_str()),
        ] {
            let Some(&sidx) = map.stops.get(stop_id) else {
                continue;
            };
            if matches!(
                records.stops[sidx].location_type,
                Some(2) | Some(3) | Some(4)
            ) {
                let lt = records.stops[sidx].location_type.unwrap_or(0);
                notices.push(notice(
                    ctr, "TRF_021", EntityType::Transfer,
                    None, None, "transfers.txt", Some(rec.line), Some(field),
                    Some(stop_id.to_string()), Some("location_type 0 or 1".to_string()),
                    format!(
                        "{field} '{stop_id}' has location_type={lt}; a transfer can only refer to a stop (0) or a station (1).",
                    ),
                    "Reference a stop or a station in transfers.txt instead of an entrance, generic node or boarding area.",
                ));
            }
        }

        // TRF_015: for type=4/5, from/to_stop_id cannot be a station (location_type=1)
        if matches!(ttype, Some(4) | Some(5)) {
            for (field, stop_id) in [
                ("from_stop_id", rec.from_stop_id.as_str()),
                ("to_stop_id", rec.to_stop_id.as_str()),
            ] {
                if let Some(&sidx) = map.stops.get(stop_id) {
                    if records.stops[sidx].location_type == Some(1) {
                        notices.push(notice(
                            ctr,
                            "TRF_015",
                            EntityType::Transfer,
                            None,
                            None,
                            "transfers.txt",
                            Some(rec.line),
                            Some(field),
                            Some(stop_id.to_string()),
                            Some("location_type != 1".to_string()),
                            format!(
                                "{field} '{stop_id}' is a station (location_type=1); it must be a stop (0) in a linked-trip transfer.",
                            ),
                            "Use a regular stop (location_type=0) for linked-trip transfers, not a station or entrance.",
                        ));
                    }
                }
            }
        }
        add_transfer_context(&mut notices[first_notice..], rec, None);
    }

    // TRF_016: conflicting transfer records at exact specificity.
    {
        let mut seen_keys: HashMap<String, u64> = HashMap::new();
        for rec in &records.transfers {
            // 🔴 CONTEXT-FREE ROWS BELONG TO TRF_012 (Phase 3.1 adjudication).
            // The two rule cards CLAIMED a clean split — TRF_012 "only rows where all
            // from/to_trip_id and from/to_route_id fields are empty", TRF_016 "the full
            // six-field key" — but the code had NO filter: a context-free duplicate triggered
            // both rules. Measurement: both produced 5,204 findings on the same rows in
            // `mdb-1859`, with `observed` equal to `...|||| ` (empty context).
            // The documented decision had not been implemented, so the same fact was reported twice.
            let has_context = rec.from_trip_id.as_deref().is_some_and(|v| !v.is_empty())
                || rec.to_trip_id.as_deref().is_some_and(|v| !v.is_empty())
                || rec.from_route_id.as_deref().is_some_and(|v| !v.is_empty())
                || rec.to_route_id.as_deref().is_some_and(|v| !v.is_empty());
            if !has_context {
                continue;
            }
            let key = format!(
                "{}|{}|{}|{}|{}|{}",
                rec.from_stop_id,
                rec.to_stop_id,
                rec.from_trip_id.as_deref().unwrap_or(""),
                rec.to_trip_id.as_deref().unwrap_or(""),
                rec.from_route_id.as_deref().unwrap_or(""),
                rec.to_route_id.as_deref().unwrap_or(""),
            );
            if let Some(&prev_line) = seen_keys.get(&key) {
                notices.push(notice(
                    ctr,
                    "TRF_016",
                    EntityType::Transfer,
                    None,
                    None,
                    "transfers.txt",
                    Some(rec.line),
                    // All six fields forming the conflict (the DQ_021 composite-key pattern).
                    Some("from_stop_id|to_stop_id|from_trip_id|to_trip_id|from_route_id|to_route_id"),
                    Some(key.clone()),
                    None,
                    format!(
                        "A conflicting transfer record for the same (from_stop, to_stop, trip, route) combination (first seen: line {prev_line}); the priority is unclear.",
                    ),
                    "Remove or modify one of the conflicting transfer conditions.",
                ));
                let last = notices.len() - 1;
                add_transfer_context(&mut notices[last..], rec, Some(prev_line));
            } else {
                seen_keys.insert(key, rec.line);
            }
        }
    }

    // TRF_012: duplicate from_stop_id + to_stop_id pair (simple duplicate regardless of trip/route).
    {
        let mut seen_stops: HashMap<(&str, &str), u64> = HashMap::new();
        for rec in &records.transfers {
            // Check only rows without trip and route context.
            if rec.from_trip_id.is_some()
                || rec.to_trip_id.is_some()
                || rec.from_route_id.is_some()
                || rec.to_route_id.is_some()
            {
                continue;
            }
            let key = (rec.from_stop_id.as_str(), rec.to_stop_id.as_str());
            if let Some(&prev_line) = seen_stops.get(&key) {
                notices.push(notice(
                    ctr,
                    "TRF_012",
                    EntityType::Transfer,
                    None,
                    None,
                    "transfers.txt",
                    Some(rec.line),
                    Some("from_stop_id|to_stop_id"),
                    Some(format!("{}|{}", rec.from_stop_id, rec.to_stop_id)),
                    None,
                    format!(
                        "The transfer pair '{}' → '{}' repeats (first seen: line {prev_line}).",
                        rec.from_stop_id, rec.to_stop_id
                    ),
                    "Remove the duplicate transfer record.",
                ));
                let last = notices.len() - 1;
                add_transfer_context(&mut notices[last..], rec, Some(prev_line));
            } else {
                seen_stops.insert(key, rec.line);
            }
        }
    }
}

// ── FAR_008: fare reference ───────────────────────────────────────────────────

fn check_fare_attributes(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    suppress_whitespace_derivatives: bool,
    whitespace_suppressions: &mut WhitespaceSuppressions,
) {
    let multi_agency = records.agencies.len() > 1;

    for rec in &records.fare_attributes {
        if let Some(ref aid) = rec.agency_id {
            if !map.agencies.contains_key(aid.as_str()) {
                if suppress_whitespace_derivatives && map.agencies.contains_key(aid.trim()) {
                    whitespace_suppressions.record("fare_attributes.txt", "FAR_008");
                } else {
                    notices.push(notice(
                        ctr,
                        "FAR_008",
                        EntityType::Fare,
                        Some(rec.fare_id.clone()),
                        Some(rec.fare_id.clone()),
                        "fare_attributes.txt",
                        Some(rec.line),
                        Some("agency_id"),
                        Some(aid.clone()),
                        None,
                        format!("Agency code '{}' is not defined in agency.txt.", aid),
                        "Use a valid agency_id from agency.txt.",
                    ));
                }
            }
        } else {
            // FIN_013: do not repeat the same column policy for every fare; one summary per feed.
            if !multi_agency
                && records
                    .fare_attributes
                    .iter()
                    .find(|f| f.agency_id.is_none())
                    .is_some_and(|first| std::ptr::eq(first, rec))
            {
                let missing = records
                    .fare_attributes
                    .iter()
                    .filter(|f| f.agency_id.is_none())
                    .count();
                notices.push(notice(
                    ctr,
                    "FIN_013",
                    EntityType::Feed,
                    None,
                    None,
                    "fare_attributes.txt",
                    None,
                    Some("agency_id"),
                    Some(format!("{missing} missing records")),
                    Some("non-empty".to_string()),
                    format!("agency_id is missing on {missing} fare records; it is recommended with a single agency."),
                    "Fill in agency_id in fare_attributes.txt to clarify which agency each fare belongs to.",
                ));
            }
        }

    }
}

// ── FRL_001-005: fare_rules cross-ref ─────────────────────────────────────────

/// Fare pairs named by the FAR_010 summary.
const FAR010_EXAMPLES: usize = 5;

/// Planner context on a fare rule finding: what the rule row restricts (route, zones) and, when
/// its fare is defined, the fare's price and currency. Only `details` keys are added.
fn fare_rule_context(
    finding: Option<&mut Notice>,
    rec: &crate::k2::fare_rules::FareRuleRecord,
    records: &EntityRecords,
    map: &EntityMap,
) {
    let Some(finding) = finding else { return };
    let details = finding.details.get_or_insert_with(Default::default);
    for (key, value) in [
        ("route_id", &rec.route_id),
        ("origin_id", &rec.origin_id),
        ("destination_id", &rec.destination_id),
        ("contains_id", &rec.contains_id),
    ] {
        if let Some(value) = value.as_deref().filter(|v| !v.is_empty()) {
            details.insert(key.to_string(), value.to_string());
        }
    }
    let fare = map
        .fare_attrs
        .get(rec.fare_id.as_str())
        .and_then(|&i| records.fare_attributes.get(i));
    if let Some(fare) = fare {
        if let Some(price) = fare.price {
            details.insert("price".to_string(), price.to_string());
        }
        if !fare.currency_type.is_empty() {
            details.insert("currency_type".to_string(), fare.currency_type.clone());
        }
    }
}

fn check_fare_rules(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    suppress_whitespace_derivatives: bool,
    whitespace_suppressions: &mut WhitespaceSuppressions,
) {
    // K7 drops an FRL_002 that is only a whitespace symptom when fare_rules.txt has a DQ_016
    // root. With that root known here, the same test decides now and the notice is only
    // counted: mdb-992 padded every value and built 1.1M FRL_002 (1.2 GB) that K7 then dropped.
    let whitespace_references = suppress_whitespace_derivatives
        .then(|| crate::k7_reporting::WhitespaceReferences::from_records(records));
    // FRL_006: fare_attributes is defined but has no fare_rules records.
    if records.fare_rules.is_empty() && !records.fare_attributes.is_empty() {
        notices.push(notice(
            ctr,
            "FRL_006",
            EntityType::Fare,
            None,
            None,
            "fare_rules.txt",
            None,
            None,
            None,
            None,
            format!(
                "fare_attributes.txt defines {} fares but fare_rules.txt has no records.",
                records.fare_attributes.len()
            ),
            "If fares should be restricted to routes or zones, add the corresponding rules to fare_rules.txt; a general fare model may leave the file empty.",
        ));
    }

    // FK violation collectors: (ID) → (first line, number of repetitions).
    // BTreeMap → deterministic emission order.
    let mut frl001_bad: std::collections::BTreeMap<&str, (u64, u64)> = Default::default();
    // Every zone_id seen in origin_id, destination_id and contains_id: `None` when stops.txt defines
    // it, otherwise the first row and the number of rows. Sorted when emitted: a sorted map searched
    // for each of the 2.2 million references of mdb-992 took a third of this check.
    type SeenZones<'a> = FxHashMap<&'a str, Option<(&'a crate::k2::fare_rules::FareRuleRecord, u64)>>;
    let mut seen_zones: [SeenZones; 3] = Default::default();

    // Routes whose FRL_002 is known to be only a whitespace symptom: the answer depends on the route
    // id alone, so the finding is built for the first row of each and only counted for the rest.
    let mut padded_routes: FxHashSet<&str> = FxHashSet::default();
    let unconditional = |rec: &crate::k2::fare_rules::FareRuleRecord| {
        rec.route_id.is_none()
            && rec.origin_id.is_none()
            && rec.destination_id.is_none()
            && rec.contains_id.is_none()
    };
    // One fare for every journey, and nothing else: a flat fare, not a forgotten condition.
    let flat_fare = records
        .fare_rules
        .iter()
        .all(|rec| unconditional(rec) && rec.fare_id == records.fare_rules[0].fare_id);

    for rec in &records.fare_rules {
        // FRL_001: fare_id reference — one notice per DISTINCT ID (emitted below).
        // An undefined fare_id can repeat across thousands of feed rows: in mdb-2837,
        // fare_attributes.txt was ABSENT and fare_rules had 1,128,840 rows → row-level
        // emission produced 1.1M notices for one root cause. STM_002 already aggregates
        // the same FK violation per distinct stop_id; the FRL family does the same.
        // An empty or whitespace-only fare_id is FRL_010's finding (K2), not an undefined fare.
        if !rec.fare_id.trim().is_empty() && !map.fare_attrs.contains_key(rec.fare_id.as_str()) {
            frl001_bad
                .entry(rec.fare_id.as_str())
                .or_insert((rec.line, 0))
                .1 += 1;
        }

        // FRL_002: route_id reference (when present).
        if let Some(ref rid) = rec.route_id {
            if padded_routes.contains(rid.as_str()) {
                // The id this row's own notice would take: later ids stay the same.
                *ctr += 1;
                whitespace_suppressions.record("fare_rules.txt", "FRL_002");
            } else if !map.routes.contains_key(rid.as_str()) {
                let n002 = notice(
                    ctr,
                    "FRL_002",
                    EntityType::Fare,
                    Some(rec.fare_id.clone()),
                    Some(rid.clone()),
                    "fare_rules.txt",
                    Some(rec.line),
                    Some("route_id"),
                    Some(rid.clone()),
                    None,
                    format!("Route '{}' is not defined in routes.txt.", rid),
                    "Use a valid route_id.",
                );
                if whitespace_references.as_ref().is_some_and(|references| {
                    crate::k7_reporting::is_whitespace_derivative(&n002, references)
                }) {
                    whitespace_suppressions.record("fare_rules.txt", "FRL_002");
                    padded_routes.insert(rid.as_str());
                } else {
                    notices.push(n002);
                    fare_rule_context(notices.last_mut(), rec, records, map);
                }
            }
        }

        // FRL_003-005: zone_id references — one notice per DISTINCT (rule, zone_id).
        for (seen, opt_id) in
            seen_zones.iter_mut().zip([&rec.origin_id, &rec.destination_id, &rec.contains_id])
        {
            if let Some(zid) = opt_id.as_deref() {
                let missing =
                    seen.entry(zid).or_insert_with(|| (!map.zone_ids.contains(zid)).then_some((rec, 0)));
                if let Some((_, rows)) = missing {
                    *rows += 1;
                }
            }
        }

        // FRL_007: no discriminator (route/zone/contains) — applies to all trips.
        if !flat_fare && unconditional(rec) {
            notices.push(notice(
                ctr,
                "FRL_007",
                EntityType::Fare,
                Some(rec.fare_id.clone()),
                Some(rec.fare_id.clone()),
                "fare_rules.txt",
                Some(rec.line),
                // The condition is all FOUR discriminator fields being empty.
                Some("route_id|origin_id|destination_id|contains_id"),
                None,
                None,
                format!(
                    "Fare rule '{}' has route_id, origin_id, destination_id and contains_id all empty; this rule applies to every journey.",
                    rec.fare_id
                ),
                "Review fare rule logic; ensure the zone combination is consistent and non-contradictory.",
            ));
            fare_rule_context(notices.last_mut(), rec, records, map);
        }
    }

    // ── FRL_001/003/004/005: emit accumulated FK violations per DISTINCT ID ──
    // observed = RAW ID; repetition count = `details.affected_rows`; line = first occurrence.
    //
    // 🔴 Do NOT append a count to observed. K7 whitespace suppression treats observed as an ID;
    // FRL derivatives were never suppressed because `"ADR  (14 rows)"` was in no set
    // (17 September counterexample: 7 feeds, 20,452 Critical·Spec findings, 7 publication decisions).
    // Each aggregated finding names its first row; index rows by line once (large fare_rules
    // files have millions of rows), and only when there is something to name.
    let rule_by_line: HashMap<u64, &crate::k2::fare_rules::FareRuleRecord> =
        if frl001_bad.is_empty() {
            HashMap::new()
        } else {
            records.fare_rules.iter().map(|r| (r.line, r)).collect()
        };
    let with_rows = |mut n: Notice, rows: u64| {
        n.details
            .get_or_insert_with(Default::default)
            .insert("affected_rows".to_string(), rows.to_string());
        n
    };
    for (fare_id, (line, rows)) in &frl001_bad {
        let eid = Some((*fare_id).to_string());
        notices.push(with_rows(notice(
            ctr, "FRL_001", EntityType::Fare, eid.clone(), eid,
            "fare_rules.txt", Some(*line), Some("fare_id"),
            Some((*fare_id).to_string()), None,
            format!("Fare '{fare_id}' is not defined in fare_attributes.txt (used in {rows} fare_rules rows)."),
            "Use a valid fare_id.",
        ), *rows));
        if let Some(rec) = rule_by_line.get(line) {
            fare_rule_context(notices.last_mut(), rec, records, map);
        }
    }
    for (seen, (rule, field)) in seen_zones.iter().zip([
        ("FRL_003", "origin_id"),
        ("FRL_004", "destination_id"),
        ("FRL_005", "contains_id"),
    ]) {
        let mut missing: Vec<_> =
            seen.iter().filter_map(|(zid, bad)| bad.map(|(rec, rows)| (*zid, rec, rows))).collect();
        missing.sort_unstable_by_key(|&(zid, ..)| zid);
        for (zid, rec, rows) in missing {
            notices.push(with_rows(notice(
                ctr, rule, EntityType::Fare, Some(rec.fare_id.clone()), Some(rec.fare_id.clone()),
                "fare_rules.txt", Some(rec.line), Some(field),
                Some(zid.to_string()), None,
                format!("{field} '{zid}' is not a zone_id defined in stops.txt (used in {rows} fare_rules rows)."),
                "Use a valid zone_id.",
            ), rows));
            fare_rule_context(notices.last_mut(), rec, records, map);
        }
    }

    // FRL_008: the fare system is route-based, but some routes are out of scope. A rule without a
    // route_id applies to every route, so no route is out of scope beside one.
    if !records.fare_attributes.is_empty() && records.fare_rules.iter().all(|fr| fr.route_id.is_some()) {
        let routes_in_rules: HashSet<&str> = records
            .fare_rules
            .iter()
            .filter_map(|fr| fr.route_id.as_deref())
            .collect();
        if !routes_in_rules.is_empty() {
            let uncovered: Vec<&str> = records
                .routes
                .iter()
                .filter(|r| {
                    !r.route_id.is_empty() && !routes_in_rules.contains(r.route_id.as_str())
                })
                .map(|r| r.route_id.as_str())
                .collect();
            if !uncovered.is_empty() {
                notices.push(notice(
                    ctr,
                    "FRL_008",
                    EntityType::Feed,
                    None,
                    None,
                    "fare_rules.txt",
                    None,
                    Some("route_id"),
                    Some(uncovered.join(", ")),
                    None,
                    format!(
                        "fare_rules.txt has no fare rule for these routes: {}.",
                        uncovered.join(", ")
                    ),
                    "Add fare rules covering all routes or define a catch-all fare.",
                ));
            }
        }
    }

    // FRL_009: in an explicitly zone-paired route fare model, every ordered
    // origin/destination zone pair served by a route must have a fare rule.
    // This check deliberately stays conservative: catch-all fares, a single
    // fare_attributes record without fare_rules, route-uniform rules, missing
    // stop zones, and contains_id/partial-zone rules are not enumerable enough
    // to prove a missing pair without guessing.
    check_fare_origin_destination_coverage(records, map, notices, ctr);

    // FAR_010: multiple fare_id values for the same (route_id, origin_id, destination_id, contains_id) combination.
    {
        // Row conditions as numbers (0 = empty field): the four texts took 81 bytes per slot, 1 GB
        // on mdb-2595.
        let mut numbers: FxHashMap<&str, u32> = FxHashMap::default();
        let mut rule_key_to_fare: FxHashMap<[u32; 4], u32> = FxHashMap::default();
        // One feed summary. Its count, examples and agencies are collected here: a notice per row
        // reached 1.1 million on mdb-2837 and was then folded into one.
        let mut first: Option<usize> = None;
        let mut affected_rows = 0u64;
        let mut examples: BTreeSet<String> = BTreeSet::new();
        let mut agencies = gtfs_core::agency::AgencyDistribution::new();
        let resolver = std::cell::OnceCell::new();
        for (index, rec) in records.fare_rules.iter().enumerate() {
            if rec.fare_id.is_empty() {
                continue;
            }
            let key = [&rec.route_id, &rec.origin_id, &rec.destination_id, &rec.contains_id].map(|v| {
                let next = numbers.len() as u32 + 1;
                v.as_deref().map_or(0, |text| *numbers.entry(text).or_insert(next))
            });
            if let Some(&prev) = rule_key_to_fare.get(&key) {
                let prev_fare = records.fare_rules[prev as usize].fare_id.as_str();
                if prev_fare != rec.fare_id.as_str() {
                    affected_rows += 1;
                    let resolver =
                        resolver.get_or_init(|| crate::agency_attribution::AgencyResolver::new(records));
                    *agencies.entry(resolver.attribute_fare(&rec.fare_id)).or_default() += 1;
                    let example = format!("{} ↔ {prev_fare}", rec.fare_id);
                    if examples.len() < FAR010_EXAMPLES || examples.last().is_some_and(|l| example < *l) {
                        examples.insert(example);
                        if examples.len() > FAR010_EXAMPLES {
                            examples.pop_last();
                        }
                    }
                    if first.is_some() {
                        // The id the row's own notice would take: later ids stay the same.
                        *ctr += 1;
                        continue;
                    }
                    first = Some(notices.len());
                    // Count and message are written once all rows are read.
                    notices.push(notice(
                        ctr,
                        "FAR_010",
                        EntityType::Feed,
                        None,
                        None,
                        "fare_rules.txt",
                        None,
                        Some("fare_id"),
                        None,
                        None,
                        String::new(),
                        "Review fare rules to remove overlapping origin/destination/zone combinations.",
                    ));
                }
            } else {
                rule_key_to_fare.insert(key, index as u32);
            }
        }
        if let Some(summary) = first.map(|index| &mut notices[index]) {
            summary.agency_distribution = Some(Box::new(agencies));
            summary.observed_value = Some(affected_rows.to_string());
            summary.message = format!(
                "In fare_rules.txt, {affected_rows} rules define the same set of conditions in a way that conflicts with another fare."
            );
            let details = summary.details.get_or_insert_with(Default::default);
            details.insert("affected_rows".to_string(), affected_rows.to_string());
            details.insert(
                "example_fares".to_string(),
                examples.into_iter().collect::<Vec<_>>().join(", "),
            );
        }
    }
}

fn check_fare_origin_destination_coverage(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    if records.fare_attributes.is_empty()
        || records.fare_rules.is_empty()
        || records.routes.is_empty()
        || records.trips.is_empty()
    {
        return;
    }

    let valid_fare_ids: HashSet<&str> = records
        .fare_attributes
        .iter()
        .filter(|fare| {
            fare.price
                .is_some_and(|price| price.is_finite() && price >= 0.0)
                && crate::k2::common::iso4217_minor_unit(&fare.currency_type).is_some()
                && map.fare_attrs.contains_key(fare.fare_id.as_str())
        })
        .map(|fare| fare.fare_id.as_str())
        .collect();
    if valid_fare_ids.is_empty() {
        return;
    }
    let rules: Vec<&crate::k2::fare_rules::FareRuleRecord> = records
        .fare_rules
        .iter()
        .filter(|rule| valid_fare_ids.contains(rule.fare_id.as_str()))
        .collect();

    // A fare rule without any discriminator is a deliberate all-trips fare
    // (FRL_007 may still report its broad scope, but it covers the pairs).
    if rules.iter().any(|rule| {
        rule.route_id.is_none()
            && rule.origin_id.is_none()
            && rule.destination_id.is_none()
            && rule.contains_id.is_none()
    }) {
        return;
    }

    // GTFS v1 matching: an empty route/origin/destination field matches any
    // value. A pair is covered when some rule matches it on all three axes, so
    // lookups try the concrete value and the wildcard for each (8 probes).
    let coverage: FxHashSet<(Option<&str>, Option<&str>, Option<&str>)> = rules
        .iter()
        .filter(|rule| rule.contains_id.is_none())
        .map(|rule| {
            (
                rule.route_id.as_deref(),
                rule.origin_id.as_deref(),
                rule.destination_id.as_deref(),
            )
        })
        .collect();
    let covered = |route: &str, origin: &str, destination: &str| {
        [Some(route), None].into_iter().any(|r| {
            [Some(origin), None].into_iter().any(|o| {
                [Some(destination), None]
                    .into_iter()
                    .any(|d| coverage.contains(&(r, o, d)))
            })
        })
    };
    // contains_id needs the whole itinerary's zone set; this Schedule-v1 check
    // does not model it, so a route that any contains_id rule may apply to is
    // skipped rather than guessed.
    let contains_any_route = rules
        .iter()
        .any(|rule| rule.contains_id.is_some() && rule.route_id.is_none());
    let contains_routes: HashSet<&str> = rules
        .iter()
        .filter(|rule| rule.contains_id.is_some())
        .filter_map(|rule| rule.route_id.as_deref())
        .collect();
    if contains_any_route {
        return;
    }
    // Only a route whose applicable rules use origin/destination zones is a
    // zone-fare route. Route-uniform routes are already fully covered.
    let zoned_any_route = rules.iter().any(|rule| {
        rule.route_id.is_none() && (rule.origin_id.is_some() || rule.destination_id.is_some())
    });
    let zoned_routes: HashSet<&str> = rules
        .iter()
        .filter(|rule| rule.origin_id.is_some() || rule.destination_id.is_some())
        .filter_map(|rule| rule.route_id.as_deref())
        .collect();

    // Distinct stop sequences per route, as (stop index, restriction bits); bits come from
    // pickup_type/drop_off_type=1. Trips sharing one yield the same pairs, so zones and pairs are
    // worked out once per sequence, not once per trip.
    type StopSequences = FxHashSet<Box<[(u32, u8)]>>;
    let mut patterns: BTreeMap<&str, StopSequences> = BTreeMap::new();
    let mut sequence: Vec<(u32, u8)> = Vec::new();
    for trip in &records.trips {
        let route_id = records.trip_interns.route_id(trip);
        if !map.routes.contains_key(route_id)
            || contains_routes.contains(route_id)
            || !(zoned_any_route || zoned_routes.contains(route_id))
        {
            continue;
        }
        let Some(stops) = records.stop_times_index.sorted_stops(trip.trip_id.as_str()) else {
            continue;
        };
        sequence.clear();
        sequence.extend(
            stops
                .iter()
                .map(|st| (st.stop_idx, records.stop_times_index.boarding_restriction_of(st))),
        );
        let known = patterns.entry(route_id).or_default();
        if !known.contains(sequence.as_slice()) {
            known.insert(sequence.as_slice().into());
        }
    }

    // Zones by number; `None` = no zone. Flex rows (no stop_id) and unzoned stops cannot be priced
    // by zone; STP_033 owns the missing zone, so a route with one is not judged here.
    let mut zone_names: Vec<&str> = Vec::new();
    let mut zone_numbers: FxHashMap<&str, u32> = FxHashMap::default();
    let mut stop_zones: FxHashMap<u32, Option<u32>> = FxHashMap::default();
    let mut zone_of = |stop_idx: u32| -> Option<u32> {
        *stop_zones.entry(stop_idx).or_insert_with(|| {
            let &idx = map.stops.get(records.stop_times_index.stop_id_of_idx(stop_idx))?;
            let zone = row_field(&records.stops[idx].row, "zone_id");
            (!zone.is_empty()).then(|| {
                *zone_numbers.entry(zone).or_insert_with(|| {
                    zone_names.push(zone);
                    zone_names.len() as u32 - 1
                })
            })
        })
    };
    let mut served_by_route: Vec<(&str, FxHashSet<(u32, u32)>)> = Vec::new();
    'route: for (route_id, sequences) in &patterns {
        let mut zoned: FxHashSet<Vec<(u32, u8)>> = FxHashSet::default();
        let mut served: FxHashSet<(u32, u32)> = FxHashSet::default();
        // Zone → its first stop open for boarding on the trip.
        let mut boarded: FxHashMap<u32, (u32, bool)> = FxHashMap::default();
        for sequence in sequences {
            let mut zones = Vec::with_capacity(sequence.len());
            for &(stop_idx, bits) in sequence {
                let Some(zone) = zone_of(stop_idx) else {
                    continue 'route;
                };
                zones.push((zone, bits));
                // A journey inside one zone needs two stops: a loop back to the same stop is none.
                if bits & crate::k2::stop_times::NO_DROP_OFF == 0
                    && boarded.get(&zone).is_some_and(|&(first, more)| more || first != stop_idx)
                {
                    served.insert((zone, zone));
                }
                if bits & crate::k2::stop_times::NO_PICKUP == 0 {
                    let (first, more) = boarded.entry(zone).or_insert((stop_idx, false));
                    *more |= *first != stop_idx;
                }
            }
            boarded.clear();
            zoned.insert(zones);
        }
        // Zones open for boarding so far on the trip, each once, in order of appearance.
        let mut origins: Vec<u32> = Vec::new();
        // How many of `origins` a zone was already paired with as a destination.
        let mut paired: FxHashMap<u32, usize> = FxHashMap::default();
        for zones in &zoned {
            // A rider boards before alighting: only forward pairs along the trip are served, from
            // a stop open for pickup to a stop open for drop-off. Pairs inside a zone are above.
            origins.clear();
            paired.clear();
            for &(zone, bits) in zones {
                if bits & crate::k2::stop_times::NO_DROP_OFF == 0 {
                    let done = paired.entry(zone).or_insert(0);
                    let other = origins[*done..].iter().filter(|&&origin| origin != zone);
                    served.extend(other.map(|&origin| (origin, zone)));
                    *done = origins.len();
                }
                if bits & crate::k2::stop_times::NO_PICKUP == 0 && !origins.contains(&zone) {
                    origins.push(zone);
                }
            }
        }
        served_by_route.push((route_id, served));
    }

    /// Two platforms of one stop are at most this far apart (FRL_009).
    const SAME_PLACE_KM: f64 = 0.3;
    // Zones whose stops are all one place (one name, close together) → that place. Where every
    // platform is its own zone, a loop connects the two sides of one stop: that is no journey.
    let same_place = |a: &(&str, f64, f64), b: &(&str, f64, f64)| {
        a.0 == b.0 && crate::k5_derived::haversine_km(a.1, a.2, b.1, b.2) <= SAME_PLACE_KM
    };
    let mut places: FxHashMap<&str, Option<(&str, f64, f64)>> = FxHashMap::default();
    for stop in &records.stops {
        let zone = row_field(&stop.row, "zone_id");
        if zone_numbers.contains_key(zone) {
            let place = stop.stop_name.as_deref().zip(stop.stop_lat.zip(stop.stop_lon)).map(|(n, (lat, lon))| (n, lat, lon));
            places
                .entry(zone)
                .and_modify(|known| {
                    *known = known.filter(|k| place.as_ref().is_some_and(|p| same_place(k, p)));
                })
                .or_insert(place);
        }
    }
    let one_place = |a: &str, b: &str| match (places.get(a), places.get(b)) {
        (Some(Some(a)), Some(Some(b))) => same_place(a, b),
        _ => false,
    };

    let mut missing_pairs: BTreeSet<(&str, &str, &str)> = BTreeSet::new();
    for (route_id, served) in served_by_route {
        for (origin, destination) in served {
            let (origin, destination) = (zone_names[origin as usize], zone_names[destination as usize]);
            if !covered(route_id, origin, destination) && !one_place(origin, destination) {
                missing_pairs.insert((route_id, origin, destination));
            }
        }
    }

    if missing_pairs.is_empty() {
        return;
    }

    let examples: Vec<String> = missing_pairs
        .iter()
        .take(5)
        .map(|(route, origin, destination)| {
            format!("route_id={route}, origin_id={origin}, destination_id={destination}")
        })
        .collect();
    let examples = examples.join("; ");
    let mut finding = notice(
        ctr,
        "FRL_009",
        EntityType::Feed,
        None,
        None,
        "fare_rules.txt",
        None,
        Some("route_id|origin_id|destination_id"),
        Some(missing_pairs.len().to_string()),
        Some("0".to_string()),
        format!(
            "There is no fare rule for {} origin-destination zone pairs that trips really connect (examples: {examples}).",
            missing_pairs.len()
        ),
        "Add fare_rules.txt entries for every served origin/destination zone pair, or model the fare as a route-uniform or catch-all fare.",
    );
    let mut details = BTreeMap::from([
        ("missing_pairs".to_string(), missing_pairs.len().to_string()),
        ("example_pairs".to_string(), examples),
    ]);
    // Planner context: the same examples as separate route and zone values.
    for (i, (route, origin, destination)) in missing_pairs.iter().take(5).enumerate() {
        details.insert(format!("example_{i}_route_id"), route.to_string());
        details.insert(format!("example_{i}_origin_id"), origin.to_string());
        details.insert(format!("example_{i}_destination_id"), destination.to_string());
    }
    finding.details = Some(details.into());
    notices.push(finding);
}

// -- Fares v2 cross-reference

fn check_fares_v2(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    // FPD_004/005: fare_products foreign keys
    for rec in &records.fare_products {
        let first_notice = notices.len();
        if let Some(ref fmid) = rec.fare_media_id {
            if !map.fare_media_ids.contains_key(fmid.as_str()) {
                notices.push(notice(
                    ctr,
                    "FPD_004",
                    EntityType::Row,
                    Some(rec.fare_product_id.clone()),
                    Some(rec.fare_product_id.clone()),
                    "fare_products.txt",
                    Some(rec.line),
                    Some("fare_media_id"),
                    Some(fmid.clone()),
                    None,
                    format!("Fare media '{}' is not defined in fare_media.txt.", fmid),
                    "Use a valid fare_media_id.",
                ));
            }
        }
        if let Some(ref rcid) = rec.rider_category_id {
            if !map.rider_category_ids.contains(rcid.as_str()) {
                notices.push(notice(
                    ctr,
                    "FPD_005",
                    EntityType::Row,
                    Some(rec.fare_product_id.clone()),
                    Some(rec.fare_product_id.clone()),
                    "fare_products.txt",
                    Some(rec.line),
                    Some("rider_category_id"),
                    Some(rcid.clone()),
                    None,
                    format!(
                        "Rider category '{}' is not defined in rider_categories.txt.",
                        rcid
                    ),
                    "Use a valid rider_category_id.",
                ));
            }
        }
        crate::k2::common::add_row_fields(
            &rec.row,
            crate::k2::fare_products::FARE_PRODUCT_FIELDS,
            &mut notices[first_notice..],
        );
    }

    // RCT_006: if a fare_product has multiple eligible rider_category values, exactly one
    // must have is_default_fare_category=1. An empty rider_category_id means the product is
    // eligible for every defined category; do not add FPD_005's unknown explicit IDs to the set.
    {
        let rider_category_ids: HashSet<&str> = records
            .rider_categories
            .iter()
            .map(|rc| rc.rider_category_id.as_str())
            .filter(|id| !id.is_empty())
            .collect();
        let default_rcids: HashSet<&str> = records
            .rider_categories
            .iter()
            .filter(|rc| rc.is_default_fare_category == Some(1))
            .map(|rc| rc.rider_category_id.as_str())
            .collect();

        let mut fp_rows: HashMap<&str, Vec<u64>> = HashMap::new();
        let mut fp_eligible: HashMap<&str, HashSet<&str>> = HashMap::new();
        for fp in &records.fare_products {
            if fp.fare_product_id.is_empty() {
                continue;
            }
            fp_rows
                .entry(fp.fare_product_id.as_str())
                .or_default()
                .push(fp.line);
            let eligible = fp_eligible.entry(fp.fare_product_id.as_str()).or_default();
            match fp.rider_category_id.as_deref() {
                Some(rcid) if rider_category_ids.contains(rcid) => {
                    eligible.insert(rcid);
                }
                Some(_) => {} // FPD_005 reports the unknown explicit category.
                None => eligible.extend(rider_category_ids.iter().copied()),
            }
        }

        // Do not rely on HashMap order: both determinism and the example list depend on it.
        let mut violations: Vec<(&str, HashSet<&str>, usize)> = Vec::new();
        for (fpid, eligible) in fp_eligible {
            if eligible.len() <= 1 {
                continue;
            }
            let default_count = eligible.intersection(&default_rcids).count();
            if default_count == 1 {
                continue;
            }
            violations.push((fpid, eligible, default_count));
        }
        violations.sort_unstable_by(|a, b| a.0.cmp(b.0));

        // If the feed has NO default category, the root defect is UNIQUE (no row in
        // rider_categories.txt has is_default_fare_category=1), and per-product emission
        // repeats the same sentence N times — 9 times in mdb-13. "A default EXISTS but is
        // not in this product's eligible set" is product-specific and is not aggregated.
        if default_rcids.is_empty() && violations.len() > 1 {
            // Making one category the default is sufficient only if that category is in EVERY
            // affected product's eligible set; resolver candidates are the INTERSECTION of sets.
            // mdb-13: the intuitive `adult` leaves 4 findings unresolved; only {disabled, medicare,
            // senior} resolves them. Without this, the producer picks the wrong category and returns.
            let mut resolving: Option<HashSet<&str>> = None;
            for (_, eligible, _) in &violations {
                resolving = Some(match resolving {
                    None => eligible.clone(),
                    Some(acc) => acc.intersection(eligible).copied().collect(),
                });
            }
            let mut resolving: Vec<&str> = resolving.unwrap_or_default().into_iter().collect();
            resolving.sort_unstable();

            let n = violations.len();
            let message = if resolving.is_empty() {
                format!(
                    "No rider_category in the feed is the default: each of the {n} fare products must have exactly 1 default category. Making one category the default is not enough; the products' eligibility sets do not overlap."
                )
            } else {
                format!(
                    "No rider_category in the feed is the default: each of the {} fare products must have exactly 1 default category. Setting is_default_fare_category=1 on ONE of these categories resolves every finding: {}.",
                    n,
                    resolving.join(", ")
                )
            };
            let mut agg = notice(
                ctr, "RCT_006", EntityType::Feed,
                None, None,
                "rider_categories.txt", None, Some("is_default_fare_category"),
                Some(n.to_string()), None,
                message,
                "Ensure each fare_product has exactly one eligible rider_category with is_default_fare_category=1.",
            );
            let mut details: std::collections::BTreeMap<String, String> =
                std::collections::BTreeMap::new();
            details.insert("affected_products".to_string(), n.to_string());
            details.insert(
                "example_products".to_string(),
                violations
                    .iter()
                    .take(5)
                    .map(|v| v.0)
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            if !resolving.is_empty() {
                details.insert("resolving_categories".to_string(), resolving.join(", "));
            }
            agg.details = Some(details.into());
            notices.push(agg);
        } else {
            for (fpid, eligible, default_count) in violations {
                let lines = fp_rows
                    .get(fpid)
                    .expect("fare product rows are indexed together");
                let message = if default_count == 0 {
                    format!(
                        "Fare product '{}' has {} eligible rider categories but none is the default; there must be exactly 1.",
                        fpid, eligible.len()
                    )
                } else {
                    format!(
                        "Fare product '{}' is linked to {} default rider categories; there must be at most 1.",
                        fpid, default_count
                    )
                };
                notices.push(notice(
                    ctr, "RCT_006", EntityType::Row,
                    Some(fpid.to_string()), Some(fpid.to_string()),
                    "fare_products.txt", lines.first().copied(), None,
                    Some(default_count.to_string()), Some("1".to_string()),
                    message,
                    "Ensure each fare_product has exactly one eligible rider_category with is_default_fare_category=1.",
                ));
            }
        }
    }

    // FLG_001-006: fare_leg_rules cross-ref
    for rec in &records.fare_leg_rules {
        let first_notice = notices.len();
        // FLG_008: `fare_product_id` is EMPTY. The FK check below guards with `!is_empty()`
        // — correctly, because an empty value is not "not found". But that guard left the
        // empty case unowned: all seven FLG rules are FK or enum checks, and none measures
        // entity presence. The field is Required in the spec (#153, 16 corpus feeds).
        if rec.fare_product_id.trim().is_empty() {
            let eid = rec.leg_group_id.clone();
            notices.push(notice(
                ctr, "FLG_008", EntityType::Row, eid.clone(), eid.clone(),
                "fare_leg_rules.txt", Some(rec.line), Some("fare_product_id"),
                Some(String::new()), None,
                "fare_product_id is required.".to_string(),
                "Give every row in fare_leg_rules.txt a fare_product_id defined in fare_products.txt.",
            ));
        }
        if !rec.fare_product_id.is_empty()
            && !map
                .fare_product_ids
                .contains_key(rec.fare_product_id.as_str())
        {
            let eid = rec.leg_group_id.clone();
            notices.push(notice(
                ctr,
                "FLG_001",
                EntityType::Row,
                eid.clone(),
                eid.clone(),
                "fare_leg_rules.txt",
                Some(rec.line),
                Some("fare_product_id"),
                Some(rec.fare_product_id.clone()),
                None,
                format!(
                    "Fare product '{}' is not defined in fare_products.txt.",
                    rec.fare_product_id
                ),
                "Use a valid fare_product_id.",
            ));
        }
        if let Some(ref nid) = rec.network_id {
            if !map.network_ids.contains(nid.as_str()) {
                let eid = rec.leg_group_id.clone();
                notices.push(notice(
                    ctr, "FLG_002", EntityType::Row, eid.clone(), eid.clone(),
                    "fare_leg_rules.txt", Some(rec.line), Some("network_id"),
                    Some(nid.clone()), None,
                    format!("Network code '{}' is not defined in networks.txt/routes.txt/route_networks.txt.", nid),
                    "Use a valid network_id.",
                ));
            }
        }
        if let Some(ref aid) = rec.from_area_id {
            if !map.areas.contains_key(aid.as_str()) {
                let eid = rec.leg_group_id.clone();
                notices.push(notice(
                    ctr,
                    "FLG_003",
                    EntityType::Row,
                    eid.clone(),
                    eid.clone(),
                    "fare_leg_rules.txt",
                    Some(rec.line),
                    Some("from_area_id"),
                    Some(aid.clone()),
                    None,
                    format!("Area code '{}' is not defined in areas.txt.", aid),
                    "Use a valid from_area_id.",
                ));
            }
        }
        if let Some(ref aid) = rec.to_area_id {
            if !map.areas.contains_key(aid.as_str()) {
                let eid = rec.leg_group_id.clone();
                notices.push(notice(
                    ctr,
                    "FLG_004",
                    EntityType::Row,
                    eid.clone(),
                    eid.clone(),
                    "fare_leg_rules.txt",
                    Some(rec.line),
                    Some("to_area_id"),
                    Some(aid.clone()),
                    None,
                    format!("Area code '{}' is not defined in areas.txt.", aid),
                    "Use a valid to_area_id.",
                ));
            }
        }
        if let Some(ref tfid) = rec.from_timeframe_group_id {
            if !map.timeframe_group_ids.contains(tfid.as_str()) {
                let eid = rec.leg_group_id.clone();
                notices.push(notice(
                    ctr,
                    "FLG_005",
                    EntityType::Row,
                    eid.clone(),
                    eid.clone(),
                    "fare_leg_rules.txt",
                    Some(rec.line),
                    Some("from_timeframe_group_id"),
                    Some(tfid.clone()),
                    None,
                    format!("Timeframe '{}' is not defined in timeframes.txt.", tfid),
                    "Use a valid from_timeframe_group_id.",
                ));
            }
        }
        if let Some(ref tfid) = rec.to_timeframe_group_id {
            if !map.timeframe_group_ids.contains(tfid.as_str()) {
                let eid = rec.leg_group_id.clone();
                notices.push(notice(
                    ctr,
                    "FLG_006",
                    EntityType::Row,
                    eid.clone(),
                    eid.clone(),
                    "fare_leg_rules.txt",
                    Some(rec.line),
                    Some("to_timeframe_group_id"),
                    Some(tfid.clone()),
                    None,
                    format!("Timeframe '{}' is not defined in timeframes.txt.", tfid),
                    "Use a valid to_timeframe_group_id.",
                ));
            }
        }
        crate::k2::common::add_row_fields(
            &rec.row,
            crate::k2::fare_leg_rules::FARE_LEG_RULE_FIELDS,
            &mut notices[first_notice..],
        );
    }

    // FTR_002-004: fare_transfer_rules cross-ref
    for rec in &records.fare_transfer_rules {
        let first_notice = notices.len();
        if let Some(ref lgid) = rec.from_leg_group_id {
            if !map.leg_group_ids.contains(lgid.as_str()) {
                notices.push(notice(
                    ctr,
                    "FTR_002",
                    EntityType::Row,
                    Some(lgid.clone()),
                    Some(lgid.clone()),
                    "fare_transfer_rules.txt",
                    Some(rec.line),
                    Some("from_leg_group_id"),
                    Some(lgid.clone()),
                    None,
                    format!(
                        "Leg group '{}' is not defined in fare_leg_rules.txt.",
                        lgid
                    ),
                    "Use a valid from_leg_group_id.",
                ));
            }
        }
        if let Some(ref lgid) = rec.to_leg_group_id {
            if !map.leg_group_ids.contains(lgid.as_str()) {
                notices.push(notice(
                    ctr,
                    "FTR_003",
                    EntityType::Row,
                    Some(lgid.clone()),
                    Some(lgid.clone()),
                    "fare_transfer_rules.txt",
                    Some(rec.line),
                    Some("to_leg_group_id"),
                    Some(lgid.clone()),
                    None,
                    format!(
                        "Leg group '{}' is not defined in fare_leg_rules.txt.",
                        lgid
                    ),
                    "Use a valid to_leg_group_id.",
                ));
            }
        }
        if let Some(ref fpid) = rec.fare_product_id {
            if !map.fare_product_ids.contains_key(fpid.as_str()) {
                notices.push(notice(
                    ctr,
                    "FTR_004",
                    EntityType::Row,
                    rec.from_leg_group_id.clone(),
                    rec.from_leg_group_id.clone(),
                    "fare_transfer_rules.txt",
                    Some(rec.line),
                    Some("fare_product_id"),
                    Some(fpid.clone()),
                    None,
                    format!("Fare product '{}' is not defined in fare_products.txt.", fpid),
                    "Use a valid fare_product_id.",
                ));
            }
        }
        crate::k2::fare_transfer_rules::add_transfer_rule_context(
            &rec.row,
            &mut notices[first_notice..],
        );
    }

    // SAR_001-002: stop_areas cross-ref
    for rec in &records.stop_areas {
        let first_notice = notices.len();
        if !rec.area_id.is_empty() && !map.areas.contains_key(rec.area_id.as_str()) {
            notices.push(notice(
                ctr,
                "SAR_001",
                EntityType::Row,
                Some(rec.area_id.clone()),
                Some(rec.area_id.clone()),
                "stop_areas.txt",
                Some(rec.line),
                Some("area_id"),
                Some(rec.area_id.clone()),
                None,
                format!("Area code '{}' is not defined in areas.txt.", rec.area_id),
                "Use a valid area_id.",
            ));
        }
        if !rec.stop_id.is_empty() && !map.stops.contains_key(rec.stop_id.as_str()) {
            notices.push(notice(
                ctr,
                "SAR_002",
                EntityType::Row,
                Some(rec.stop_id.clone()),
                Some(rec.stop_id.clone()),
                "stop_areas.txt",
                Some(rec.line),
                Some("stop_id"),
                Some(rec.stop_id.clone()),
                None,
                format!("Stop '{}' is not defined in stops.txt.", rec.stop_id),
                "Use a valid stop_id.",
            ));
        }
        crate::k2::common::add_row_fields(
            &rec.row,
            crate::k2::stop_areas::STOP_AREA_FIELDS,
            &mut notices[first_notice..],
        );
    }

    // XFL_022-023: location_group_stops cross-ref (GTFS-Flex)
    for rec in &records.location_group_stops {
        if !rec.location_group_id.is_empty()
            && !map
                .location_group_ids
                .contains(rec.location_group_id.as_str())
        {
            notices.push(notice(
                ctr, "XFL_022", EntityType::Row,
                Some(rec.location_group_id.clone()), Some(rec.location_group_id.clone()),
                "location_group_stops.txt", Some(rec.line), Some("location_group_id"),
                Some(rec.location_group_id.clone()), None,
                format!("Location group '{}' is not defined in location_groups.txt.", rec.location_group_id),
                "Use a valid location_group_id or define the group in location_groups.txt.",
            ));
            // Planner context: the stop the row puts in the missing group.
            if !rec.stop_id.is_empty() {
                if let Some(last) = notices.last_mut() {
                    last.details
                        .get_or_insert_with(Default::default)
                        .insert("stop_id".to_string(), rec.stop_id.clone());
                }
            }
        }
        if !rec.stop_id.is_empty() && !map.stops.contains_key(rec.stop_id.as_str()) {
            notices.push(notice(
                ctr,
                "XFL_023",
                EntityType::Row,
                Some(rec.stop_id.clone()),
                Some(rec.stop_id.clone()),
                "location_group_stops.txt",
                Some(rec.line),
                Some("stop_id"),
                Some(rec.stop_id.clone()),
                None,
                format!("Stop '{}' is not defined in stops.txt.", rec.stop_id),
                "Use a valid stop_id.",
            ));
            // Planner context: the group the missing stop is listed in.
            if !rec.location_group_id.is_empty() {
                if let Some(last) = notices.last_mut() {
                    last.details.get_or_insert_with(Default::default).insert(
                        "location_group_id".to_string(),
                        rec.location_group_id.clone(),
                    );
                }
            }
        }
    }

    // TFR_002: timeframes.service_id cross-ref
    for rec in &records.timeframes {
        if !rec.service_id.is_empty() && !map.services.contains(rec.service_id.as_str()) {
            notices.push(notice(
                ctr,
                "TFR_002",
                EntityType::Row,
                Some(rec.timeframe_group_id.clone()),
                Some(rec.timeframe_group_id.clone()),
                "timeframes.txt",
                Some(rec.line),
                Some("service_id"),
                Some(rec.service_id.clone()),
                None,
                format!("Service calendar '{}' is not defined.", rec.service_id),
                "Use a valid service_id.",
            ));
            let at = notices.len() - 1;
            crate::k2::common::add_row_fields(
                &rec.row,
                crate::k2::timeframes::TIMEFRAME_FIELDS,
                &mut notices[at..],
            );
        }
    }
}

// ── LVL_004: unused level ─────────────────────────────────────────────────────

fn check_levels(
    records: &EntityRecords,
    _map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    let used_levels: HashSet<&str> = records
        .stops
        .iter()
        .filter_map(|s| s.level_id.as_deref())
        .collect();

    for rec in &records.levels {
        let first_notice = notices.len();
        if rec.level_id.is_empty() {
            continue;
        }
        if !used_levels.contains(rec.level_id.as_str()) {
            notices.push(notice(
                ctr,
                "LVL_004",
                EntityType::Level,
                Some(rec.level_id.clone()),
                Some(rec.level_id.clone()),
                "levels.txt",
                Some(rec.line),
                Some("level_id"),
                Some(rec.level_id.clone()),
                None,
                format!(
                    "level_id '{}' is not referenced by any stop.",
                    rec.level_id
                ),
                "Remove the unused level or assign it to a stop.",
            ));
        }
        crate::k2::common::add_row_fields(
            &rec.row,
            crate::k2::levels::LEVEL_FIELDS,
            &mut notices[first_notice..],
        );
    }
}

// ── TRN_005-006: translation cross-ref ────────────────────────────────────────

/// Translation tables with single-field primary keys not carried by `EntityMap` → ID set.
///
/// `attributions` is always included (behavior as of 2026-08-29). Tables added later
/// (`location_groups`, `booking_rules`, `areas`, `networks`, `fare_media`,
/// `rider_categories`, `notices`) are included only when at least one ID was read: an empty set for
/// a file with a missing or unreadable column would turn every translation into "record
/// not found" (TRN_004). Since 2026-09-19, `translations.txt::table_name` accepts the
/// official schema catalog, so these tables are translatable; without their IDs they would be silent.
fn translation_extra_record_ids(records: &EntityRecords) -> HashMap<&'static str, HashSet<&str>> {
    fn ids<'a>(it: impl Iterator<Item = &'a str>) -> HashSet<&'a str> {
        it.filter(|id| !id.is_empty()).collect()
    }
    let mut by_table = HashMap::new();
    by_table.insert(
        "attributions",
        ids(records.attributions.iter().filter_map(|a| a.attribution_id.as_deref())),
    );
    for (table, set) in [
        ("location_groups", ids(records.location_groups.iter().map(|r| r.location_group_id.as_str()))),
        ("booking_rules", ids(records.booking_rules.iter().map(|r| r.booking_rule_id.as_str()))),
        ("areas", ids(records.areas.iter().map(|r| r.area_id.as_str()))),
        ("networks", ids(records.networks.iter().map(|r| r.network_id.as_str()))),
        ("fare_media", ids(records.fare_media.iter().map(|r| r.fare_media_id.as_str()))),
        ("rider_categories", ids(records.rider_categories.iter().map(|r| r.rider_category_id.as_str()))),
        ("notices", ids(records.rider_notices.iter().map(|r| r.id("notice_id")))),
    ] {
        if !set.is_empty() {
            by_table.insert(table, set);
        }
    }
    by_table
}

/// Does a translation row's `record_id` exist in the source table?
///
/// `None` = the table's identity cannot be resolved at this stage, or its file was not read to the
/// end → no rule may claim a finding.
/// TRN_004 and XFL_014 had separate copies of this mapping; `attributions` was considered
/// "lookup not feasible" in both, so it was not checked even when `attribution_id` was available
/// (Katori feed, 2026-08-29). Consolidating the copy prevents the same drift from recurring.
/// JPN_019 uses a separate mapping: that block reads raw K2 records instead of `EntityMap`.
fn translation_record_exists(
    records: &EntityRecords,
    availability: &FileAvailability<'_>,
    map: &EntityMap,
    extra_ids: &HashMap<&'static str, HashSet<&str>>,
    table: &str,
    record_id: &str,
) -> Option<bool> {
    if !crate::recovery::table_fully_read(records, availability, table) {
        return None;
    }
    Some(match table {
        "agency" => map.agencies.contains_key(record_id),
        "stops" => map.stops.contains_key(record_id),
        "routes" => map.routes.contains_key(record_id),
        "trips" => map.trips.contains_key(record_id),
        "calendar" | "calendar_dates" => map.services.contains(record_id),
        "levels" => map.levels.contains_key(record_id),
        "pathways" => map.pathways.contains_key(record_id),
        "fare_attributes" => map.fare_attrs.contains_key(record_id),
        // feed_info/stop_times/shapes/frequencies/transfers/fare_rules/translations:
        // identity is either forbidden (feed_info → TRN_013) or cannot be resolved by one field.
        _ => return extra_ids.get(table).map(|ids| ids.contains(record_id)),
    })
}

/// `record_sub_id` must be one of the actual `stop_sequence` values in the trip identified by
/// `record_id`. `None` means the trip could not be found in the `stop_times` index, so TRN_010
/// cannot make a determination at this stage; this rule does not resolve the source identity.
fn stop_times_translation_sub_id_valid(
    records: &EntityRecords,
    translation: &crate::k2::translations::TranslationRecord,
) -> Option<bool> {
    let (Some(trip_id), Some(sub_id)) = (
        translation.record_id.as_deref(),
        translation.record_sub_id.as_deref(),
    ) else {
        return None;
    };
    let sequence = sub_id
        .parse::<u32>()
        .ok()
        .filter(|&value| value != u32::MAX);
    let rows = records.stop_times_index.sorted_stops(trip_id)?;
    Some(sequence.is_some_and(|value| {
        rows.binary_search_by_key(&value, |stop| stop.sequence)
            .is_ok()
    }))
}

fn check_translations(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    availability: &FileAvailability<'_>,
) {
    let feed_lang = records
        .feed_info
        .first()
        .map(|fi| fi.feed_lang.as_str())
        .unwrap_or("");
    // key → first translation value seen. If the same key appears again:
    //   same value    → TRN_005 (exact duplicate translation)
    //   different value → TRN_006 (conflicting translation; precedence is unclear)
    let mut seen: HashMap<String, String> = HashMap::new();
    let extra_ids = translation_extra_record_ids(records);
    // TRN_007 aggregation: translations in the same language as feed_lang (common GTFS-JP
    // tool behavior — translate every field to ja/ja-Hrkt/en and repeat the ja source exactly)
    // are aggregated into one feed-level summary instead of tens of thousands of row notices
    // (the STM_017/STP_022 precedent).
    let mut trn007_pending: Vec<Notice> = Vec::new();

    for rec in &records.translations {
        // TRN_010: when `record_sub_id` is populated, it must refer to an actual stop_sequence
        // in the trip identified by record_id. A missing sub-ID is reported by TRN_017 in K2;
        // field_value mode does not enter this branch.
        if rec.table_name == "stop_times"
            && stop_times_translation_sub_id_valid(records, rec) == Some(false)
        {
            notices.push(notice(
                ctr,
                "TRN_010",
                EntityType::Translation,
                rec.record_id.clone(),
                rec.record_id.clone(),
                "translations.txt",
                Some(rec.line),
                Some("record_sub_id"),
                rec.record_sub_id.clone(),
                Some("stop_sequence".to_string()),
                "record_sub_id is not a valid stop_sequence in the trip identified by record_id."
                    .to_string(),
                "Set record_sub_id to the stop_sequence value.",
            ));
        }

        // TRN_004: the record referenced by record_id was not found
        if let Some(ref rid) = rec.record_id {
            let table = rec.table_name.as_str();
            let exists =
                translation_record_exists(records, availability, map, &extra_ids, table, rid)
                    .unwrap_or(true);
            if !exists {
                notices.push(notice(
                    ctr,
                    "TRN_004",
                    EntityType::Translation,
                    // `entity_id` was left empty even though en/ja/fr message templates are
                    // filled with `{entity_id}` → the English text became "record_id '' not
                    // found.". The Turkish text came from the code's `format!`, so the defect
                    // appeared only in other languages. `scope_key` intentionally stays empty:
                    // the scope unit is the row, not record_id.
                    Some(rid.clone()),
                    None,
                    "translations.txt",
                    Some(rec.line),
                    Some("record_id"),
                    Some(rid.clone()),
                    None,
                    format!(
                        "record_id '{rid}' was not found in table table_name='{}'.",
                        rec.table_name
                    ),
                    "Use a record_id that exists in the referenced table.",
                ));
            }
        }

        // TRN_007: translation language equals feed_lang — unnecessary translation (aggregated at the end).
        if !feed_lang.is_empty() && rec.language == feed_lang {
            trn007_pending.push(notice(
                ctr,
                "TRN_007",
                EntityType::Translation,
                rec.record_id.clone(),
                rec.record_id.clone(),
                "translations.txt",
                Some(rec.line),
                Some("language"),
                Some(rec.language.clone()),
                Some(format!("≠ {feed_lang}")),
                format!(
                    "Translation language '{}' is the same as feed_lang '{}' — a translation into the original language is unnecessary.",
                    rec.language, feed_lang
                ),
                "Add translations only for languages other than feed_lang.",
            ));
        }

        // TRN_005/006 need a real translation identity. If a required header
        // is absent, K2 represents it as an empty/None value; indexing those
        // rows would turn every legacy-format row into a duplicate/conflict
        // against the same synthetic key. feed_info is the exception because
        // its table+field+language tuple is its complete identity.
        let has_translation_identity = !rec.table_name.is_empty()
            && !rec.field_name.is_empty()
            && !rec.language.is_empty()
            && (rec.table_name == "feed_info"
                || rec.record_id.is_some()
                || rec.field_value.is_some());
        if !has_translation_identity {
            continue;
        }

        // TRN_006: the table+field+language+record combination is unique.
        // The GTFS spec identifies a translation row by (record_id, record_sub_id) OR field_value;
        // field_value MUST be part of the key. Otherwise field_value-based translations (for
        // example, one row per stop_headsign value) leave record_id empty, collide on the key,
        // and produce a false TRN_006 for every different value.
        let key = format!(
            "{}|{}|{}|{}|{}|{}",
            rec.table_name,
            rec.field_name,
            rec.language,
            rec.record_id.as_deref().unwrap_or(""),
            rec.record_sub_id.as_deref().unwrap_or(""),
            rec.field_value.as_deref().unwrap_or(""),
        );
        match seen.get(&key) {
            None => {
                seen.insert(key, rec.translation.clone());
            }
            Some(prev) if *prev == rec.translation => {
                // TRN_005: same key + same translation value → exact duplicate row.
                notices.push(notice(
                    ctr,
                    "TRN_005",
                    EntityType::Translation,
                    None,
                    None,
                    "translations.txt",
                    Some(rec.line),
                    // The complete composite key identifying the duplicate.
                    Some("table_name|field_name|language|record_id|record_sub_id|field_value"),
                    Some(format!("{}/{}/{}", rec.table_name, rec.field_name, rec.language)),
                    None,
                    format!(
                        "For table_name='{}', field_name='{}', language='{}' the same translation value ('{}') repeats on several rows.",
                        rec.table_name, rec.field_name, rec.language, rec.translation
                    ),
                    "Use the ID of an existing record or remove the translation row.",
                ));
            }
            Some(_) => {
                // TRN_006: same key + different translation value → conflict.
                notices.push(notice(
                    ctr,
                    "TRN_006",
                    EntityType::Translation,
                    None,
                    None,
                    "translations.txt",
                    Some(rec.line),
                    // The complete composite key identifying the conflict (same as TRN_005).
                    Some("table_name|field_name|language|record_id|record_sub_id|field_value"),
                    Some(format!("{}/{}/{}", rec.table_name, rec.field_name, rec.language)),
                    None,
                    format!(
                        "The combination table_name='{}', field_name='{}', language='{}' repeats with different translation values; it is unclear which one applies.",
                        rec.table_name, rec.field_name, rec.language
                    ),
                    "Define only one translation per record for the same language.",
                ));
            }
        }
    }

    // TRN_007 decision: multiple rows in the same language (systemic) become one feed-level
    // summary; a single row remains row-scoped.
    if trn007_pending.len() > 1 {
        let n = trn007_pending.len();
        notices.push(notice(
            ctr,
            "TRN_007",
            EntityType::Feed,
            None,
            None,
            "translations.txt",
            None,
            Some("language"),
            Some(n.to_string()),
            Some(format!("≠ {feed_lang}")),
            format!("Across the feed, {n} translation rows are in the same language as feed_lang ('{feed_lang}') — a translation into the original language is unnecessary."),
            "Remove translation rows in the feed_lang language from translations.txt.",
        ));
    } else {
        notices.append(&mut trn007_pending);
    }
}

// ── ATR_009-012: attribution cross-ref ────────────────────────────────────────

/// record_id and field_value sets with a ja-Hrkt (かな) translation for a given (table, field)
/// in translations.txt. Shared by the JPN_001/008/009/010 kana checks.
/// Does a string contain Japanese characters (Hiragana/Katakana/Kanji) — char/scalar based (NOT bytes).
/// Used to exclude numeric codes (for example, "42") when JPN_008 falls back to route_short_name.
fn has_japanese(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c,
            '\u{3040}'..='\u{309F}'   // Hiragana
            | '\u{30A0}'..='\u{30FF}' // Katakana
            | '\u{FF66}'..='\u{FF9D}' // Half-width Katakana
            | '\u{4E00}'..='\u{9FFF}' // CJK Unified Ideographs (Kanji)
        )
    })
}

/// A `ja-Hrkt` value must contain an actual reading. Kanji identifies Japanese
/// source text, but does not by itself provide the Hiragana/Katakana reading.
/// At least one kana letter is required: the middle dot 「・」, the long vowel
/// mark 「ー」/「ｰ」, voicing marks and iteration marks are not a reading alone.
fn has_kana_reading(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c,
            '\u{3041}'..='\u{3096}'   // Hiragana letters
            | '\u{309F}'               // ゟ
            | '\u{30A1}'..='\u{30FA}' // Katakana letters
            | '\u{30FF}'               // ヿ
            | '\u{FF66}'..='\u{FF6F}' // Half-width ｦ and small letters
            | '\u{FF71}'..='\u{FF9D}' // Half-width letters (ｰ excluded)
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum JpTranslationLanguage {
    Japanese,
    Kana,
}

/// Index the two GTFS-JP translation languages once. This keeps every source
/// field check O(1), including stop_times' `(trip_id, stop_sequence)` identity.
struct JpTranslationCoverage<'a> {
    fields: HashSet<(&'a str, &'a str, JpTranslationLanguage)>,
    records: HashSet<(&'a str, &'a str, JpTranslationLanguage, &'a str)>,
    subrecords: HashSet<(&'a str, &'a str, JpTranslationLanguage, &'a str, &'a str)>,
    values: HashSet<(&'a str, &'a str, JpTranslationLanguage, &'a str)>,
}

impl<'a> JpTranslationCoverage<'a> {
    fn new(translations: &'a [crate::k2::translations::TranslationRecord]) -> Self {
        let mut coverage = Self {
            fields: HashSet::new(),
            records: HashSet::new(),
            subrecords: HashSet::new(),
            values: HashSet::new(),
        };
        for translation in translations {
            let language = if translation.language.eq_ignore_ascii_case("ja") {
                JpTranslationLanguage::Japanese
            } else if translation.language.eq_ignore_ascii_case("ja-Hrkt") {
                JpTranslationLanguage::Kana
            } else {
                continue;
            };
            let table = translation.table_name.as_str();
            let field = translation.field_name.as_str();
            coverage.fields.insert((table, field, language));
            if let Some(record_id) = translation.record_id.as_deref().filter(|id| !id.is_empty()) {
                coverage.records.insert((table, field, language, record_id));
                if let Some(sub_id) = translation
                    .record_sub_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                {
                    coverage
                        .subrecords
                        .insert((table, field, language, record_id, sub_id));
                }
            }
            if let Some(value) = translation
                .field_value
                .as_deref()
                .filter(|value| !value.is_empty())
            {
                coverage.values.insert((table, field, language, value));
            }
        }
        coverage
    }

    fn has(
        &self,
        table: &str,
        field: &str,
        language: JpTranslationLanguage,
        record_id: Option<&str>,
        record_sub_id: Option<&str>,
        value: &str,
    ) -> bool {
        let record_match = match (record_id, record_sub_id) {
            _ if table == "feed_info" => self.fields.contains(&(table, field, language)),
            (Some(record_id), Some(sub_id)) if table == "stop_times" => self
                .subrecords
                .contains(&(table, field, language, record_id, sub_id)),
            (Some(record_id), _) if table != "stop_times" => {
                self.records.contains(&(table, field, language, record_id))
            }
            _ => false,
        };
        record_match || self.values.contains(&(table, field, language, value))
    }
}

/// Borrow source values and retain only a count and five deterministic examples.
/// No full Notice is allocated until all matching missing rows are counted.
#[derive(Default)]
struct JpMissingReadings<'a> {
    groups: BTreeMap<(&'static str, &'static str, &'a str), JpMissingReading>,
}

#[derive(Default)]
struct JpMissingReading {
    count: u64,
    examples: BTreeMap<u64, String>,
    missing_kana: bool,
    missing_japanese: bool,
}

impl<'a> JpMissingReadings<'a> {
    #[allow(clippy::too_many_arguments)]
    fn record_missing(
        &mut self,
        table: &'static str,
        field: &'static str,
        record_id: Option<&str>,
        sub_id: Option<&str>,
        value: &'a str,
        line: u64,
        missing_kana: bool,
        missing_japanese: bool,
    ) {
        if !missing_kana && !missing_japanese {
            return;
        }
        let group = self.groups.entry((table, field, value)).or_default();
        group.count += 1;
        group.missing_kana |= missing_kana;
        group.missing_japanese |= missing_japanese;
        if group.examples.len() < 5
            || group
                .examples
                .last_key_value()
                .is_some_and(|(&last, _)| line < last)
        {
            let example = match (record_id, sub_id) {
                (Some(id), Some(seq)) => format!("trip_id={id},stop_sequence={seq} (line={line})"),
                (Some(id), None) => format!("record_id={id} (line={line})"),
                _ => format!("line={line}"),
            };
            group.examples.insert(line, example);
            if group.examples.len() > 5 {
                group.examples.pop_last();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_v4(
        &mut self,
        coverage: &JpTranslationCoverage<'_>,
        table: &'static str,
        field: &'static str,
        record_id: Option<&str>,
        sub_id: Option<&str>,
        value: &'a str,
        line: u64,
    ) {
        if !has_japanese(value)
            || coverage.has(
                table,
                field,
                JpTranslationLanguage::Kana,
                record_id,
                sub_id,
                value,
            )
        {
            return;
        }
        self.record_missing(table, field, record_id, sub_id, value, line, true, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn record_v3_pair(
        &mut self,
        coverage: &JpTranslationCoverage<'_>,
        table: &'static str,
        field: &'static str,
        record_id: Option<&str>,
        sub_id: Option<&str>,
        value: &'a str,
        line: u64,
    ) {
        if !has_japanese(value) {
            return;
        }
        let missing_kana = !coverage.has(
            table,
            field,
            JpTranslationLanguage::Kana,
            record_id,
            sub_id,
            value,
        );
        let missing_japanese = !coverage.has(
            table,
            field,
            JpTranslationLanguage::Japanese,
            record_id,
            sub_id,
            value,
        );
        self.record_missing(
            table,
            field,
            record_id,
            sub_id,
            value,
            line,
            missing_kana,
            missing_japanese,
        );
    }

    fn emit_v4(self, notices: &mut Vec<Notice>, ctr: &mut u32) {
        for ((table, field, source), group) in self.groups {
            let file = format!("{table}.txt");
            let first_line = group.examples.first_key_value().map(|(&line, _)| line);
            let examples = group.examples.into_values().collect::<Vec<_>>().join("; ");
            // The first affected line belongs to this source value, so Field
            // dedup keeps distinct values and fields without a new global key.
            let mut finding = notice(
                ctr, "JPN_029", EntityType::Feed, None, None,
                &file, first_line, Some(field),
                Some(source.to_string()), Some("ja-Hrkt".to_string()),
                format!("GTFS-JP V4: the recommended ja-Hrkt reading for {table}.{field} = '{source}' is missing — {} rows affected. Examples: {examples}.", group.count),
                "Add the recommended matching language=ja-Hrkt translation row.",
            );
            finding.details = Some(BTreeMap::from([
                ("message_variant".to_string(), "aggregate".to_string()),
                ("table_name".to_string(), table.to_string()),
                ("source_value".to_string(), source.to_string()),
                ("affected_records".to_string(), group.count.to_string()),
                ("example_record_ids".to_string(), examples),
            ]).into());
            notices.push(finding);
        }
    }

    fn emit_v3(self, notices: &mut Vec<Notice>, ctr: &mut u32) {
        for ((table, field, source), group) in self.groups {
            let file = format!("{table}.txt");
            let first_line = group.examples.first_key_value().map(|(&line, _)| line);
            let examples = group.examples.into_values().collect::<Vec<_>>().join("; ");
            let both = group.missing_kana && group.missing_japanese;
            let (rule_id, message_variant, missing_languages, message, remediation) = if both {
                (
                        "JPN_028",
                        "aggregate_both",
                        "ja-Hrkt,ja",
                        format!("GTFS-JP V3: the required ja-Hrkt and language=ja translations for {table}.{field} = '{source}' are missing — {} rows affected. Examples: {examples}.", group.count),
                        "Add the matching ja-Hrkt and language=ja translation rows.",
                    )
            } else if group.missing_kana {
                (
                        "JPN_028",
                        "aggregate",
                        "ja-Hrkt",
                        format!("GTFS-JP V3: the required ja-Hrkt translation for {table}.{field} = '{source}' is missing — {} rows affected. Examples: {examples}.", group.count),
                        "Add the matching language=ja-Hrkt translation row.",
                    )
            } else {
                (
                        "JPN_030",
                        "aggregate",
                        "ja",
                        format!("GTFS-JP V3: the required language=ja translation for {table}.{field} = '{source}' is missing — {} rows affected. Examples: {examples}.", group.count),
                        "Add the matching language=ja translation row.",
                    )
            };
            let mut finding = notice(
                ctr,
                rule_id,
                EntityType::Feed,
                None,
                None,
                &file,
                first_line,
                Some(field),
                Some(source.to_string()),
                Some(missing_languages.to_string()),
                message,
                remediation,
            );
            finding.details = Some(BTreeMap::from([
                ("message_variant".to_string(), message_variant.to_string()),
                ("table_name".to_string(), table.to_string()),
                ("source_value".to_string(), source.to_string()),
                ("affected_records".to_string(), group.count.to_string()),
                ("example_record_ids".to_string(), examples),
                (
                    "missing_languages".to_string(),
                    missing_languages.to_string(),
                ),
            ]).into());
            notices.push(finding);
        }
    }
}

/// Zone evidence is scoped through fares -> routes -> trips -> served stops.
/// Unknown references and ambiguous agency-wide fares cannot prove scope.
fn check_jp_fare_zones(
    records: &EntityRecords,
    map: &EntityMap,
    availability: &FileAvailability<'_>,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    if records.gtfs_jp_profile == GtfsJpProfile::Auto
        || !availability.all(&[
            "fare_attributes.txt",
            "fare_rules.txt",
            "routes.txt",
            "trips.txt",
            "stop_times.txt",
            "stops.txt",
            "agency.txt",
        ])
    {
        return;
    }
    let mut zoned_routes = HashSet::new();
    let mut uniform_routes = HashSet::new();
    let mut agency_zone_refs: HashMap<&str, HashSet<&str>> = HashMap::new();
    let sole_agency = (records.agencies.len() == 1)
        .then(|| records.agencies[0].agency_id.as_deref())
        .flatten();
    for rule in &records.fare_rules {
        let Some(fare) = map
            .fare_attrs
            .get(&rule.fare_id)
            .and_then(|&i| records.fare_attributes.get(i))
        else {
            continue;
        };
        if !fare
            .price
            .is_some_and(|price| price.is_finite() && price >= 0.0)
            || crate::k2::common::iso4217_minor_unit(&fare.currency_type).is_none()
        {
            continue;
        }
        let zone_refs = [&rule.origin_id, &rule.destination_id, &rule.contains_id];
        // Padded or unknown zone references are not reliable fare evidence.
        if zone_refs
            .iter()
            .filter_map(|id| id.as_deref())
            .any(|id| id.trim().is_empty() || id != id.trim() || !map.zone_ids.contains(id))
        {
            continue;
        }
        let zoned = zone_refs.iter().any(|id| id.is_some());
        if let Some(route_id) = &rule.route_id {
            let Some(route) = map.routes.get(route_id).map(|&i| &records.routes[i]) else {
                continue;
            };
            let agency = route.agency_id.as_deref().or(sole_agency);
            if fare
                .agency_id
                .as_deref()
                .is_some_and(|id| !map.agencies.contains_key(id) || Some(id) != agency)
            {
                continue;
            }
            if zoned {
                zoned_routes.insert(route_id.as_str());
            } else {
                uniform_routes.insert(route_id.as_str());
            }
        } else if zoned {
            if let Some(agency) = fare
                .agency_id
                .as_deref()
                .or(sole_agency)
                .filter(|id| map.agencies.contains_key(*id))
            {
                agency_zone_refs
                    .entry(agency)
                    .or_default()
                    .extend(zone_refs.iter().filter_map(|id| id.as_deref()));
            }
        }
    }
    for trip in &records.trips {
        let route_id = records.trip_interns.route_id(trip);
        let Some(route) = map
            .routes
            .get(route_id)
            .and_then(|&i| records.routes.get(i))
        else {
            continue;
        };
        let agency = route.agency_id.as_deref().or(sole_agency);
        // An explicit route-uniform fare is evidence against assuming that
        // an agency-wide zone fare makes this route distance-dependent. Without
        // an explicit route_id, require a served stop in a referenced zone too:
        // agency membership alone is not evidence of this fare's route scope.
        if uniform_routes.contains(route_id) || zoned_routes.contains(route_id) {
            continue;
        }
        let Some(zones) = agency.and_then(|id| agency_zone_refs.get(id)) else {
            continue;
        };
        if records
            .stop_times_index
            .trip_stop_set
            .get(trip.trip_id.as_str())
            .is_some_and(|stops| {
                stops.iter().any(|&idx| {
                    let stop_id = records.stop_times_index.stop_id_of_idx(idx);
                    map.stops.get(stop_id).is_some_and(|&i| {
                        zones.contains(row_field(&records.stops[i].row, "zone_id"))
                    })
                })
            })
        {
            zoned_routes.insert(route_id);
        }
    }
    if zoned_routes.is_empty() {
        return;
    }
    let mut missing: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for trip in &records.trips {
        let route_id = records.trip_interns.route_id(trip);
        if !zoned_routes.contains(route_id) {
            continue;
        }
        let Some(stops) = records
            .stop_times_index
            .trip_stop_set
            .get(trip.trip_id.as_str())
        else {
            continue;
        };
        for &stop_idx in stops {
            let stop_id = records.stop_times_index.stop_id_of_idx(stop_idx);
            let Some(stop) = map.stops.get(stop_id).and_then(|&i| records.stops.get(i)) else {
                continue;
            };
            let is_platform = stop.location_type == Some(0)
                || (stop.location_type.is_none()
                    && row_field(&stop.row, "location_type").is_empty());
            if !is_platform || !row_field(&stop.row, "zone_id").is_empty() {
                continue;
            }
            let routes = missing.entry(stop.stop_id.as_str()).or_default();
            routes.insert(route_id);
            if routes.len() > 5 {
                routes.pop_last();
            }
        }
    }
    for (stop_id, routes) in missing {
        let stop = &records.stops[map.stops[stop_id]];
        let route_examples = routes.into_iter().collect::<Vec<_>>().join(", ");
        let mut finding = notice(
            ctr, "JPN_031", EntityType::Stop,
            Some(stop_id.to_string()), Some(stop_id.to_string()),
            "stops.txt", Some(stop.line), Some("zone_id"), None, Some("zone_id".to_string()),
            format!("GTFS-JP: stop '{stop_id}' serves routes with zone-based fares ({route_examples}) but has no zone_id."),
            "Set this stop's zone_id consistently with the fare_rules zones for the affected routes.",
        );
        finding.details = Some(BTreeMap::from([(
            "example_route_ids".to_string(),
            route_examples,
        )]).into());
        notices.push(finding);
    }
}

#[allow(clippy::too_many_arguments)]
fn record_v3_translation_pair<'a>(
    coverage: &JpTranslationCoverage<'_>,
    missing: &mut JpMissingReadings<'a>,
    table: &'static str,
    field: &'static str,
    record_id: Option<&str>,
    record_sub_id: Option<&str>,
    source_value: &'a str,
    line: u64,
) {
    missing.record_v3_pair(
        coverage,
        table,
        field,
        record_id,
        record_sub_id,
        source_value,
        line,
    );
}

fn collect_kana<'a>(
    translations: &'a [crate::k2::translations::TranslationRecord],
    table: &str,
    field: &str,
) -> (HashSet<&'a str>, HashSet<&'a str>) {
    let mut recs: HashSet<&str> = HashSet::new();
    let mut vals: HashSet<&str> = HashSet::new();
    for t in translations {
        if t.table_name == table
            && t.field_name == field
            && t.language.eq_ignore_ascii_case("ja-Hrkt")
        {
            if let Some(rid) = t.record_id.as_deref() {
                recs.insert(rid);
            }
            if let Some(fv) = t.field_value.as_deref() {
                vals.insert(fv);
            }
        }
    }
    (recs, vals)
}

/// JPN_044: does feed_version contain a real calendar date? Accepts 20260401,
/// 2026-04-01, 2026/4/1, 2025年4月1日 (any separators, spaces included; MLIT's own
/// example is "2025 年 4 月 1 日改正ダイヤ"), and Japanese era dates 令和7年4月1日,
/// 令和元年, R7.4.1, 平成31年4月1日, H31.4.1. Full-width digits count as digits.
fn feed_version_has_date(version: &str) -> bool {
    let text: String = version
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            _ => c,
        })
        .collect::<String>()
        .replace("元年", "1年");
    let real = |y: u32, m: u32, d: u32| y >= 1990 && valid_gtfs_jp_date(&format!("{y:04}{m:02}{d:02}"));
    // Contiguous 8 digits.
    let contiguous = text
        .split(|c: char| !c.is_ascii_digit())
        .filter(|run| run.len() >= 8)
        .any(|run| {
            run.as_bytes().windows(8).any(|w| {
                let w = std::str::from_utf8(w).unwrap_or("");
                real(
                    w[0..4].parse().unwrap_or(0),
                    w[4..6].parse().unwrap_or(0),
                    w[6..8].parse().unwrap_or(0),
                )
            })
        });
    if contiguous {
        return true;
    }
    // Digit runs separated by anything: (year, month, day) or (era, year, month, day).
    let mut runs: Vec<(usize, &str)> = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_ascii_digit(), start) {
            (true, None) => start = Some(i),
            (false, Some(st)) => {
                runs.push((st, &text[st..i]));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(st) = start {
        runs.push((st, &text[st..]));
    }
    let short = |r: &str| (1..=2).contains(&r.len());
    // Between year, month and day only date separators may stand: "2026年10月版Ver1.1"
    // is a year and month followed by a version number, not a date.
    let date_sep = |from: usize, to: usize| {
        let sep = &text[from..to];
        !sep.is_empty()
            && sep.chars().all(|c| matches!(c, ' ' | '\u{3000}' | '-' | '/' | '.' | '_' | '年' | '月' | '－' | '／' | '．'))
    };
    runs.windows(3).any(|w| {
        if !date_sep(w[0].0 + w[0].1.len(), w[1].0) || !date_sep(w[1].0 + w[1].1.len(), w[2].0) {
            return false;
        }
        let (y, m, d) = (w[0].1, w[1].1, w[2].1);
        let (Ok(mo), Ok(da)) = (m.parse::<u32>(), d.parse::<u32>()) else {
            return false;
        };
        if !short(m) || !short(d) {
            return false;
        }
        if y.len() == 4 {
            return real(y.parse().unwrap_or(0), mo, da);
        }
        if !short(y) {
            return false;
        }
        let before = text[..w[0].0].trim_end();
        let base = if before.ends_with("令和") || before.ends_with('R') {
            2018
        } else if before.ends_with("平成") || before.ends_with('H') {
            1988
        } else {
            return false;
        };
        real(base + y.parse::<u32>().unwrap_or(0), mo, da)
    })
}

fn valid_gtfs_jp_date(raw: &str) -> bool {
    if raw.len() != 8 || !raw.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let year = match raw[0..4].parse::<u32>() {
        Ok(v) => v,
        Err(_) => return false,
    };
    let month = match raw[4..6].parse::<u32>() {
        Ok(v) => v,
        Err(_) => return false,
    };
    let day = match raw[6..8].parse::<u32>() {
        Ok(v) => v,
        Err(_) => return false,
    };
    crate::k2::common::is_valid_calendar_date(year, month, day)
}

/// V3 uses the operator's 13-digit Japanese Corporate Number as agency_id. An
/// optional underscore branch identifier is permitted, but MLIT does not define
/// its character grammar; validate only the mandatory numeric body and non-empty
/// suffix.
fn valid_v3_agency_id(raw: &str) -> bool {
    let (base, suffix) = raw
        .split_once('_')
        .map_or((raw, None), |(base, suffix)| (base, Some(suffix)));
    base.len() == 13
        && base.bytes().all(|byte| byte.is_ascii_digit())
        && suffix.is_none_or(|value| !value.is_empty())
}

/// 法人番号 check digit (National Tax Agency): the first digit equals
/// 9 - (Σ Pn×Qn mod 9), where Pn is the n-th digit of the 12-digit base counted
/// from the right and Qn is 1 for odd n, 2 for even n. Callers pass an id that
/// already satisfies `valid_v3_agency_id`.
fn corporate_number_check_digit_ok(raw: &str) -> bool {
    let base = raw.split_once('_').map_or(raw, |(base, _)| base).as_bytes();
    let sum: u32 = base[1..]
        .iter()
        .rev()
        .enumerate()
        .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 1 } else { 2 })
        .sum();
    u32::from(base[0] - b'0') == 9 - sum % 9
}

/// Enforces MLIT's reserved namespace rule for custom GTFS-JP files and fields.
///
/// This check consumes the independent JP detection gate but never contributes a
/// signal to it. Official GTFS-JP files and columns already known to the parser are
/// allowlisted; only unknown custom names are reported.
fn check_gtfs_jp_namespace(records: &EntityRecords, notices: &mut Vec<Notice>, ctr: &mut u32) {
    let (file_suffix, field_prefix) = match records.gtfs_jp_profile {
        // V3 forbids a custom file ending in `_jp` and a custom field beginning
        // with `jp_`.
        GtfsJpProfile::V3 => ("_jp", "jp_"),
        // V4 broadens both reserved forms. Official parser-known JP fields/files
        // remain exempt from this custom-name check.
        GtfsJpProfile::V4 => ("jp", "jp"),
        // Auto applies only the V3/V4 common subset. It must not infer a version.
        GtfsJpProfile::Auto => ("_jp", "jp_"),
    };

    let mut files: Vec<(&str, &Vec<String>)> = records
        .gtfs_jp_namespace_headers
        .iter()
        .map(|(name, headers)| (name.as_str(), headers))
        .collect();
    files.sort_unstable_by(|a, b| a.0.cmp(b.0));

    for (file_name, headers) in files {
        let stem = file_name.strip_suffix(".txt").unwrap_or(file_name);
        // `routes_jp.txt` was removed from the V3 standard, but it remains a
        // known official legacy file. Keep it allowlisted in every profile so
        // JPN_033 does not mislabel an old MLIT file as a custom collision.
        let is_official_jp_file = GTFS_JP_FILES.contains(&file_name);
        if !is_official_jp_file && stem.ends_with(file_suffix) {
            notices.push(notice(
                ctr,
                "JPN_033",
                EntityType::File,
                Some(file_name.to_string()),
                None,
                file_name,
                Some(1),
                None,
                Some(file_name.to_string()),
                Some(format!("custom file name must not end with '{file_suffix}'")),
                format!("GTFS-JP reserved namespace: custom file '{file_name}' uses the reserved suffix.",),
                "Rename the custom file so it does not use the GTFS-JP reserved suffix.",
            ));
        }

        let known_columns = crate::k1_parse::known_columns_for_file(file_name);
        for header in headers {
            if !header.starts_with(field_prefix) || known_columns.contains(&header.as_str()) {
                continue;
            }
            notices.push(notice(
                ctr,
                "JPN_033",
                EntityType::File,
                Some(file_name.to_string()),
                None,
                file_name,
                Some(1),
                Some(header),
                Some(header.clone()),
                Some(format!("custom field must not start with '{field_prefix}'")),
                format!("GTFS-JP reserved namespace: custom field '{header}' in '{file_name}' is reserved.",),
                "Rename the custom field so it does not use the GTFS-JP reserved prefix.",
            ));
        }
    }
}

// ── JPN_001: GTFS-JP stop name is missing a kana (ja-Hrkt) reading ─────────────
// GTFS-JP REQUIRES a かな reading for stop_name (translations, language=ja-Hrkt)
// for announcements and search. Run only on feeds carrying a shared GTFS-JP signal:
// valid language/translation signals, agency_lang=ja + Asia/Tokyo, kana text, or a *_jp file.
// A stop is considered to have kana iff translations contains a matching row with
// (table=stops, field=stop_name, language=ja-Hrkt) and record_id=stop_id OR field_value=stop_name.
fn check_gtfs_jp(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    availability: &FileAvailability<'_>,
) {
    let first_jp_notice = notices.len();
    let ti_jpn = &records.trip_interns;
    // In the real pipeline, K1 inventory carries empty/malformed files as physical presence.
    // For direct K4 calls, existing typed records and the pattern marker provide the fallback
    // needed to support synthetic records created by complete().
    let has_jp_file = records.has_gtfs_jp_file
        || if availability.has_inventory() {
            GTFS_JP_FILES.iter().any(|name| availability.present(name))
        } else {
            !records.agency_jp.is_empty()
                || !records.office_jp.is_empty()
                || !records.routes_jp.is_empty()
                || !records.pattern_jp.is_empty()
                || records.has_pattern_jp_file
        };
    let has_pattern_jp_file = records.has_pattern_jp_file
        || if availability.has_inventory() {
            availability.present("pattern_jp.txt")
        } else {
            false
        };
    let is_gtfs_jp = records.is_gtfs_jp.unwrap_or_else(|| {
        // Compatibility path for direct/synthetic K4 callers that predate the
        // K2 signal field. The real K1→K2→K4 pipeline always carries Some(...).
        detect_gtfs_jp(records, has_jp_file)
    });
    let jp_validation_enabled = records.gtfs_jp_profile.jp_validation_enabled(is_gtfs_jp);
    // This function owns all JPN_* emission. A selected V3/V4 profile chooses
    // the rules only after the feed has been detected as GTFS-JP.
    if !jp_validation_enabled {
        return;
    }
    // Namespace findings use only the independent JP detection signal above;
    // JPN_033 itself is never a detection input.
    check_gtfs_jp_namespace(records, notices, ctr);
    check_jp_quality_hints(records, notices, ctr);
    let flex_files: Vec<&str> = [
        ("locations.geojson", false),
        ("location_groups.txt", !records.location_groups.is_empty()),
        ("location_group_stops.txt", !records.location_group_stops.is_empty()),
        ("booking_rules.txt", !records.booking_rules.is_empty()),
    ]
    .into_iter()
    .filter(|(name, typed)| {
        if availability.has_inventory() {
            availability.present(name)
        } else {
            *typed
        }
    })
    .map(|(name, _)| name)
    .collect();
    check_jp_profile_hints(records, notices, ctr, &flex_files);
    let kana_requirement = match records.gtfs_jp_profile {
        GtfsJpProfile::V3 => "required",
        GtfsJpProfile::V4 => "recommended",
        GtfsJpProfile::Auto => "expected",
    };
    // GTFS-JP v4 keeps the Japanese translation and core GTFS checks, but
    // moves agency_jp/office_jp/pattern_jp out of the main standard. The
    // profile is explicit; Auto preserves the pre-v4 behavior.
    let legacy_v3_extensions = !matches!(records.gtfs_jp_profile, GtfsJpProfile::V4);
    if jp_validation_enabled {
        let mut kana_records: HashSet<&str> = HashSet::new();
        let mut kana_values: HashSet<&str> = HashSet::new();
        for t in &records.translations {
            if t.table_name == "stops"
                && t.field_name == "stop_name"
                && t.language.eq_ignore_ascii_case("ja-Hrkt")
            {
                if let Some(rid) = t.record_id.as_deref() {
                    kana_records.insert(rid);
                }
                if let Some(fv) = t.field_value.as_deref() {
                    kana_values.insert(fv);
                }
            }
        }

        for stop in &records.stops {
            // Stops and stations; entrances/nodes/boarding areas remain out of scope.
            let location_type_in_scope = match stop
                .row
                .get("location_type")
                .map(str::trim)
            {
                None | Some("") => true,
                Some(raw) => raw
                    .parse::<u32>()
                    .is_ok_and(|location_type| matches!(location_type, 0 | 1)),
            };
            if !location_type_in_scope {
                continue;
            }
            let name = match stop.stop_name.as_deref() {
                Some(n) if has_japanese(n) => n,
                _ => continue,
            };
            if kana_records.contains(stop.stop_id.as_str()) || kana_values.contains(name) {
                continue;
            }
            notices.push(notice(
                ctr,
                "JPN_001",
                EntityType::Stop,
                Some(stop.stop_id.clone()),
                Some(stop.stop_id.clone()),
                // The file/line PAIR must identify the source: `line` is the line of the
                // record that owns the missing value (stops.txt here), not `translations.txt`.
                // If they are mixed up, anyone verifying the finding looks at the wrong file
                // and line (observed for JPN_008 in the Katori feed, 2026-08-29). The remedy
                // already says where to add the translation.
                "stops.txt",
                Some(stop.line),
                Some("stop_name"),
                None,
                Some("ja-Hrkt".to_string()),
                format!("Stop '{}': the kana (ja-Hrkt) reading of its name ('{}') is missing — required in GTFS-JP.",
                    stop.stop_id, name),
                "Add a language=ja-Hrkt (kana) translation for this stop in translations.txt.",
            ));
        }

        // ── JPN_008: route name kana (ja-Hrkt) — GTFS-JP _name fields are required ──
        // Both Japanese names are independently translatable fields.
        let (krl_rec, krl_val) = collect_kana(&records.translations, "routes", "route_long_name");
        let (krs_rec, krs_val) = collect_kana(&records.translations, "routes", "route_short_name");
        // One finding per (field, distinct value): a single value-based translation
        // row covers every route that carries it (2026-12-06).
        let mut route_groups: BTreeMap<(&str, &str), (u64, &str, Vec<String>)> = BTreeMap::new();
        for route in &records.routes {
            for (field, name, kr_rec, kr_val) in [
                (
                    "route_long_name",
                    route.route_long_name.as_deref(),
                    &krl_rec,
                    &krl_val,
                ),
                (
                    "route_short_name",
                    route.route_short_name.as_deref(),
                    &krs_rec,
                    &krs_val,
                ),
            ] {
                let Some(name) = name.filter(|name| has_japanese(name)) else {
                    continue;
                };
                if kr_rec.contains(route.route_id.as_str()) || kr_val.contains(name) {
                    continue;
                }
                let g = route_groups
                    .entry((field, name))
                    .or_insert((route.line, route.route_id.as_str(), Vec::new()));
                if g.2.len() < 5 {
                    g.2.push(route.route_id.clone());
                } else {
                    g.2.push(String::new());
                }
            }
        }
        for ((field, name), (line, first_id, ids)) in route_groups {
            let count = ids.len();
            let examples = ids.iter().filter(|i| !i.is_empty()).cloned().collect::<Vec<_>>().join(", ");
            let mut finding = notice(
                ctr, "JPN_008", EntityType::Route,
                Some(first_id.to_string()), Some(first_id.to_string()),
                "routes.txt", Some(line), Some(field),
                Some(name.to_string()), Some("ja-Hrkt".to_string()),
                format!("Route '{first_id}': the kana (ja-Hrkt) reading of its {field} value ('{name}') is missing — {kana_requirement} in the selected GTFS-JP profile. Routes with this value: {count}."),
                "Add a language=ja-Hrkt translation of this route name field (route_long_name or route_short_name) in translations.txt; one row with field_value covers every route with this value.",
            );
            finding.details = Some(BTreeMap::from([
                ("source_value".to_string(), name.to_string()),
                ("affected_records".to_string(), count.to_string()),
                ("example_record_ids".to_string(), examples),
            ]).into());
            notices.push(finding);
        }

        // ── JPN_009: trip_headsign kana (ja-Hrkt) — GTFS-JP _headsign fields are required ──
        let (kt_rec, kt_val) = collect_kana(&records.translations, "trips", "trip_headsign");
        // One finding per distinct headsign, like JPN_029: a value-based translation
        // row covers every trip with that headsign (2026-12-06).
        let mut trip_groups: BTreeMap<&str, (u64, String, u64, Vec<String>)> = BTreeMap::new();
        for trip in &records.trips {
            let hs = match ti_jpn.headsign(trip) {
                Some(h) if has_japanese(h) => h,
                _ => continue,
            };
            if kt_rec.contains(trip.trip_id.as_str()) || kt_val.contains(hs) {
                continue;
            }
            let g = trip_groups
                .entry(hs)
                .or_insert_with(|| (trip.line, trip.trip_id.to_string(), 0, Vec::new()));
            g.2 += 1;
            if g.3.len() < 5 {
                g.3.push(trip.trip_id.to_string());
            }
        }
        for (hs, (line, first_id, count, ids)) in trip_groups {
            let mut finding = notice(
                ctr, "JPN_009", EntityType::Trip,
                Some(first_id.clone()), Some(first_id.clone()),
                "trips.txt", Some(line), Some("trip_headsign"),
                Some(hs.to_string()), Some("ja-Hrkt".to_string()),
                format!("Trip '{first_id}': the kana (ja-Hrkt) reading of its trip_headsign ('{hs}') is missing — {kana_requirement} in the selected GTFS-JP profile. Trips with this headsign: {count}."),
                "Add a language=ja-Hrkt translation of trip_headsign in translations.txt; one row with field_value covers every trip with this headsign.",
            );
            finding.details = Some(BTreeMap::from([
                ("source_value".to_string(), hs.to_string()),
                ("affected_records".to_string(), count.to_string()),
                ("example_record_ids".to_string(), ids.join(", ")),
            ]).into());
            notices.push(finding);
        }

        // ── JPN_010: agency_name kana (ja-Hrkt) — GTFS-JP _name fields are required ──
        let (ka_rec, ka_val) = collect_kana(&records.translations, "agency", "agency_name");
        for ag in &records.agencies {
            if !has_japanese(&ag.agency_name) {
                continue;
            }
            let aid = ag.agency_id.as_deref().unwrap_or("");
            if (!aid.is_empty() && ka_rec.contains(aid)) || ka_val.contains(ag.agency_name.as_str())
            {
                continue;
            }
            let eid = ag
                .agency_id
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| ag.agency_name.clone());
            notices.push(notice(
                ctr, "JPN_010", EntityType::Agency,
                Some(eid.clone()), Some(eid),
                "agency.txt", Some(ag.line), Some("agency_name"),
                None, Some("ja-Hrkt".to_string()),
                format!("The kana (ja-Hrkt) reading of the name of agency '{}' is missing — {kana_requirement} in the selected GTFS-JP profile.", ag.agency_name),
                "Add a language=ja-Hrkt translation of agency_name for this agency in translations.txt.",
            ));
        }
    }

    if legacy_v3_extensions {
        // ── JPN_002: trips.jp_office_id → office_jp.office_id ──
        // Gate: office_jp.txt exists (a GTFS-JP structural signal). Skip empty/missing jp_office_id;
        // report only populated references that are undefined in office_jp.
        if !records.office_jp.is_empty() {
            let office_ids: HashSet<&str> = records
                .office_jp
                .iter()
                .map(|o| o.office_id.as_str())
                .filter(|id| !id.is_empty())
                .collect();
            for trip in &records.trips {
                let oid = match ti_jpn.jp_office_id(trip) {
                    Some(o) if !o.is_empty() => o,
                    _ => continue,
                };
                if !office_ids.contains(oid) {
                    notices.push(notice(
                    ctr,
                    "JPN_002",
                    EntityType::Trip,
                    Some(trip.trip_id.to_string()),
                    Some(trip.trip_id.to_string()),
                    "trips.txt",
                    Some(trip.line),
                    Some("jp_office_id"),
                    Some(oid.to_string()),
                    None,
                    format!("Trip '{}' has a jp_office_id ('{}') that is not defined in office_jp.txt.",
                        trip.trip_id, oid),
                    "Point jp_office_id at an office_id defined in office_jp.txt.",
                ));
                }
            }
            // JPN_002 (extension): routes.jp_office_id → office_jp.office_id.
            // The official GTFS-JP spec defines jp_office_id in routes.txt (Tokyo put it in
            // trips.txt); check both locations for version tolerance.
            for route in &records.routes {
                let oid = match route.jp_office_id.as_deref() {
                    Some(o) if !o.is_empty() => o,
                    _ => continue,
                };
                if !office_ids.contains(oid) {
                    notices.push(notice(
                    ctr,
                    "JPN_002",
                    EntityType::Route,
                    Some(route.route_id.clone()),
                    Some(route.route_id.clone()),
                    "routes.txt",
                    Some(route.line),
                    Some("jp_office_id"),
                    Some(oid.to_string()),
                    None,
                    format!("Route '{}' has a jp_office_id ('{}') that is not defined in office_jp.txt.",
                        route.route_id, oid),
                    "Point jp_office_id at an office_id defined in office_jp.txt.",
                ));
                }
            }
        }

        // ── JPN_003: agency_jp.agency_id → agency.agency_id ──
        // Gate: agency_jp.txt exists. Skip empty agency_id (a separate required-field violation).
        if !records.agency_jp.is_empty() {
            let agency_ids: HashSet<&str> = records
                .agencies
                .iter()
                .filter_map(|a| a.agency_id.as_deref())
                .filter(|id| !id.is_empty())
                .collect();
            for aj in &records.agency_jp {
                let aid = match aj.agency_id.as_deref() {
                    Some(a) if !a.is_empty() => a,
                    _ => continue,
                };
                if !agency_ids.contains(aid) {
                    notices.push(notice(
                    ctr,
                    "JPN_003",
                    EntityType::Agency,
                    Some(aid.to_string()),
                    Some(aid.to_string()),
                    "agency_jp.txt",
                    Some(aj.line),
                    Some("agency_id"),
                    Some(aid.to_string()),
                    None,
                    format!("The agency_id ('{}') in agency_jp.txt is not defined in agency.txt.", aid),
                    "Point the agency_jp.txt agency_id at an agency_id defined in agency.txt.",
                ));
                }
            }
        }
    }

    // ── JPN_004: translations.txt is required in a GTFS-JP feed ──
    // The GTFS-JP profile requires translations.txt (especially for stop_name kana/ja-Hrkt
    // readings). Gate: detect_gtfs_jp() found a GTFS-JP signal BUT translations is absent.
    // has_kana already means translations is populated → it cannot conflict with this rule.
    if jp_validation_enabled && records.translations.is_empty() {
        notices.push(notice(
            ctr,
            "JPN_004",
            EntityType::Feed,
            None,
            None,
            "translations.txt",
            None,
            Some("translations"),
            None,
            None,
            "translations.txt is missing — GTFS-JP requires it, especially for stop_name kana (ja-Hrkt) readings.".to_string(),
            "Add translations.txt with at least language=ja-Hrkt (kana) readings for stop_name.",
        ));
    }

    // ── JPN_011: agency_id is always required in GTFS-JP (even with one agency) ──
    // Standard GTFS treats agency_id as optional for a single agency; AGN_011 fires only for
    // MULTIPLE agencies (at route level), leaving a missing ID in a single-agency JP feed unseen.
    if jp_validation_enabled {
        let missing = records
            .agencies
            .iter()
            .filter(|a| a.agency_id.as_deref().is_none_or(|id| id.trim().is_empty()))
            .count();
        if missing > 0 {
            notices.push(notice(
                ctr,
                "JPN_011",
                EntityType::Feed,
                None,
                None,
                "agency.txt",
                None,
                Some("agency_id"),
                Some(format!("{missing}")),
                Some("non-empty".to_string()),
                format!("GTFS-JP: agency_id is missing on {missing} agencies — agency_id is required in the JP profile even with a single agency."),
                "Enter a unique agency_id on every row of agency.txt.",
            ));
        }
        let missing_routes = records
            .routes
            .iter()
            .filter(|route| {
                route
                    .agency_id
                    .as_deref()
                    .is_none_or(|id| id.trim().is_empty())
            })
            .count();
        if missing_routes > 0 {
            notices.push(notice(
                ctr,
                "JPN_011",
                EntityType::Feed,
                None,
                None,
                "routes.txt",
                None,
                Some("agency_id"),
                Some(missing_routes.to_string()),
                Some("non-empty".to_string()),
                format!(
                    "GTFS-JP: agency_id is missing on {missing_routes} routes; routes.agency_id is required in the JP profile."
                ),
                "Enter an agency_id defined in agency.txt on every route in routes.txt.",
            ));
        }

        // ── JPN_032: GTFS-JP V3 agency_id corporate number (法人番号) format ───
        // V3 requires the operator's 13-digit Corporate Number. A branch
        // identifier may follow an underscore; its grammar is intentionally not
        // invented here because MLIT does not specify one.
        if matches!(records.gtfs_jp_profile, GtfsJpProfile::V3) {
            for agency in &records.agencies {
                let Some(agency_id) = agency.agency_id.as_deref() else {
                    continue; // JPN_011 owns missing IDs.
                };
                if agency_id.trim().is_empty() {
                    continue;
                }
                let format_ok = valid_v3_agency_id(agency_id);
                if format_ok && corporate_number_check_digit_ok(agency_id) {
                    continue;
                }
                let entity_id = Some(
                    agency
                        .agency_id
                        .clone()
                        .unwrap_or_else(|| agency.agency_name.clone()),
                );
                let mut finding = notice(
                    ctr,
                    "JPN_032",
                    EntityType::Agency,
                    entity_id.clone(),
                    entity_id,
                    "agency.txt",
                    Some(agency.line),
                    Some("agency_id"),
                    Some(agency_id.to_string()),
                    Some(if format_ok {
                        "13-digit 法人番号 with a valid check digit".to_string()
                    } else {
                        "13 ASCII digits, optionally followed by '_' and a non-empty branch id".to_string()
                    }),
                    if format_ok {
                        format!("In GTFS-JP V3 agency_id must be a 法人番号: the check digit of '{agency_id}' is wrong.")
                    } else {
                        format!("In GTFS-JP V3 agency_id must be in 法人番号 form: '{agency_id}' does not meet the 13-digit ASCII body.")
                    },
                    if format_ok {
                        "Check the 法人番号 against the National Tax Agency register; one digit is mistyped."
                    } else {
                        "Use 13 ASCII digits for agency_id; append an underscore and non-empty branch id only when needed."
                    },
                );
                if format_ok {
                    finding.details = Some(
                        BTreeMap::from([(
                            "message_variant".to_string(),
                            "check_digit".to_string(),
                        )])
                        .into(),
                    );
                }
                notices.push(finding);
            }
        }
    }

    // ── JPN_038: 法人番号 check digit outside V3 ──────────────────────────────
    // V4 only recommends the 法人番号 and allows any agency_id, so JPN_032 is silent there.
    // A 13-digit id is still almost certainly meant as one; a wrong check digit means a
    // mistyped digit. Quality hint, never a conformance finding.
    if !matches!(records.gtfs_jp_profile, GtfsJpProfile::V3) {
        for agency in &records.agencies {
            let Some(agency_id) = agency.agency_id.as_deref() else {
                continue;
            };
            if !valid_v3_agency_id(agency_id) || corporate_number_check_digit_ok(agency_id) {
                continue;
            }
            notices.push(notice(
                ctr,
                "JPN_038",
                EntityType::Agency,
                Some(agency_id.to_string()),
                Some(agency_id.to_string()),
                "agency.txt",
                Some(agency.line),
                Some("agency_id"),
                Some(agency_id.to_string()),
                Some("13-digit 法人番号 with a valid check digit".to_string()),
                format!("agency_id '{agency_id}' looks like a 法人番号 but its check digit is wrong."),
                "Check the 法人番号 against the National Tax Agency register; one digit is mistyped.",
            ));
        }
    }

    // ── JPN_022: GTFS-JP v4 core-field requirement ───────────────────────────
    // V4 explicitly requires some fields that were fixed/optional in v3. Format and semantic
    // checks for populated values remain with the general GTFS rules; this rule exposes only
    // missing/empty values when the selected profile is V4.
    if jp_validation_enabled && matches!(records.gtfs_jp_profile, GtfsJpProfile::V4) {
        let mut jpn022_pending = Vec::new();
        for agency in &records.agencies {
            if agency
                .agency_lang
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
            {
                jpn022_pending.push(notice(
                    ctr,
                    "JPN_022",
                    EntityType::Agency,
                    agency.agency_id.clone(),
                    None,
                    "agency.txt",
                    Some(agency.line),
                    Some("agency_lang"),
                    None,
                    None,
                    "agency_lang is required in GTFS-JP v4 but the value is missing.".to_string(),
                    "Fill in agency_lang in agency.txt.",
                ));
            }
        }

        // V4 requires the column but explicitly accepts 0 OR blank as a stop.
        // Invalid values remain owned by STP_008.
        for stop in &records.stops {
            let raw_location_type = stop.row.get("location_type");
            if raw_location_type.is_none() {
                jpn022_pending.push(notice(
                    ctr,
                    "JPN_022",
                    EntityType::Stop,
                    Some(stop.stop_id.clone()),
                    None,
                    "stops.txt",
                    Some(stop.line),
                    Some("location_type"),
                    None,
                    None,
                    "The location_type column is required in GTFS-JP v4 but the column is missing.".to_string(),
                    "Add the location_type column to stops.txt; 0 or an empty cell is valid for an ordinary stop.",
                ));
            }
        }

        // A missing/blank required column is a file/field defect, not a distinct
        // defect for every affected row. Keep one-row cases pinpointed, but turn
        // repeated findings for the same file+field into one feed summary with
        // the affected-record count. This prevents v4 from producing thousands
        // of indistinguishable location_type notices on ordinary GTFS feeds.
        if let Some(feed_info) = records.feed_info.first() {
            let required_fields = [
                ("feed_start_date", feed_info.feed_start_date.is_none()),
                ("feed_end_date", feed_info.feed_end_date.is_none()),
                (
                    "feed_version",
                    feed_info
                        .feed_version
                        .as_deref()
                        .is_none_or(|value| value.trim().is_empty()),
                ),
            ];
            for (field, missing) in required_fields {
                if missing {
                    jpn022_pending.push(notice(
                        ctr,
                        "JPN_022",
                        EntityType::Feed,
                        None,
                        None,
                        "feed_info.txt",
                        Some(feed_info.line),
                        Some(field),
                        None,
                        None,
                        format!("{field} is required in GTFS-JP v4 but the value is missing."),
                        "Fill in the required field in feed_info.txt.",
                    ));
                }
            }
        }

        append_jpn022_missing_records(notices, jpn022_pending);
    }

    // ── JPN_023..026: explicit-profile Japanese constants ───────────────────
    if !matches!(records.gtfs_jp_profile, GtfsJpProfile::Auto) {
        if let Some(feed_info) = records.feed_info.first() {
            let value = feed_info.feed_lang.as_str();
            if crate::k2::common::looks_like_bcp47(value) && !value.eq_ignore_ascii_case("ja") {
                notices.push(notice(
                    ctr,
                    "JPN_023",
                    EntityType::Feed,
                    None,
                    None,
                    "feed_info.txt",
                    Some(feed_info.line),
                    Some("feed_lang"),
                    Some(value.to_string()),
                    Some("ja".to_string()),
                    "The selected GTFS-JP profile requires feed_lang to be 'ja'.".to_string(),
                    "Set feed_info.feed_lang to ja.",
                ));
            }
        }
        for agency in &records.agencies {
            let entity_id = agency
                .agency_id
                .clone()
                .or_else(|| Some(agency.agency_name.clone()).filter(|name| !name.is_empty()));
            if let Some(value) = agency.agency_lang.as_deref() {
                if crate::k2::common::looks_like_bcp47(value) && !value.eq_ignore_ascii_case("ja") {
                    notices.push(notice(
                        ctr,
                        "JPN_024",
                        EntityType::Agency,
                        entity_id.clone(),
                        entity_id.clone(),
                        "agency.txt",
                        Some(agency.line),
                        Some("agency_lang"),
                        Some(value.to_string()),
                        Some("ja".to_string()),
                        "The selected GTFS-JP profile requires agency_lang to be 'ja'.".to_string(),
                        "Set each non-empty agency_lang value to ja.",
                    ));
                }
            }
            let timezone = agency.agency_timezone.as_str();
            if crate::k2::common::looks_like_iana_timezone(timezone) && timezone != "Asia/Tokyo" {
                notices.push(notice(
                    ctr,
                    "JPN_025",
                    EntityType::Agency,
                    entity_id.clone(),
                    entity_id,
                    "agency.txt",
                    Some(agency.line),
                    Some("agency_timezone"),
                    Some(timezone.to_string()),
                    Some("Asia/Tokyo".to_string()),
                    "The selected GTFS-JP profile requires agency_timezone to be Asia/Tokyo."
                        .to_string(),
                    "Set agency_timezone to Asia/Tokyo.",
                ));
            }
        }
        // 🔑 Aggregate per CURRENCY, not per row. The card says deduplication is `Field`;
        // row-level emission repeated one fact hundreds of times — BART (`mdb-53`) has 2,500
        // `fare_attributes` rows and **all are `USD`**, so 2,500 findings said one thing.
        // Same shape as `JPN_028`/`JPN_029`/`JPN_030`.
        let mut currencies: BTreeMap<&str, (u64, Vec<String>, u64)> = BTreeMap::new();
        for fare in &records.fare_attributes {
            let currency = fare.currency_type.as_str();
            if crate::k2::common::iso4217_minor_unit(currency).is_some() && currency != "JPY" {
                let entry = currencies
                    .entry(currency)
                    .or_insert_with(|| (0, Vec::new(), fare.line));
                entry.0 += 1;
                if entry.1.len() < 3 {
                    entry.1.push(fare.fare_id.clone());
                }
            }
        }
        for (currency, (count, examples, line)) in currencies {
            let first = examples.first().cloned();
            let mut finding = notice(
                ctr,
                "JPN_026",
                EntityType::Fare,
                first.clone(),
                first,
                "fare_attributes.txt",
                Some(line),
                Some("currency_type"),
                Some(currency.to_string()),
                Some("JPY".to_string()),
                format!(
                    "The selected GTFS-JP profile requires currency_type JPY; {count} fare records use '{currency}'. Examples: {}.",
                    examples.join(", ")
                ),
                "Set fare_attributes.currency_type to JPY.",
            );
            finding.details = Some(BTreeMap::from([
                ("message_variant".to_string(), "aggregate".to_string()),
                (
                    "jp_profile".to_string(),
                    records.gtfs_jp_profile.as_str().to_string(),
                ),
                ("affected_records".to_string(), count.to_string()),
                ("example_record_ids".to_string(), examples.join(", ")),
            ]).into());
            notices.push(finding);
        }
    }

    // ── JPN_027: V3 route_type sabiti ─────────────────────────────────────────
    // V3 is a static bus format, and route_type must be exactly 3 under an explicit V3 profile.
    // The JP detection gate is applied above; Auto and multimodal V4 are out of scope.
    // HVT values (700..716, 800) may classify as buses under general GTFS, but do not satisfy
    // the V3 constant and are violations here. Missing or unparseable values stay with the
    // general route_type rules.
    //
    // Emission is aggregated per type. The card says deduplication is `Field`, so the identity
    // is the "field"; emitting per route would repeat the same fact hundreds of times.
    if records.gtfs_jp_profile == GtfsJpProfile::V3 {
        let typed: Vec<(u32, &crate::k2::routes::RouteRecord)> = records
            .routes
            .iter()
            .filter_map(|route| route.route_type.map(|value| (value, route)))
            .collect();
        let mut groups: BTreeMap<u32, (u64, Vec<String>, u64)> = BTreeMap::new();
        for (value, route) in &typed {
            if *value == 3 {
                continue;
            }
            let entry = groups
                .entry(*value)
                .or_insert_with(|| (0, Vec::new(), route.line));
            entry.0 += 1;
            if entry.1.len() < 3 {
                entry.1.push(route.route_id.clone());
            }
        }
        for (route_type, (count, examples, line)) in groups {
            let first = examples.first().cloned();
            let mut finding = notice(
                ctr,
                "JPN_027",
                EntityType::Route,
                first.clone(),
                first,
                "routes.txt",
                Some(line),
                Some("route_type"),
                Some(route_type.to_string()),
                Some("3".to_string()),
                format!(
                    "The GTFS-JP V3 bus profile has {count} routes using route_type={route_type}; it must be 3. Examples: {}.",
                    examples.join(", ")
                ),
                "Use route_type=3 for the V3 bus profile, or select the profile appropriate for multimodal data.",
            );
            finding.details = Some(BTreeMap::from([
                ("message_variant".to_string(), "aggregate".to_string()),
                ("jp_profile".to_string(), "v3".to_string()),
                ("affected_records".to_string(), count.to_string()),
                ("example_record_ids".to_string(), examples.join(", ")),
            ]).into());
            notices.push(finding);
        }
    }
    // JPN_027 keeps its own profile boundary; the shared JP detector remains the sole
    // activation gate for regional notices and is evaluated before this cross-reference pass.
    // Numeric route types are grouped here so one malformed convention does not create a
    // notice for every individual route while still preserving the affected-record count.
    // The strict V3 literal is deliberately independent from the general HVT classification.
    // Auto and V4 are intentionally silent for this V3-only rule, even when the feed is JP.
    // Missing and malformed values stay with the core route_type checks for their own messages.
    // These comments document the separation between detection, profile selection and scope.
    // They also preserve the source anchors used by the rule-card consistency audit.
    // The emitted finding carries the observed type and expected value for remediation.
    // No route-level loop is needed beyond the bounded example list in the aggregate.
    // Keep this invariant when extending JPN_027: numeric != 3 is the complete candidate set.
    // The rule card names this behavior explicitly so future edits do not restore the heuristic.
    // Keep the activation gate and the V3 scope as separate concerns.
    check_jp_fare_zones(records, map, availability, notices, ctr);

    // ── JPN_028..030: remaining v3/v4 translation coverage ──────────────────
    if !matches!(records.gtfs_jp_profile, GtfsJpProfile::Auto) && !records.translations.is_empty() {
        let coverage = JpTranslationCoverage::new(&records.translations);
        if matches!(records.gtfs_jp_profile, GtfsJpProfile::V3) {
            let mut missing = JpMissingReadings::default();
            for agency in &records.agencies {
                for (field, value) in [
                    ("agency_url", Some(agency.agency_url.as_str())),
                    ("agency_fare_url", agency.agency_fare_url.as_deref()),
                ] {
                    if let Some(value) = value.filter(|value| !value.is_empty()) {
                        record_v3_translation_pair(
                            &coverage,
                            &mut missing,
                            "agency",
                            field,
                            agency.agency_id.as_deref(),
                            None,
                            value,
                            agency.line,
                        );
                    }
                }
            }
            for stop in &records.stops {
                for field in ["stop_desc", "stop_url"] {
                    let value = row_field(&stop.row, field);
                    if !value.is_empty() {
                        record_v3_translation_pair(
                            &coverage,
                            &mut missing,
                            "stops",
                            field,
                            Some(&stop.stop_id),
                            None,
                            value,
                            stop.line,
                        );
                    }
                }
            }
            for route in &records.routes {
                for (field, value) in [
                    ("route_desc", route.route_desc.as_deref()),
                    ("route_url", route.route_url.as_deref()),
                ] {
                    if let Some(value) = value.filter(|value| !value.is_empty()) {
                        record_v3_translation_pair(
                            &coverage,
                            &mut missing,
                            "routes",
                            field,
                            Some(&route.route_id),
                            None,
                            value,
                            route.line,
                        );
                    }
                }
            }
            for trip in &records.trips {
                for (field, value) in [
                    ("trip_short_name", ti_jpn.short_name(trip)),
                    ("jp_trip_desc", ti_jpn.jp_trip_desc(trip)),
                ] {
                    if let Some(value) = value.filter(|value| !value.is_empty()) {
                        record_v3_translation_pair(
                            &coverage,
                            &mut missing,
                            "trips",
                            field,
                            Some(trip.trip_id.as_str()),
                            None,
                            value,
                            trip.line,
                        );
                    }
                }
            }
            for (trip_id, stop_times) in records.stop_times_index.iter_trips() {
                for stop_time in stop_times {
                    if let Some(value) = records
                        .stop_times_index
                        .stop_headsign_of(stop_time)
                        .map(|value| value.as_str())
                    {
                        let sequence = stop_time.sequence.to_string();
                        record_v3_translation_pair(
                            &coverage,
                            &mut missing,
                            "stop_times",
                            "stop_headsign",
                            Some(trip_id.as_str()),
                            Some(&sequence),
                            value,
                            u64::from(stop_time.line),
                        );
                    }
                }
            }
            for feed_info in &records.feed_info {
                for (field, value) in [
                    (
                        "feed_publisher_name",
                        feed_info.feed_publisher_name.as_str(),
                    ),
                    ("feed_publisher_url", feed_info.feed_publisher_url.as_str()),
                ] {
                    if !value.is_empty() {
                        record_v3_translation_pair(
                            &coverage,
                            &mut missing,
                            "feed_info",
                            field,
                            None,
                            None,
                            value,
                            feed_info.line,
                        );
                    }
                }
            }
            missing.emit_v3(notices, ctr);
        } else if matches!(records.gtfs_jp_profile, GtfsJpProfile::V4) {
            let mut missing = JpMissingReadings::default();
            for (trip_id, stop_times) in records.stop_times_index.iter_trips() {
                for stop_time in stop_times {
                    if let Some(value) = records
                        .stop_times_index
                        .stop_headsign_of(stop_time)
                        .map(|value| value.as_str())
                    {
                        let sequence = stop_time.sequence.to_string();
                        missing.record_v4(
                            &coverage,
                            "stop_times",
                            "stop_headsign",
                            Some(trip_id.as_str()),
                            Some(&sequence),
                            value,
                            u64::from(stop_time.line),
                        );
                    }
                }
            }
            for attribution in &records.attributions {
                if !attribution.organization_name.is_empty() {
                    missing.record_v4(
                        &coverage,
                        "attributions",
                        "organization_name",
                        attribution.attribution_id.as_deref(),
                        None,
                        &attribution.organization_name,
                        attribution.line,
                    );
                }
            }
            missing.emit_v4(notices, ctr);
        }
    }

    if legacy_v3_extensions {
        // ── JPN_005: office_jp.office_name required (must not be empty) ──
        // Gate: office_jp.txt exists. Report rows with a populated office_id but empty/missing office_name.
        for oj in &records.office_jp {
            if oj.office_id.is_empty() {
                continue;
            }
            let name_empty = oj
                .office_name
                .as_deref()
                .map(|s| s.trim().is_empty())
                .unwrap_or(true);
            if name_empty {
                notices.push(notice(
                ctr,
                "JPN_005",
                EntityType::Agency,
                Some(oj.office_id.to_string()),
                Some(oj.office_id.to_string()),
                "office_jp.txt",
                Some(oj.line),
                Some("office_name"),
                None,
                None,
                format!("The office_name of office '{}' in office_jp.txt is empty — required in GTFS-JP.", oj.office_id),
                "Fill in office_name for every office_id in office_jp.txt.",
            ));
            }
        }
    }

    // ── JPN_006: GTFS-JP fare coverage ───────────────────────────────────────
    // fare_attributes.txt is required in v3; fare_rules.txt is conditionally required when
    // not all routes use the same single fare. A missing fare_rules.txt alone does not make
    // the distinction between a uniform fare and route/zone-based fares observable, so report
    // the conditional absence only when evidence shows multiple fare profiles.
    let fare_profiles: HashSet<(String, String, String, String, String)> = records
        .fare_attributes
        .iter()
        .map(|fare| {
            let raw = |field| fare.raw_field(field).unwrap_or_default().to_string();
            (
                raw("price"),
                raw("currency_type"),
                raw("payment_method"),
                raw("transfers"),
                raw("transfer_duration"),
            )
        })
        .collect();
    let fare_rules_conditionally_required = fare_profiles.len() > 1;
    let fare_attributes_unusable = records.fare_attributes.is_empty()
        || (records.gtfs_jp_profile != GtfsJpProfile::Auto
            && !records.fare_attributes.iter().any(|fare| {
                !fare.fare_id.trim().is_empty()
                    && fare.price.is_some_and(|p| p.is_finite() && p >= 0.0)
                    && crate::k2::common::iso4217_minor_unit(&fare.currency_type).is_some()
                    && matches!(fare.payment_method, Some(0 | 1))
                    && (matches!(fare.transfers, Some(0..=2))
                        || fare.raw_field("transfers").unwrap_or("").trim().is_empty())
            }));
    let fare_problem = fare_attributes_unusable
        || (fare_rules_conditionally_required && records.fare_rules.is_empty());
    if jp_validation_enabled && fare_problem {
        let fare_file_missing =
            availability.has_inventory() && !availability.present("fare_attributes.txt");
        let message = if fare_file_missing && matches!(records.gtfs_jp_profile, GtfsJpProfile::V4) {
            "fare_attributes.txt is normally required in GTFS-JP V4; it may be omitted when all fares are complex tariffs this format cannot represent. Manual review is needed; this informational finding does not lower the score."
        } else if fare_attributes_unusable {
            match records.gtfs_jp_profile {
                GtfsJpProfile::V3 => {
                    "fare_attributes.txt is required in GTFS-JP V3 but the file is missing, empty or has no usable records."
                }
                GtfsJpProfile::V4 => {
                    "The GTFS-JP V4 fare file is present but has no usable fare_attributes records; the complex-fare exception does not cover an empty or broken file."
                }
                GtfsJpProfile::Auto => {
                    "fare_attributes.txt is missing, empty or has no usable records for GTFS-JP fare coverage."
                }
            }
        } else {
            "The GTFS-JP feed has different fare profiles but fare_rules.txt does not map them to routes or areas."
        };
        let missing_review = fare_file_missing && records.gtfs_jp_profile == GtfsJpProfile::V4;
        let unusable = fare_attributes_unusable;
        let file = if unusable {
            "fare_attributes.txt"
        } else {
            "fare_rules.txt"
        };
        let mut finding = notice(
            ctr,
            "JPN_006",
            EntityType::Feed,
            None,
            None,
            file,
            None,
            Some(if unusable { "fare_attributes" } else { "fare_rules" }),
            None,
            None,
            message.to_string(),
            "Add fare_attributes.txt; when fare profiles differ by route or area, add fare_rules.txt to map them.",
        );
        if missing_review {
            finding.severity = gtfs_core::Severity::Bilgi;
            finding.remediation = "Check manually that the fares meet the MLIT complex-fare exception; otherwise add fare_attributes.txt.".to_string().into();
        }
        finding.details = Some(BTreeMap::from([
            (
                "message_variant".to_string(),
                if missing_review {
                    "missing_review"
                } else if unusable {
                    "unusable"
                } else {
                    "missing_rules"
                }
                .to_string(),
            ),
            ("review_required".to_string(), missing_review.to_string()),
        ]).into());
        notices.push(finding);
    }

    // ── JPN_007: feed_info.txt is required in GTFS-JP ──
    if jp_validation_enabled && records.feed_info.is_empty() {
        notices.push(notice(
            ctr,
            "JPN_007",
            EntityType::Feed,
            None,
            None,
            "feed_info.txt",
            None,
            Some("feed_info"),
            None,
            None,
            "feed_info.txt is missing — GTFS-JP requires it (feed_lang=ja and publisher information).".to_string(),
            "Add feed_info.txt with feed_lang=ja and publisher information.",
        ));
    }

    if legacy_v3_extensions {
        // ── JPN_012: agency_jp.agency_id is required ─────────────────────────────
        for aj in &records.agency_jp {
            if aj
                .agency_id
                .as_deref()
                .is_none_or(|id| id.trim().is_empty())
            {
                notices.push(notice(
                ctr, "JPN_012", EntityType::Agency, None, None,
                "agency_jp.txt", Some(aj.line), Some("agency_id"),
                Some(String::new()), Some("non-empty".to_string()),
                "agency_jp.txt row is missing agency_id.".to_string(),
                "Set agency_jp.txt agency_id to an agency_id defined in agency.txt.",
            ));
            }
        }

        // ── JPN_013: agency_zip_number format ────────────────────────────────────
        for aj in &records.agency_jp {
            let Some(raw) = aj.row.get("agency_zip_number") else {
                continue;
            };
            let raw = raw.trim();
            if !raw.is_empty() && (raw.len() != 7 || !raw.chars().all(|c| c.is_ascii_digit())) {
                notices.push(notice(
                ctr, "JPN_013", EntityType::Agency,
                aj.agency_id.clone(), aj.agency_id.clone(),
                "agency_jp.txt", Some(aj.line), Some("agency_zip_number"),
                Some(raw.to_string()), Some("7 ASCII digits".to_string()),
                format!("agency_zip_number '{}' is invalid; GTFS-JP wants the postal code as 7 digits without a hyphen.", raw),
                "Enter agency_zip_number as 7 ASCII digits without a hyphen.",
            ));
            }
        }

        // ── JPN_014: office_jp.office_id is required and unique ───────────────────
        {
            let mut office_ids: HashMap<&str, u64> = HashMap::new();
            for office in &records.office_jp {
                let office_id = office.office_id.trim();
                if office_id.is_empty() {
                    notices.push(notice(
                    ctr, "JPN_014", EntityType::Agency, None, None,
                    "office_jp.txt", Some(office.line), Some("office_id"),
                    Some(String::new()), Some("non-empty and unique".to_string()),
                    "office_jp.txt row is missing office_id — every office record must carry a unique identifier.".to_string(),
                    "Enter a unique office_id on every row of office_jp.txt.",
                ));
                    jp_record_issue(notices.last_mut(), "empty", None);
                    continue;
                }
                if let Some(first_line) = office_ids.insert(office_id, office.line) {
                    notices.push(notice(
                        ctr,
                        "JPN_014",
                        EntityType::Agency,
                        Some(office_id.to_string()),
                        Some(office_id.to_string()),
                        "office_jp.txt",
                        Some(office.line),
                        Some("office_id"),
                        Some(office_id.to_string()),
                        Some("unique".to_string()),
                        format!(
                            "office_id '{}' repeats (first seen: line {}).",
                            office_id, first_line
                        ),
                        "Use a unique office_id for each office record.",
                    ));
                    jp_record_issue(notices.last_mut(), "duplicate", Some(first_line));
                }
            }
        }

        // ── JPN_015: legacy routes_jp.route_id is required, unique, and linked to routes.txt ───
        // Preserve the historical V3/Auto compatibility behavior. This is not
        // part of the normative V3 inventory because routes_jp.txt was removed.
        if legacy_v3_extensions {
            let route_ids: HashSet<&str> = records
                .routes
                .iter()
                .map(|route| route.route_id.as_str())
                .filter(|id| !id.is_empty())
                .collect();
            let mut jp_route_ids: HashMap<&str, u64> = HashMap::new();
            for route in &records.routes_jp {
                let route_id = route.route_id.trim();
                if route_id.is_empty() {
                    notices.push(notice(
                        ctr,
                        "JPN_015",
                        EntityType::Route,
                        None,
                        None,
                        "routes_jp.txt",
                        Some(route.line),
                        Some("route_id"),
                        Some(String::new()),
                        Some("route_id defined in routes.txt".to_string()),
                        "routes_jp.txt row is missing route_id.".to_string(),
                        "Use a route_id in routes_jp.txt that is defined in routes.txt.",
                    ));
                    jp_record_issue(notices.last_mut(), "empty", None);
                    continue;
                }
                if let Some(first_line) = jp_route_ids.insert(route_id, route.line) {
                    notices.push(notice(
                        ctr,
                        "JPN_015",
                        EntityType::Route,
                        Some(route_id.to_string()),
                        Some(route_id.to_string()),
                        "routes_jp.txt",
                        Some(route.line),
                        Some("route_id"),
                        Some(route_id.to_string()),
                        Some("unique".to_string()),
                        format!(
                            "routes_jp.txt route_id '{}' repeats (first seen: line {}).",
                            route_id, first_line
                        ),
                        "Use a unique route_id for each routes_jp record.",
                    ));
                    jp_record_issue(notices.last_mut(), "duplicate", Some(first_line));
                }
                if !route_ids.contains(route_id) {
                    notices.push(notice(
                        ctr,
                        "JPN_015",
                        EntityType::Route,
                        Some(route_id.to_string()),
                        Some(route_id.to_string()),
                        "routes_jp.txt",
                        Some(route.line),
                        Some("route_id"),
                        Some(route_id.to_string()),
                        None,
                        format!(
                            "routes_jp.txt route_id '{}' is not defined in routes.txt.",
                            route_id
                        ),
                        "Match route_id to a route defined in routes.txt.",
                    ));
                    jp_record_issue(notices.last_mut(), "undefined", None);
                }
            }
        }

        // ── JPN_016: route_update_date YYYYMMDD ─────────────────────────────────
        // In GTFS-JP v3 the date is in pattern_jp.txt. routes_jp.txt is not a v3 file;
        // however, keep validating the same date field for legacy-feed compatibility.
        // This keeps real producer errors in legacy feeds from disappearing silently.
        for pattern in &records.pattern_jp {
            if let Some(date) = pattern.route_update_date.as_deref() {
                if !valid_gtfs_jp_date(date) {
                    notices.push(notice(
                        ctr,
                        "JPN_016",
                        EntityType::Row,
                        Some(pattern.jp_pattern_id.clone()),
                        None,
                        "pattern_jp.txt",
                        Some(pattern.line),
                        Some("route_update_date"),
                        Some(date.to_string()),
                        Some("YYYYMMDD".to_string()),
                        format!(
                            "pattern_jp.txt route_update_date '{}' is not a valid date.",
                            date
                        ),
                        "Set route_update_date in pattern_jp.txt, or in a legacy routes_jp.txt feed, to a valid YYYYMMDD date.",
                    ));
                }
            }
        }
        if legacy_v3_extensions {
            for route in &records.routes_jp {
                if let Some(date) = route.route_update_date.as_deref() {
                    if !valid_gtfs_jp_date(date) {
                        notices.push(notice(
                            ctr,
                            "JPN_016",
                            EntityType::Row,
                            Some(route.route_id.clone()),
                            None,
                            "routes_jp.txt",
                            Some(route.line),
                            Some("route_update_date"),
                            Some(date.to_string()),
                            Some("YYYYMMDD".to_string()),
                            format!(
                                "routes_jp.txt route_update_date '{}' is not a valid date.",
                                date
                            ),
                            "Set route_update_date in pattern_jp.txt, or in a legacy routes_jp.txt feed, to a valid YYYYMMDD date.",
                        ));
                    }
                }
            }
        }

        // ── JPN_017: pattern_jp.jp_pattern_id is required and unique ─────────────
        {
            let mut pattern_ids: HashMap<&str, u64> = HashMap::new();
            for pattern in &records.pattern_jp {
                let pattern_id = pattern.jp_pattern_id.trim();
                if pattern_id.is_empty() {
                    notices.push(notice(
                    ctr, "JPN_017", EntityType::Row, None, None,
                    "pattern_jp.txt", Some(pattern.line), Some("jp_pattern_id"),
                    Some(String::new()), Some("non-empty and unique".to_string()),
                    "pattern_jp.txt row is missing jp_pattern_id — the field is required when the file is present.".to_string(),
                    "Enter a unique jp_pattern_id on every row of pattern_jp.txt.",
                ));
                    jp_record_issue(notices.last_mut(), "empty", None);
                    continue;
                }
                if let Some(first_line) = pattern_ids.insert(pattern_id, pattern.line) {
                    notices.push(notice(
                        ctr,
                        "JPN_017",
                        EntityType::Row,
                        Some(pattern_id.to_string()),
                        Some(pattern_id.to_string()),
                        "pattern_jp.txt",
                        Some(pattern.line),
                        Some("jp_pattern_id"),
                        Some(pattern_id.to_string()),
                        Some("unique".to_string()),
                        format!(
                            "jp_pattern_id '{}' repeats (first seen: line {}).",
                            pattern_id, first_line
                        ),
                        "Use a unique jp_pattern_id for each stop pattern.",
                    ));
                    jp_record_issue(notices.last_mut(), "duplicate", Some(first_line));
                }
            }
        }

        // ── JPN_018: trips.jp_pattern_id → pattern_jp.jp_pattern_id ──────────────
        // `pattern_jp.txt` and trips.jp_pattern_id are independently optional. jp_pattern_id
        // may be used as an internal code when pattern_jp.txt is absent; check foreign-key
        // integrity here only when the pattern master file exists.
        if has_pattern_jp_file {
            let pattern_ids: HashSet<&str> = records
                .pattern_jp
                .iter()
                .map(|pattern| pattern.jp_pattern_id.as_str())
                .filter(|id| !id.is_empty())
                .collect();
            for trip in &records.trips {
                let Some(pattern_id) = ti_jpn.jp_pattern_id(trip).filter(|id| !id.is_empty())
                else {
                    continue;
                };
                if !pattern_ids.contains(pattern_id) {
                    notices.push(notice(
                        ctr,
                        "JPN_018",
                        EntityType::Trip,
                        Some(trip.trip_id.to_string()),
                        Some(trip.trip_id.to_string()),
                        "trips.txt",
                        Some(trip.line),
                        Some("jp_pattern_id"),
                        Some(pattern_id.to_string()),
                        None,
                        format!(
                            "The jp_pattern_id of trip '{}', '{}', is not defined in pattern_jp.txt.",
                            trip.trip_id, pattern_id
                        ),
                        "Point trips.jp_pattern_id to a jp_pattern_id defined in pattern_jp.txt.",
                    ));
                }
            }
        }
    }

    // ── JPN_019: real record/sub-record integrity in ja-Hrkt translations ─────
    {
        let agency_ids: HashSet<&str> = records
            .agencies
            .iter()
            .filter_map(|a| a.agency_id.as_deref())
            .collect();
        let stop_ids: HashSet<&str> = records.stops.iter().map(|s| s.stop_id.as_str()).collect();
        let route_ids: HashSet<&str> = records.routes.iter().map(|r| r.route_id.as_str()).collect();
        let trip_ids: HashSet<&str> = records.trips.iter().map(|t| t.trip_id.as_str()).collect();
        let attribution_ids: HashSet<&str> = records
            .attributions
            .iter()
            .filter_map(|a| a.attribution_id.as_deref())
            .filter(|id| !id.is_empty())
            .collect();
        let pathway_ids: HashSet<&str> = records
            .pathways
            .iter()
            .map(|p| p.pathway_id.as_str())
            .filter(|id| !id.is_empty())
            .collect();
        let level_ids: HashSet<&str> = records
            .levels
            .iter()
            .map(|l| l.level_id.as_str())
            .filter(|id| !id.is_empty())
            .collect();
        let read = |table: &str| crate::recovery::table_fully_read(records, availability, table);
        let (trips_read, stop_times_read) = (read("trips"), read("stop_times"));
        for translation in records
            .translations
            .iter()
            .filter(|t| t.language.eq_ignore_ascii_case("ja-Hrkt"))
        {
            // TRN_001/TRN_002 emit root findings for unknown table_name/field_name.
            // JPN_019 checks the GTFS-JP reference only for known tables; otherwise the
            // same row would produce a flood of derivative findings.
            let table_known =
                crate::k2::translations::is_known_translation_table(&translation.table_name);
            if !table_known {
                continue;
            }
            // The SAME predicate as TRN_002: is the field a column in that table? If the two
            // diverge, JPN_019 either checks a row outside its scope or skips one it should check.
            let valid_field = crate::k2::translations::table_has_field(
                &translation.table_name,
                &translation.field_name,
            );
            let valid_record = match (
                translation.table_name.as_str(),
                translation.record_id.as_deref(),
            ) {
                (_, None) => true,
                // The record may be in the part of the file that could not be read.
                ("trips" | "stop_times", Some(_)) if !trips_read => true,
                (table, Some(_)) if table != "stop_times" && !read(table) => true,
                ("agency", Some(id)) => agency_ids.contains(id),
                ("stops", Some(id)) => stop_ids.contains(id),
                ("routes", Some(id)) => route_ids.contains(id),
                ("trips", Some(id)) | ("stop_times", Some(id)) => trip_ids.contains(id),
                ("attributions", Some(id)) => attribution_ids.contains(id),
                ("pathways", Some(id)) => pathway_ids.contains(id),
                ("levels", Some(id)) => level_ids.contains(id),
                // Same provision as TRN_013: feed_info is a single-row table and has no identity field.
                ("feed_info", Some(_)) => false,
                // Make NO CLAIM about a table whose identity we cannot resolve. `_ => false`
                // silently turned every known-but-unhandled table into a false positive
                // (8 findings for attributions in Katori; 2 measured for pathways/levels).
                // Precedent: TRN_004 uses the same contract ("lookup not feasible" → true).
                _ => true,
            };
            let valid_sub_id = if translation.table_name == "stop_times" {
                match (
                    translation.record_id.as_deref(),
                    translation.record_sub_id.as_deref(),
                ) {
                    // `record_sub_id` is the stop_sequence belonging to the trip in
                    // `record_id`; numeric formatting alone does not prove this link.
                    (Some(trip_id), Some(sub)) => sub
                        .parse::<u32>()
                        .ok()
                        .filter(|sequence| *sequence != u32::MAX)
                        .is_some_and(|sequence| {
                            !stop_times_read
                                || records
                                    .stop_times_index
                                    .sorted_stops(trip_id)
                                    .is_some_and(|rows| {
                                        rows.binary_search_by_key(&sequence, |stop| stop.sequence)
                                            .is_ok()
                                    })
                        }),
                    // TRN_017 owns the missing-sub-id case when record_id is present.
                    (Some(_), None) | (None, None) => true,
                    // A sub-record cannot identify a stop_times row without its trip.
                    (None, Some(_)) => false,
                }
            } else if matches!(records.gtfs_jp_profile, GtfsJpProfile::V4) {
                match (
                    translation.table_name.as_str(),
                    translation.record_id.as_deref(),
                    translation.record_sub_id.as_deref(),
                ) {
                    // V4 follows the GTFS translations contract: record_sub_id
                    // is only used for stop_times. For other record-level tables
                    // the field must be omitted/blank, not replaced with NONE.
                    ("agency" | "stops" | "routes" | "trips", Some(_), Some(_)) => false,
                    ("agency" | "stops" | "routes" | "trips", Some(_), None) => true,
                    // field_value mode has no record identity or sub-record identity.
                    (_, None, None) => true,
                    (_, None, Some(_)) => false,
                    // Other record-level tables must not carry a sub-record id.
                    (_, Some(_), None) => true,
                    (_, Some(_), Some(_)) => false,
                }
            } else {
                translation
                    .record_sub_id
                    .as_deref()
                    .is_none_or(crate::k2::translations::is_none_record_sub_id)
            };
            if !valid_field || !valid_record || !valid_sub_id {
                notices.push(notice(
                    ctr, "JPN_019", EntityType::Translation,
                    translation.record_id.clone(), translation.record_id.clone(),
                    "translations.txt", Some(translation.line), Some("record_id|record_sub_id|field_name"),
                    translation.record_id.clone().or_else(|| translation.field_value.clone()).or_else(|| Some(translation.field_name.clone())),
                    None,
                    "GTFS-JP kana translation points to an invalid field, record, or sub-record.".to_string(),
                    "Correct the ja-Hrkt translation table, field, record_id, and record_sub_id references.",
                ));
                jp_translation_target(notices.last_mut(), translation, "invalid_target", None);
            }
        }
    }

    if legacy_v3_extensions {
        // ── JPN_020: office_url / office_phone quality format ────────────────────
        for office in &records.office_jp {
            if let Some(url) = office
                .row
                .get("office_url")
                .map(str::trim)
                .filter(|v| !v.is_empty())
            {
                if !crate::k2::common::looks_like_url(url) {
                    notices.push(notice(
                        ctr,
                        "JPN_020",
                        EntityType::Agency,
                        Some(office.office_id.clone()),
                        Some(office.office_id.clone()),
                        "office_jp.txt",
                        Some(office.line),
                        Some("office_url"),
                        Some(url.to_string()),
                        Some("http:// or https:// URL".to_string()),
                        format!(
                            "office_url '{}' does not look like a valid http/https URL.",
                            url
                        ),
                        "Use a valid http/https URL for office_url.",
                    ));
                }
            }
            if let Some(phone) = office
                .row
                .get("office_phone")
                .map(str::trim)
                .filter(|v| !v.is_empty())
            {
                let digits = phone.chars().filter(|c| c.is_ascii_digit()).count();
                let allowed = phone
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '(' | ')' | ' '));
                if digits < 3 || !allowed {
                    notices.push(notice(
                        ctr,
                        "JPN_020",
                        EntityType::Agency,
                        Some(office.office_id.clone()),
                        Some(office.office_id.clone()),
                        "office_jp.txt",
                        Some(office.line),
                        Some("office_phone"),
                        Some(phone.to_string()),
                        Some("phone number".to_string()),
                        format!(
                            "office_phone '{}' does not look like a valid phone number.",
                            phone
                        ),
                        "Enter a callable phone number in office_phone.",
                    ));
                }
            }
        }
    }

    // ── JPN_021: kana row empty/conflicting/inconsistent ───────────────────────
    {
        let mut seen: HashMap<String, (String, u64)> = HashMap::new();
        for translation in records
            .translations
            .iter()
            .filter(|t| t.language.eq_ignore_ascii_case("ja-Hrkt"))
        {
            if translation.translation.trim().is_empty() {
                notices.push(notice(
                    ctr,
                    "JPN_021",
                    EntityType::Translation,
                    translation.record_id.clone(),
                    translation.record_id.clone(),
                    "translations.txt",
                    Some(translation.line),
                    Some("translation"),
                    Some(translation.translation.clone()),
                    Some("non-empty Japanese kana".to_string()),
                    "The GTFS-JP ja-Hrkt translation is empty.".to_string(),
                    "Fill in the ja-Hrkt translation with a Hiragana or Katakana reading.",
                ));
                jp_translation_target(notices.last_mut(), translation, "empty", None);
                continue;
            }
            let key = format!(
                "{}|{}|{}|{}|{}",
                translation.table_name,
                translation.field_name,
                translation.record_id.as_deref().unwrap_or(""),
                translation.record_sub_id.as_deref().unwrap_or(""),
                translation.field_value.as_deref().unwrap_or("")
            );
            if let Some((previous, first_line)) = seen.get(&key) {
                if *previous != translation.translation {
                    notices.push(notice(
                        ctr,
                        "JPN_021",
                        EntityType::Translation,
                        translation.record_id.clone(),
                        translation.record_id.clone(),
                        "translations.txt",
                        Some(translation.line),
                        Some("translation"),
                        Some(translation.translation.clone()),
                        Some(previous.clone()),
                        format!(
                            "The same ja-Hrkt translation target conflicts with the first row {}.",
                            first_line
                        ),
                        "Keep one consistent kana value for the same translation target.",
                    ));
                    jp_translation_target(
                        notices.last_mut(),
                        translation,
                        "conflict",
                        Some(*first_line),
                    );
                }
            } else {
                seen.insert(key, (translation.translation.clone(), translation.line));
            }
            if !has_kana_reading(&translation.translation) {
                notices.push(notice(
                    ctr,
                    "JPN_021",
                    EntityType::Translation,
                    translation.record_id.clone(),
                    translation.record_id.clone(),
                    "translations.txt",
                    Some(translation.line),
                    Some("translation"),
                    Some(translation.translation.clone()),
                    Some("Hiragana/Katakana".to_string()),
                    "The ja-Hrkt translation contains no Hiragana or Katakana; Kanji alone is not enough.".to_string(),
                    "Write the Japanese reading in the ja-Hrkt translation.",
                ));
                jp_translation_target(notices.last_mut(), translation, "no_kana", None);
            }
        }
    }

    // Carry the selected validation scope without changing the independent
    // automatic-detection metric. Locale resolvers use this for profile variants.
    for jp_notice in &mut notices[first_jp_notice..] {
        if jp_notice.rule_id.starts_with("JPN_") {
            jp_notice
                .details
                .get_or_insert_with(Default::default)
                .insert(
                    "jp_profile".to_string(),
                    records.gtfs_jp_profile.as_str().to_string(),
                );
        }
    }
}

/// JPN_014/015/017 planner context: empty, duplicate (with the first row) or undefined.
/// The engine had these only in its Turkish message; this only adds `details` keys.
fn jp_record_issue(finding: Option<&mut Notice>, issue: &str, first_line: Option<u64>) {
    let Some(finding) = finding else { return };
    let details = finding.details.get_or_insert_with(Default::default);
    details.insert("issue".to_string(), issue.to_string());
    if let Some(line) = first_line {
        details.insert("first_line".to_string(), line.to_string());
    }
}

/// JPN_019/JPN_021 planner context: which translated name the kana row belongs to (table,
/// field, record or source text) and, for a conflict, the line of the other reading.
/// Only adds `details` keys; the finding itself is unchanged.
fn jp_translation_target(
    finding: Option<&mut Notice>,
    translation: &crate::k2::translations::TranslationRecord,
    issue: &str,
    other_line: Option<u64>,
) {
    let Some(finding) = finding else { return };
    let details = finding.details.get_or_insert_with(Default::default);
    details.insert("issue".to_string(), issue.to_string());
    details.insert("table_name".to_string(), translation.table_name.clone());
    details.insert("field_name".to_string(), translation.field_name.clone());
    for (key, value) in [
        ("record_id", &translation.record_id),
        ("record_sub_id", &translation.record_sub_id),
        ("field_value", &translation.field_value),
    ] {
        if let Some(value) = value.as_deref().filter(|v| !v.is_empty()) {
            details.insert(key.to_string(), value.to_string());
        }
    }
    if let Some(line) = other_line {
        details.insert("other_line".to_string(), line.to_string());
    }
}

/// FLJ_001..004 — the four Foreign ID fields in `fare_leg_join_rules.txt` (Fares v2, issue #59).
///
/// The target for network fields is `EntityMap::network_ids` — unlike NET_002, the UNION
/// is CORRECT here because the spec defines these fields as *"referencing routes.network_id **or**
/// networks.network_id"*. Same target as FLG_002.
///
/// Stop fields are mutually conditional: if one is populated, the other is required. The spec
/// also requires the target to be a stop (`location_type` 0/empty) or station (`location_type=1`);
/// entrances, nodes, and boarding areas are invalid.
fn check_fare_leg_join_rules(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    if records.fare_leg_join_rules.is_empty() {
        return;
    }

    for rec in &records.fare_leg_join_rules {
        let first_notice = notices.len();
        // ── Network fields: unconditionally Required + FK ────────────────────
        for (value, field, rule) in [
            (&rec.from_network_id, "from_network_id", "FLJ_001"),
            (&rec.to_network_id, "to_network_id", "FLJ_002"),
        ] {
            if value.is_empty() {
                notices.push(notice(
                    ctr,
                    rule,
                    EntityType::Row,
                    None,
                    None,
                    "fare_leg_join_rules.txt",
                    Some(rec.line),
                    Some(field),
                    Some(String::new()),
                    None,
                    format!("{field} is required on a fare_leg_join_rules.txt row."),
                    "Enter a network id defined in networks.txt or routes.network_id.",
                ));
            } else if !map.network_ids.contains(value.as_str()) {
                notices.push(notice(
                    ctr,
                    rule,
                    EntityType::Row,
                    None,
                    None,
                    "fare_leg_join_rules.txt",
                    Some(rec.line),
                    Some(field),
                    Some(value.clone()),
                    None,
                    format!("Network code '{value}' is not defined in networks.txt/routes.txt."),
                    "Use a network id defined in networks.txt or routes.network_id.",
                ));
            }
        }

        // ── Stop fields: MUTUALLY conditional + FK + location_type constraint ───
        let pairs = [
            (
                &rec.from_stop_id,
                &rec.to_stop_id,
                "from_stop_id",
                "to_stop_id",
                "FLJ_003",
            ),
            (
                &rec.to_stop_id,
                &rec.from_stop_id,
                "to_stop_id",
                "from_stop_id",
                "FLJ_004",
            ),
        ];
        for (value, other, field, other_field, rule) in pairs {
            if value.is_empty() {
                if !other.is_empty() {
                    notices.push(notice(
                        ctr,
                        rule,
                        EntityType::Row,
                        None,
                        None,
                        "fare_leg_join_rules.txt",
                        Some(rec.line),
                        Some(field),
                        Some(String::new()),
                        None,
                        format!("{field} is also required when {other_field} is set."),
                        "Fill in both stop fields or leave both empty.",
                    ));
                }
                continue;
            }
            match map
                .stops
                .get(value.as_str())
                .and_then(|&i| records.stops.get(i))
            {
                None => notices.push(notice(
                    ctr,
                    rule,
                    EntityType::Row,
                    None,
                    None,
                    "fare_leg_join_rules.txt",
                    Some(rec.line),
                    Some(field),
                    Some(value.clone()),
                    None,
                    format!("Stop '{value}' is not defined in stops.txt."),
                    "Use a stop_id defined in stops.txt.",
                )),
                Some(stop) if !matches!(stop.location_type.unwrap_or(0), 0 | 1) => {
                    notices.push(notice(
                        ctr,
                        rule,
                        EntityType::Row,
                        None,
                        None,
                        "fare_leg_join_rules.txt",
                        Some(rec.line),
                        Some(field),
                        Some(value.clone()),
                        Some("location_type 0 or 1".to_string()),
                        format!(
                            "'{value}' is not a stop or station (location_type={}).",
                            stop.location_type.unwrap_or(0)
                        ),
                        "Point at a stop (location_type 0/empty) or a station (location_type=1).",
                    ));
                }
                Some(_) => {}
            }
        }
        crate::k2::common::add_row_fields(
            &rec.row,
            crate::k2::fare_leg_join_rules::FARE_LEG_JOIN_FIELDS,
            &mut notices[first_notice..],
        );
    }
}

/// NTC_001, NTC_002, NTC_004..012 — values of `notices.txt`, `notice_assignments.txt` and
/// `trip_segments.txt` (issue #205). NTC_003, the missing file, is in K1.
///
/// A column absent from the header reads as `None` and is left to ARC_025. Each row gets one
/// finding per fault: NTC_006 is silent when `table_name` is not usable (NTC_005), NTC_010 when
/// the trip is unknown (NTC_008) or has no `stop_times` rows.
fn check_rider_notices(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    availability: &crate::recovery::FileAvailability<'_>,
) {
    use crate::k2::common::{add_row_fields, get_trimmed_field};
    use crate::k2::rider_notices::{
        RiderNoticeRow, NOTICE_ASSIGNMENT_FIELDS, NOTICE_FIELDS, TRIP_SEGMENT_FIELDS,
    };

    /// The spec: "The text should be shorter than 250 characters."
    const DISPLAY_TEXT_LIMIT: usize = 250;

    let blank = |r: &RiderNoticeRow, field: &str| {
        r.row.get(field).is_some_and(|value| value.trim().is_empty())
    };
    let mut push = |rule: &str,
                    r: &RiderNoticeRow,
                    file: &str,
                    entity: &str,
                    field: &str,
                    observed: String,
                    message: String,
                    fix: &str| {
        let mut finding = notice(
            ctr,
            rule,
            EntityType::Row,
            (!entity.is_empty()).then(|| entity.to_string()),
            None,
            file,
            Some(r.line),
            Some(field),
            Some(observed),
            None,
            message,
            fix,
        );
        let keys = match file {
            "notices.txt" => NOTICE_FIELDS,
            "notice_assignments.txt" => NOTICE_ASSIGNMENT_FIELDS,
            _ => TRIP_SEGMENT_FIELDS,
        };
        add_row_fields(&r.row, keys, std::slice::from_mut(&mut finding));
        notices.push(finding);
    };

    // ── notices.txt ──────────────────────────────────────────────────────────
    let mut notice_ids: HashSet<&str> = HashSet::new();
    for r in &records.rider_notices {
        let file = "notices.txt";
        let id = r.id("notice_id");
        let fix = "Give every notice a unique notice_id.";
        if blank(r, "notice_id") {
            let message = "notice_id is required in notices.txt.".to_string();
            push("NTC_001", r, file, "", "notice_id", String::new(), message, fix);
        } else if !id.is_empty() && !notice_ids.insert(id) {
            let message = format!("notice_id '{id}' is defined more than once in notices.txt.");
            push("NTC_001", r, file, id, "notice_id", id.to_string(), message, fix);
        }
        if blank(r, "display_text") {
            push(
                "NTC_002",
                r,
                file,
                id,
                "display_text",
                String::new(),
                "display_text is required in notices.txt.".to_string(),
                "Write the text riders should see.",
            );
        }
        let count = get_trimmed_field(&r.row, "display_text").map_or(0, |t| t.chars().count());
        if count >= DISPLAY_TEXT_LIMIT {
            push(
                "NTC_012",
                r,
                file,
                id,
                "display_text",
                count.to_string(),
                format!("display_text has {count} characters; the specification recommends fewer than 250."),
                "Shorten the text or split it into several notices.",
            );
        }
    }

    // ── trip_segments.txt ────────────────────────────────────────────────────
    let mut segment_ids: HashSet<&str> = HashSet::new();
    for r in &records.trip_segments {
        let file = "trip_segments.txt";
        let id = r.id("trip_segment_id");
        let fix = "Give every trip segment a unique trip_segment_id.";
        if blank(r, "trip_segment_id") {
            let message = "trip_segment_id is required in trip_segments.txt.".to_string();
            push("NTC_007", r, file, "", "trip_segment_id", String::new(), message, fix);
        } else if !id.is_empty() && !segment_ids.insert(id) {
            let message =
                format!("trip_segment_id '{id}' is defined more than once in trip_segments.txt.");
            push("NTC_007", r, file, id, "trip_segment_id", id.to_string(), message, fix);
        }

        let trip = r.id("trip_id");
        let fix = "Use a trip_id defined in trips.txt.";
        if blank(r, "trip_id") {
            let message = "trip_id is required in trip_segments.txt.".to_string();
            push("NTC_008", r, file, id, "trip_id", String::new(), message, fix);
        } else if !trip.is_empty()
            && availability.available("trips.txt")
            && !map.trips.contains_key(trip)
        {
            let message = format!("trip_id '{trip}' is not defined in trips.txt.");
            push("NTC_008", r, file, id, "trip_id", trip.to_string(), message, fix);
        }

        // A stop_times row whose stop_sequence could not be read is stored as u32::MAX; then no
        // sequence of that trip can be called missing.
        let stops = (!trip.is_empty()
            && map.trips.contains_key(trip)
            && availability.available("stop_times.txt"))
        .then(|| records.stop_times_index.sorted_stops(trip))
        .flatten()
        .filter(|rows| rows.last().is_some_and(|stop| stop.sequence != u32::MAX));
        let mut bounds = [None, None];
        for (slot, field) in ["from_stop_sequence", "to_stop_sequence"].into_iter().enumerate() {
            let Some(value) = get_trimmed_field(&r.row, field) else {
                continue;
            };
            let fix = "Enter a stop_sequence value of the trip: 0 or a positive whole number.";
            if value.is_empty() {
                let message = format!("{field} is required in trip_segments.txt.");
                push("NTC_009", r, file, id, field, String::new(), message, fix);
                continue;
            }
            let Ok(sequence) = value.parse::<u32>() else {
                let message = format!("{field} '{value}' is not a non-negative integer.");
                push("NTC_009", r, file, id, field, value.to_string(), message, fix);
                continue;
            };
            bounds[slot] = Some(sequence);
            let missing = stops.is_some_and(|rows| {
                rows.binary_search_by_key(&sequence, |stop| stop.sequence).is_err()
            });
            if missing {
                push(
                    "NTC_010",
                    r,
                    file,
                    id,
                    field,
                    value.to_string(),
                    format!("{field} '{value}' is not a stop_sequence of trip '{trip}' in stop_times.txt."),
                    "Use a stop_sequence value that the trip has in stop_times.txt.",
                );
            }
        }
        if let [Some(from), Some(to)] = bounds {
            if to < from {
                push(
                    "NTC_011",
                    r,
                    file,
                    id,
                    "from_stop_sequence|to_stop_sequence",
                    format!("{from}|{to}"),
                    format!("to_stop_sequence {to} is smaller than from_stop_sequence {from}."),
                    "Make to_stop_sequence equal to or greater than from_stop_sequence.",
                );
            }
        }
    }

    // ── notice_assignments.txt ───────────────────────────────────────────────
    // Without the ID column in the target file every row would fail; ARC_025 reports that column.
    let lacks_column = |rows: &[RiderNoticeRow], field: &str| {
        rows.first().is_some_and(|r| r.row.get(field).is_none())
    };
    let notices_lack_id = lacks_column(&records.rider_notices, "notice_id");
    let segments_lack_id = lacks_column(&records.trip_segments, "trip_segment_id");
    let read = |table: &str| crate::recovery::table_fully_read(records, availability, table);
    let segments_read = read("trip_segments");
    let (routes_read, trips_read) = (read("routes"), read("trips"));
    for r in &records.notice_assignments {
        let file = "notice_assignments.txt";
        let id = r.id("notice_id");
        let fix = "Use a notice_id defined in notices.txt.";
        if blank(r, "notice_id") {
            let message = "notice_id is required in notice_assignments.txt.".to_string();
            push("NTC_004", r, file, "", "notice_id", String::new(), message, fix);
        } else if !id.is_empty() && !notices_lack_id && !notice_ids.contains(id) {
            let message = format!("notice_id '{id}' is not defined in notices.txt.");
            push("NTC_004", r, file, id, "notice_id", id.to_string(), message, fix);
        }

        let table = get_trimmed_field(&r.row, "table_name");
        let fix = "Use routes, trips or trip_segments.";
        match table {
            None | Some("routes" | "trips" | "trip_segments") => {}
            Some("") => {
                let message = "table_name is required in notice_assignments.txt.".to_string();
                push("NTC_005", r, file, id, "table_name", String::new(), message, fix);
            }
            Some(table) => {
                let message =
                    format!("table_name '{table}' is invalid; use routes, trips or trip_segments.");
                push("NTC_005", r, file, id, "table_name", table.to_string(), message, fix);
            }
        }

        let record = r.id("record_id");
        let fix = "Use the ID of an existing route, trip or trip segment.";
        if blank(r, "record_id") {
            let message = "record_id is required in notice_assignments.txt.".to_string();
            push("NTC_006", r, file, id, "record_id", String::new(), message, fix);
        } else if !record.is_empty() {
            let found = match table {
                Some("routes") if routes_read && availability.available("routes.txt") => {
                    map.routes.contains_key(record)
                }
                Some("trips") if trips_read && availability.available("trips.txt") => {
                    map.trips.contains_key(record)
                }
                Some("trip_segments") if !segments_lack_id && segments_read => {
                    segment_ids.contains(record)
                }
                _ => true,
            };
            if !found {
                let table = table.unwrap_or("");
                let message = format!("record_id '{record}' is not defined in {table}.txt.");
                push("NTC_006", r, file, id, "record_id", record.to_string(), message, fix);
            }
        }
    }
}

/// NET_002/NET_003 — the two Required Foreign ID fields of `route_networks.txt`.
///
/// ⚠️ Resolve `network_id` against **only `networks.txt`**, not `EntityMap::network_ids`:
/// that set also contains `routes.network_id` and the rows of `route_networks.txt` itself
/// (FLG_002 checks the union), so checking against it would be circular and never fire.
/// The spec defines this field as "Foreign ID referencing networks.network_id".
fn check_route_networks(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    if records.route_networks.is_empty() {
        return;
    }
    let declared: std::collections::HashSet<&str> = records
        .networks
        .iter()
        .map(|n| n.network_id.as_str())
        .filter(|s| !s.is_empty())
        .collect();

    for rec in &records.route_networks {
        let first_notice = notices.len();
        let eid = Some(rec.route_id.clone()).filter(|s| !s.is_empty());

        // NET_002: network_id — Required + must be defined in networks.txt.
        if rec.network_id.is_empty() {
            notices.push(notice(
                ctr,
                "NET_002",
                EntityType::Row,
                eid.clone(),
                eid.clone(),
                "route_networks.txt",
                Some(rec.line),
                Some("network_id"),
                Some(String::new()),
                None,
                "network_id is required on a route_networks.txt row.".to_string(),
                "Enter a network_id defined in networks.txt.",
            ));
        } else if !declared.contains(rec.network_id.as_str()) {
            notices.push(notice(
                ctr,
                "NET_002",
                EntityType::Row,
                eid.clone(),
                eid.clone(),
                "route_networks.txt",
                Some(rec.line),
                Some("network_id"),
                Some(rec.network_id.clone()),
                None,
                format!(
                    "Network code '{}' is not defined in networks.txt.",
                    rec.network_id
                ),
                "Use a network_id defined in networks.txt.",
            ));
        }

        // NET_003: route_id — Required + must be defined in routes.txt.
        if rec.route_id.is_empty() {
            notices.push(notice(
                ctr,
                "NET_003",
                EntityType::Row,
                None,
                None,
                "route_networks.txt",
                Some(rec.line),
                Some("route_id"),
                Some(String::new()),
                None,
                "route_id is required on a route_networks.txt row.".to_string(),
                "Enter a route_id defined in routes.txt.",
            ));
        } else if !map.routes.contains_key(rec.route_id.as_str()) {
            notices.push(notice(
                ctr,
                "NET_003",
                EntityType::Row,
                eid.clone(),
                eid.clone(),
                "route_networks.txt",
                Some(rec.line),
                Some("route_id"),
                Some(rec.route_id.clone()),
                None,
                format!("Route '{}' is not defined in routes.txt.", rec.route_id),
                "Use a route_id defined in routes.txt.",
            ));
        }
        crate::k2::common::add_row_fields(
            &rec.row,
            crate::k2::route_networks::ROUTE_NETWORK_FIELDS,
            &mut notices[first_notice..],
        );
    }
}

fn check_attributions(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    // ATR_009: one summary per FILE (same rationale as ATR_001/ATR_003). In measurement, the
    // finding count equaled the row count in every feed (`tdg-82555` 12,240/12,240, `tld-4477`
    // 3,379/3,379, `mdb-2374` 72/72): the producer writes the same two reference fields together
    // on every row, so one systemic choice causes the violation. `Entity` dedup produced 93
    // notices across 5 feeds and none said how many rows were affected.
    let mut both_refs_count: u64 = 0;
    let mut both_refs_first: Option<u64> = None;
    let mut both_refs_org: Option<String> = None;

    for rec in &records.attributions {
        let eid = rec.attribution_id.clone();
        let first_notice = notices.len();

        // ATR_010: agency_id cross-reference — attribution's agency_id was not found in agency.txt.
        if let Some(ref aid) = rec.agency_id {
            if !map.agencies.contains_key(aid.as_str()) {
                notices.push(notice(
                    ctr,
                    "ATR_010",
                    EntityType::Attribution,
                    eid.clone(),
                    eid.clone(),
                    "attributions.txt",
                    Some(rec.line),
                    Some("agency_id"),
                    Some(aid.clone()),
                    None,
                    format!("Agency code '{}' is not defined in agency.txt.", aid),
                    "Use an agency_id that exists in agency.txt.",
                ));
            }
        }

        // ATR_011: route_id reference.
        if let Some(ref rid) = rec.route_id {
            if !map.routes.contains_key(rid.as_str()) {
                notices.push(notice(
                    ctr,
                    "ATR_011",
                    EntityType::Attribution,
                    eid.clone(),
                    eid.clone(),
                    "attributions.txt",
                    Some(rec.line),
                    Some("route_id"),
                    Some(rid.clone()),
                    None,
                    format!("Route '{}' is not defined in routes.txt.", rid),
                    "Use a route_id that exists in routes.txt.",
                ));
            }
        }

        // ATR_012: trip_id reference.
        if let Some(ref tid) = rec.trip_id {
            if !map.trips.contains_key(tid.as_str()) {
                notices.push(notice(
                    ctr,
                    "ATR_012",
                    EntityType::Attribution,
                    eid.clone(),
                    eid.clone(),
                    "attributions.txt",
                    Some(rec.line),
                    Some("trip_id"),
                    Some(tid.clone()),
                    None,
                    format!("Trip code '{}' is not defined in trips.txt.", tid),
                    "Use a trip_id that exists in trips.txt.",
                ));
            }
        }

        // ATR_009: agency_id, route_id, and trip_id are mutually exclusive
        let filled = [&rec.agency_id, &rec.route_id, &rec.trip_id]
            .iter()
            .filter(|x| x.is_some())
            .count();
        if filled > 1 {
            both_refs_count += 1;
            if both_refs_first.is_none() {
                both_refs_first = Some(rec.line);
                both_refs_org = Some(rec.organization_name.clone()).filter(|v| !v.is_empty());
            }
        }
        // Planner context (ATR_010-012): whose attribution points at the missing record.
        if !rec.organization_name.is_empty() {
            for finding in &mut notices[first_notice..] {
                finding.details.get_or_insert_with(Default::default).insert(
                    "organization_name".to_string(),
                    rec.organization_name.clone(),
                );
            }
        }
    }

    if let Some(first) = both_refs_first {
        notices.push(notice(
            ctr,
            "ATR_009",
            EntityType::File,
            None,
            None,
            "attributions.txt",
            Some(first),
            // The condition is all THREE target fields being used together.
            Some("agency_id|route_id|trip_id"),
            Some(format!("{both_refs_count} rows")),
            Some("at most one may be set (agency_id/route_id/trip_id)".to_string()),
            format!(
                "attributions.txt has {both_refs_count} records with more than one of agency_id, route_id and trip_id set (e.g. line {first})."
            ),
            "Fill in only one of these attribution reference fields.",
        ));
        if let (Some(org), Some(last)) = (both_refs_org, notices.last_mut()) {
            last.details
                .get_or_insert_with(Default::default)
                .insert("example_organization".to_string(), org);
        }
    }
}

// ── XFL: cross-file checks ────────────────────────────────────────────────────

fn check_xfl(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    trips_in_stm: &HashSet<&str>,
    trip_stm_count: &HashMap<&str, u32>,
    availability: &FileAvailability<'_>,
) {
    let ti_xfl = &records.trip_interns;

    // XFL_002: every trip has a stop_times record.
    {
        for rec in &records.trips {
            // A whitespace-only id is a missing id (TRP_001), not a trip without times (2026-12-17).
            if rec.trip_id.trim().is_empty() {
                continue;
            }
            if !trips_in_stm.contains(rec.trip_id.as_str()) {
                notices.push(notice(
                    ctr,
                    "XFL_002",
                    EntityType::Trip,
                    Some(rec.trip_id.to_string()),
                    Some(rec.trip_id.to_string()),
                    "trips.txt",
                    Some(rec.line),
                    Some("trip_id"),
                    Some(rec.trip_id.to_string()),
                    None,
                    format!("Route '{}' trip{} is defined but has no running times (no record in stop_times.txt).",
                        ti_xfl.route_id(rec),
                        ti_xfl.headsign(rec)
                            .filter(|h| !h.is_empty())
                            .map(|h| format!(" towards '{}'", h))
                            .unwrap_or_default(),
                    ),
                    "Add stop_times records for this trip.",
                ));
                // Planner context: a trip without times is found by its route, headsign and
                // calendar (details only).
                let service = ti_xfl.service_id(rec);
                if let (Some(finding), false) = (notices.last_mut(), service.is_empty()) {
                    finding
                        .details
                        .get_or_insert_with(Default::default)
                        .insert("service_id".to_string(), service.to_string());
                }
            }
        }
    }

    // STM_033: single-stop trip — a stop_times entry exists, but only one
    // (the trip cannot go anywhere → "unusable trip").
    {
        for rec in &records.trips {
            if rec.trip_id.is_empty() {
                continue;
            }
            if trip_stm_count
                .get(rec.trip_id.as_str())
                .copied()
                .unwrap_or(0)
                == 1
            {
                let mut n033 = notice(
                    ctr,
                    "STM_033",
                    EntityType::Trip,
                    Some(rec.trip_id.to_string()),
                    Some(rec.trip_id.to_string()),
                    "trips.txt",
                    Some(rec.line),
                    Some("trip_id"),
                    Some("1".to_string()),
                    Some("≥ 2".to_string()),
                    format!(
                        "Trip '{}' has only 1 stop in stop_times.txt; the trip cannot be used.",
                        rec.trip_id
                    ),
                    "Add at least two stops to the trip in stop_times.txt.",
                );
                // Planner context: the trip's only stop and its time.
                if let Some(row) = records
                    .stop_times_index
                    .sorted_stops(&rec.trip_id)
                    .and_then(|rows| rows.first())
                {
                    let mut d = BTreeMap::new();
                    d.insert(
                        "stop_id".to_string(),
                        records.stop_times_index.stop_id_of(row).to_string(),
                    );
                    if let Some(seq) = row.stop_sequence() {
                        d.insert("stop_sequence".to_string(), seq.to_string());
                    }
                    let hms = |(h, m, s): (u32, u32, u32)| format!("{h:02}:{m:02}:{s:02}");
                    if let Some(t) = row.arrival_time() {
                        d.insert("arrival".to_string(), hms(t));
                    }
                    if let Some(t) = row.departure_time() {
                        d.insert("departure".to_string(), hms(t));
                    }
                    n033.details = Some(d.into());
                }
                notices.push(n033);
            }
        }
    }

    // XFL_005 REMOVED (0.8.0): it reported the stop_times→stops FK violation from the exact
    // same set (`bad_stop_ids`) as STM_002. Since both were Critical+Spec, one missing stop
    // produced two R1 blockers and two pub_score penalties, and appeared as two jobs in R9.
    // STM_002 was retained because it carries line numbers and aggregates per distinct stop_id;
    // XFL_005's blocks were transferred to STM_002.

    // PTH_002 / PTH_003: pathway from/to stop_id values exist in stops.txt.
    {
        for rec in &records.pathways {
            for (rule_id, field, stop_id) in [
                ("PTH_002", "from_stop_id", rec.from_stop_id.as_str()),
                ("PTH_003", "to_stop_id", rec.to_stop_id.as_str()),
            ] {
                if !stop_id.is_empty() && !map.stops.contains_key(stop_id) {
                    notices.push(notice(
                        ctr,
                        rule_id,
                        EntityType::Pathway,
                        Some(rec.pathway_id.clone()),
                        Some(rec.pathway_id.clone()),
                        "pathways.txt",
                        Some(rec.line),
                        Some(field),
                        Some(stop_id.to_string()),
                        None,
                        format!("{field} '{stop_id}' is not defined in stops.txt."),
                        "Use a valid stop_id.",
                    ));
                }
            }
        }
    }

    // PTH_026: a pathway endpoint cannot be a station. Spec, for from_stop_id/to_stop_id:
    // "Must contain a stop_id that identifies a platform (location_type=0 or empty),
    // entrance/exit (2), generic node (3) or boarding area (4). Values for stop_id that
    // identify stations (location_type=1) ... are forbidden."
    // ── presence:required gaps (anchor-granularity triage, 2026-08-05) ─────────
    //
    // Rules titled "X is duplicated" and "X not found" did not see EMPTY VALUES at all:
    // the duplicate check skips empty keys (correctly — empty values are not copies of one another),
    // and FK resolution treats empty as "no reference" and moves on. The provision "this field
    // is required" fell between the two. Each case was tested at an empty value with `presence_probe.py`.
    //
    // Emission is centralized in K4 because some records are produced by `parse_*` and do not
    // return notices; `row` and `line` are available here. `trips.service_id` is the exception
    // (TripRecord does not retain `row` in memory) → `TRP_035` is in K2.
    {
        use crate::k2::common::require_nonempty;
        for r in &records.areas {
            let first_notice = notices.len();
            require_nonempty(
                &r.row,
                "area_id",
                "ARS_002",
                EntityType::Row,
                (!r.area_id.is_empty()).then(|| r.area_id.clone()),
                "areas.txt",
                r.line,
                "area_id is required in areas.txt.".to_string(),
                "Give every area a unique area_id.",
                notices,
                ctr,
            );
            crate::k2::common::add_row_fields(
                &r.row,
                crate::k2::areas::AREA_FIELDS,
                &mut notices[first_notice..],
            );
        }
        // One finding per calendar row, naming every empty weekday.
        for r in &records.calendars {
            let empty: Vec<&str> = [
                "monday",
                "tuesday",
                "wednesday",
                "thursday",
                "friday",
                "saturday",
                "sunday",
            ]
            .into_iter()
            .filter(|day| r.row.get(day).is_some_and(|v| v.trim().is_empty()))
            .collect();
            let Some(&first) = empty.first() else {
                continue;
            };
            let days = empty.join(", ");
            let message = if empty.len() == 1 {
                format!("The '{first}' field is empty for service_id '{}'; weekday fields are required (0 or 1).", r.service_id)
            } else {
                format!("The {days} fields are empty for service_id '{}'; weekday fields are required (0 or 1).", r.service_id)
            };
            let first_notice = notices.len();
            require_nonempty(&r.row, first, "CAL_025", EntityType::Row,
                (!r.service_id.is_empty()).then(|| r.service_id.clone()), "calendar.txt", r.line,
                message, "Enter 0 or 1 for every day of the week.", notices, ctr);
            if empty.len() > 1 {
                for n in &mut notices[first_notice..] {
                    let details = n.details.get_or_insert_with(Default::default);
                    details.insert("empty_fields".to_string(), days.clone());
                    details.insert("message_variant".to_string(), "several_days".to_string());
                }
            }
        }
        for r in &records.fare_media {
            let first_notice = notices.len();
            require_nonempty(
                &r.row,
                "fare_media_id",
                "FMD_004",
                EntityType::Row,
                (!r.fare_media_id.is_empty()).then(|| r.fare_media_id.clone()),
                "fare_media.txt",
                r.line,
                "fare_media_id is required.".to_string(),
                "Give every fare media a unique fare_media_id.",
                notices,
                ctr,
            );
            crate::k2::common::add_row_fields(
                &r.row,
                crate::k2::fare_media::FARE_MEDIA_FIELDS,
                &mut notices[first_notice..],
            );
        }
        for r in &records.networks {
            let first_notice = notices.len();
            require_nonempty(
                &r.row,
                "network_id",
                "NET_004",
                EntityType::Row,
                (!r.network_id.is_empty()).then(|| r.network_id.clone()),
                "networks.txt",
                r.line,
                "network_id is required in networks.txt.".to_string(),
                "Give every network a unique network_id.",
                notices,
                ctr,
            );
            crate::k2::common::add_row_fields(
                &r.row,
                crate::k2::networks::NETWORK_FIELDS,
                &mut notices[first_notice..],
            );
        }
        for r in &records.rider_categories {
            let before = notices.len();
            require_nonempty(
                &r.row,
                "rider_category_id",
                "RCT_008",
                EntityType::Row,
                (!r.rider_category_id.is_empty()).then(|| r.rider_category_id.clone()),
                "rider_categories.txt",
                r.line,
                "rider_category_id is required.".to_string(),
                "Give every rider category a unique rider_category_id.",
                notices,
                ctr,
            );
            crate::k2::common::add_row_fields(
                &r.row,
                crate::k2::rider_categories::RIDER_CATEGORY_FIELDS,
                &mut notices[before..],
            );
        }
        // These records do not retain raw rows; K2 therefore carries the file-level
        // header metadata separately for the distinction described below.
        // K2 now carries file-level header metadata, so ARC_025 owns missing columns and
        // these K4 rules own only blank values in columns that are present.
        // No raw-row or RowMap copy is needed.
        let emit_empty = |cond: bool,
                          rule: &'static str,
                          file: &'static str,
                          field: &'static str,
                          line: u64,
                          msg: String,
                          fix: &'static str,
                          notices: &mut Vec<gtfs_core::Notice>,
                          ctr: &mut u32| {
            if cond {
                notices.push(notice(
                    ctr,
                    rule,
                    EntityType::Row,
                    None,
                    None,
                    file,
                    Some(line),
                    Some(field),
                    Some(String::new()),
                    Some("(non-empty)".to_string()),
                    msg,
                    fix,
                ));
            }
        };
        if records
            .location_groups_has_location_group_id
            .unwrap_or(true)
        {
            for r in &records.location_groups {
                emit_empty(
                    r.location_group_id.trim().is_empty(),
                    "XFL_032",
                    "location_groups.txt",
                    "location_group_id",
                    r.line,
                    "location_group_id is required in location_groups.txt.".to_string(),
                    "Give every location group a unique location_group_id.",
                    notices,
                    ctr,
                );
            }
        }
        for r in &records.location_group_stops {
            if records
                .location_group_stops_has_location_group_id
                .unwrap_or(true)
            {
                let before = notices.len();
                emit_empty(
                    r.location_group_id.trim().is_empty(),
                    "XFL_033",
                    "location_group_stops.txt",
                    "location_group_id",
                    r.line,
                    "location_group_id is required in location_group_stops.txt.".to_string(),
                    "Attach the row to a location_group_id.",
                    notices,
                    ctr,
                );
                // Planner context: the other side of the row.
                if notices.len() > before && !r.stop_id.trim().is_empty() {
                    if let Some(last) = notices.last_mut() {
                        last.details
                            .get_or_insert_with(Default::default)
                            .insert("stop_id".to_string(), r.stop_id.clone());
                    }
                }
            }
            if records.location_group_stops_has_stop_id.unwrap_or(true) {
                let before = notices.len();
                emit_empty(
                    r.stop_id.trim().is_empty(),
                    "XFL_034",
                    "location_group_stops.txt",
                    "stop_id",
                    r.line,
                    "stop_id is required in location_group_stops.txt.".to_string(),
                    "Attach the row to a stop_id.",
                    notices,
                    ctr,
                );
                // Planner context: the other side of the row.
                if notices.len() > before && !r.location_group_id.trim().is_empty() {
                    if let Some(last) = notices.last_mut() {
                        last.details
                            .get_or_insert_with(Default::default)
                            .insert("location_group_id".to_string(), r.location_group_id.clone());
                    }
                }
            }
        }
        for r in &records.stop_areas {
            let first_notice = notices.len();
            require_nonempty(
                &r.row,
                "area_id",
                "SAR_003",
                EntityType::Row,
                None,
                "stop_areas.txt",
                r.line,
                "area_id is required in stop_areas.txt.".to_string(),
                "Attach the row to an area_id.",
                notices,
                ctr,
            );
            require_nonempty(
                &r.row,
                "stop_id",
                "SAR_004",
                EntityType::Row,
                None,
                "stop_areas.txt",
                r.line,
                "stop_id is required in stop_areas.txt.".to_string(),
                "Attach the row to a stop_id.",
                notices,
                ctr,
            );
            crate::k2::common::add_row_fields(
                &r.row,
                crate::k2::stop_areas::STOP_AREA_FIELDS,
                &mut notices[first_notice..],
            );
        }
        for r in &records.timeframes {
            let before = notices.len();
            require_nonempty(
                &r.row,
                "service_id",
                "TFR_008",
                EntityType::Row,
                (!r.timeframe_group_id.is_empty()).then(|| r.timeframe_group_id.clone()),
                "timeframes.txt",
                r.line,
                "service_id is required in timeframes.txt.".to_string(),
                "Attach every timeframe to a service_id defined in the calendar.",
                notices,
                ctr,
            );
            crate::k2::common::add_row_fields(
                &r.row,
                crate::k2::timeframes::TIMEFRAME_FIELDS,
                &mut notices[before..],
            );
        }
    }

    // PTH_030: when a platform's boarding areas are modeled, pathways connect to the BOARDING
    // AREAS; the spec adds: "In such cases, the platform must not have pathways assigned."
    //
    // The graph code TOLERATES nested modeling (`k6_analytics.rs` PTH_012, accessibility from
    // a child node) but does not MEASURE the prohibition. No corpus example exists — the feared
    // noise is not occurring, so the rule is proven with a synthetic fixture.
    {
        let mut has_boarding_area: HashSet<&str> = HashSet::new();
        for rec in &records.stops {
            if rec.location_type == Some(4) {
                if let Some(parent) = rec.row.get("parent_station") {
                    if !parent.trim().is_empty() {
                        has_boarding_area.insert(parent.trim());
                    }
                }
            }
        }
        if !has_boarding_area.is_empty() {
            for rec in &records.pathways {
                for (field, stop_id) in [
                    ("from_stop_id", rec.from_stop_id.as_str()),
                    ("to_stop_id", rec.to_stop_id.as_str()),
                ] {
                    if !has_boarding_area.contains(stop_id) {
                        continue;
                    }
                    notices.push(notice(
                        ctr, "PTH_030", EntityType::Row,
                        Some(rec.pathway_id.clone()), Some(rec.pathway_id.clone()),
                        "pathways.txt", Some(rec.line), Some(field),
                        Some(stop_id.to_string()), None,
                        format!(
                            "pathway '{}' links to platform {field}='{stop_id}', but that platform has boarding areas — pathways must link to the boarding areas.",
                            rec.pathway_id
                        ),
                        "Connect the pathway to the platform's boarding area (location_type=4).",
                    ));
                }
            }
        }
    }

    // PTH_031: the SECOND BRANCH of the same spec sentence — a stop with `stop_access=1` also
    // CANNOT be a pathway endpoint. `stop_access=1` means "the stop is directly accessible
    // from the street; produce directions independent of the station's entrances/pathways";
    // connecting a pathway contradicts itself. Until 2026-08-06 this was marked "out of scope",
    // but PTH_031 measures the direct-access contradiction at the pathway endpoint.
    {
        for rec in &records.pathways {
            for (field, stop_id) in [
                ("from_stop_id", rec.from_stop_id.as_str()),
                ("to_stop_id", rec.to_stop_id.as_str()),
            ] {
                let Some(&sidx) = map.stops.get(stop_id) else {
                    continue;
                };
                let stop = &records.stops[sidx];
                // `stop_access` is meaningful only on platforms/stops (the spec makes it
                // Conditionally Forbidden on stations, entrances, generic nodes, and boarding
                // areas) → do not inspect it outside location_type 0/empty; STP_026 owns that error.
                if matches!(stop.location_type, None | Some(0)) && stop.stop_access == Some(1) {
                    notices.push(notice(
                        ctr,
                        "PTH_031",
                        EntityType::Pathway,
                        Some(rec.pathway_id.clone()),
                        Some(rec.pathway_id.clone()),
                        "pathways.txt",
                        Some(rec.line),
                        Some(field),
                        Some(stop_id.to_string()),
                        Some("stop_access ≠ 1".to_string()),
                        format!(
                            "{field} '{stop_id}' is marked stop_access=1 (reached directly from the street); such a stop cannot be a pathway endpoint.",
                        ),
                        "Set the stop stop_access to 0, or remove this pathway record.",
                    ));
                }
                if stop.location_type == Some(1) {
                    notices.push(notice(
                        ctr,
                        "PTH_026",
                        EntityType::Pathway,
                        Some(rec.pathway_id.clone()),
                        Some(rec.pathway_id.clone()),
                        "pathways.txt",
                        Some(rec.line),
                        Some(field),
                        Some(stop_id.to_string()),
                        Some("location_type 0, 2, 3 or 4".to_string()),
                        format!(
                            "{field} '{stop_id}' is a station (location_type=1); a pathway endpoint must be a platform, entrance/exit, generic node or boarding area.",
                        ),
                        "Reference a platform (location_type=0), entrance/exit (2), generic node (3) or boarding area (4) instead of a station.",
                    ));
                }
            }
        }
    }

    // SHP_019: shape is referenced by trip(s), but none of those trips has stop_times.
    {
        // shape_id → list of referencing trip_id values.
        let mut shape_to_trips: HashMap<&str, Vec<&str>> = HashMap::new();
        for trip in &records.trips {
            if let Some(sid) = ti_xfl.shape_id(trip) {
                if !sid.is_empty() {
                    shape_to_trips
                        .entry(sid)
                        .or_default()
                        .push(trip.trip_id.as_str());
                }
            }
        }

        let orphan_shapes: Vec<(&str, usize)> = shape_to_trips
            .iter()
            .filter(|(_, trip_ids)| trip_ids.iter().all(|tid| !trips_in_stm.contains(*tid)))
            .map(|(shape_id, trip_ids)| (*shape_id, trip_ids.len()))
            .collect();
        // A separate `records.shapes.iter().find(..)` scan for each shape cost shape-point ×
        // orphan-shape count (mdb-992: ~3.3 s of K4's 7.8 s). Collect first lines in one pass;
        // like `find`, preserve the first matching point.
        let mut first_line: HashMap<&str, u64> = HashMap::new();
        if !orphan_shapes.is_empty() {
            let wanted: HashSet<&str> = orphan_shapes.iter().map(|(sid, _)| *sid).collect();
            for sp in &records.shapes {
                let sid = records.shape_interns.id(sp);
                if wanted.contains(sid) {
                    first_line.entry(sid).or_insert_with(|| sp.line_u64());
                }
            }
        }

        for (shape_id, trip_count) in orphan_shapes {
            let line = first_line.get(shape_id).copied();
            let mut n019 = notice(
                ctr,
                "SHP_019",
                EntityType::Shape,
                Some((*shape_id).to_string()),
                Some((*shape_id).to_string()),
                "shapes.txt",
                line,
                Some("shape_id"),
                Some(format!("{trip_count}")),
                None,
                format!(
                    "Shape '{}' is referenced by {} trips but none of these trips has stop_times records.",
                    shape_id, trip_count
                ),
                "Add stop_times records to the referenced trips or remove the shape and trip records.",
            );
            // Planner context: the trips without stop times (first few, sorted).
            if let Some(trip_ids) = shape_to_trips.get(shape_id) {
                let mut ids: Vec<&str> = trip_ids.to_vec();
                ids.sort_unstable();
                ids.truncate(SHP019_TRIPS);
                n019.details
                    .get_or_insert_with(Default::default)
                    .insert("trip_ids".to_string(), ids.join(","));
            }
            notices.push(n019);
        }
    }

    // XFL_006: service_ids with only exception_type=2 in calendar_dates and absent from calendar.txt.
    {
        let cal_services: HashSet<&str> = records
            .calendars
            .iter()
            .map(|c| c.service_id.as_str())
            .collect();
        let added_services: HashSet<&str> = records
            .calendar_dates
            .added
            .keys()
            .map(|s| s.as_str())
            .collect();
        // removed.keys() = services with at least one type=2 record (valid date or not)
        let bad: HashSet<&str> = records
            .calendar_dates
            .removed
            .keys()
            .map(|s| s.as_str())
            .filter(|sid| !cal_services.contains(*sid) && !added_services.contains(*sid))
            .collect();
        if !bad.is_empty() {
            // 🔴 `bad` is a HashSet: its order varies by process. Without sorting, the same feed
            // produced a DIFFERENT message/observed_value on every run in the same binary — measured
            // (`mdb-2280`, three runs, three orders). Corpus comparisons, golden output, and the
            // user-facing report were affected. Neighboring rules already sort (FRL zone list
            // `sort_unstable`, AGN_017 `langs.sort()`, `join_capped` BTreeSet).
            let mut bad_list: Vec<&str> = bad.into_iter().collect();
            bad_list.sort_unstable();
            notices.push(notice(
                ctr,
                "XFL_006",
                EntityType::Service,
                None,
                None,
                "calendar_dates.txt",
                None,
                Some("service_id"),
                Some(bad_list.join(", ")),
                None,
                format!(
                    "service_ids that have only exception_type=2 (removed) records in calendar_dates.txt and are not defined in calendar.txt: {}. These services can never be active.",
                    bad_list.join(", ")
                ),
                "Add exception_type=1 records in calendar_dates.txt or define the service in calendar.txt.",
            ));
        }
    }

    // XFL_012: route has trips, but none of its trips has a stop_times record.
    {
        let mut route_trip_ids: HashMap<&str, Vec<&str>> = HashMap::new();
        for t in &records.trips {
            if !ti_xfl.route_id(t).is_empty() && !t.trip_id.is_empty() {
                route_trip_ids
                    .entry(ti_xfl.route_id(t))
                    .or_default()
                    .push(t.trip_id.as_str());
            }
        }
        for rec in &records.routes {
            if rec.route_id.is_empty() {
                continue;
            }
            if let Some(trip_ids) = route_trip_ids.get(rec.route_id.as_str()) {
                if !trip_ids.is_empty() && trip_ids.iter().all(|tid| !trips_in_stm.contains(*tid)) {
                    notices.push(notice(
                        ctr,
                        "XFL_012",
                        EntityType::Route,
                        Some(rec.route_id.clone()),
                        Some(rec.route_id.clone()),
                        "routes.txt",
                        Some(rec.line),
                        Some("route_id"),
                        Some(rec.route_id.clone()),
                        None,
                        format!(
                            "No trip of route_id '{}' has stop_times.txt records; the route does not actually run.",
                            rec.route_id
                        ),
                        "Add stop_times records to this route's trips or remove the route.",
                    ));
                }
            }
        }
    }

    // XFL_013: shape_id is used in both outbound and inbound directions.
    // Add each direction's route (route_id), service calendar (service_id), and first departure
    // time to the message; list all distinct route/calendar/trip combinations (cap departures at
    // 6, language-neutral "(+N)").
    {
        #[derive(Default)]
        struct DirInfo {
            routes: BTreeSet<String>,
            services: BTreeSet<String>,
            deps: BTreeSet<String>,
        }
        // Language-neutral join: "a, b, c (+N)" — the suffix is language-independent (safe for en/ja details).
        fn join_capped(set: &BTreeSet<String>, cap: usize) -> String {
            if set.is_empty() {
                return "—".to_string();
            }
            let n = set.len();
            let shown = set.iter().take(cap).cloned().collect::<Vec<_>>().join(", ");
            if n > cap {
                format!("{shown} (+{})", n - cap)
            } else {
                shown
            }
        }

        // shape_id → (outbound, inbound) details.
        let mut shapes: HashMap<&str, (DirInfo, DirInfo)> = HashMap::new();
        let mut directions: FxHashMap<&str, u8> = FxHashMap::default();
        for t in &records.trips {
            if let (Some(shape), Some(d @ 0..=1)) = (ti_xfl.shape_id(t), t.direction_id) {
                *directions.entry(shape).or_default() |= 1 << d;
            }
        }
        for t in &records.trips {
            let shape_id = match ti_xfl.shape_id(t).filter(|s| !s.is_empty()) {
                Some(s) => s,
                None => continue,
            };
            let dir = match t.direction_id {
                Some(0) => 0u32,
                Some(1) => 1u32,
                _ => continue,
            };
            if directions.get(shape_id) != Some(&3) {
                continue;
            }
            let entry = shapes.entry(shape_id).or_default();
            let info = if dir == 0 { &mut entry.0 } else { &mut entry.1 };
            if !ti_xfl.route_id(t).is_empty() {
                info.routes.insert(ti_xfl.route_id(t).to_string());
            }
            if !ti_xfl.service_id(t).is_empty() {
                info.services.insert(ti_xfl.service_id(t).to_string());
            }
            if let Some(dep) = records
                .stop_times_index
                .sorted_stops(&t.trip_id)
                .and_then(|s| s.first())
                .and_then(|st| st.departure_time())
                .map(|(h, m, _)| format!("{h:02}:{m:02}"))
            {
                info.deps.insert(dep);
            }
        }

        let mut shape_ids: Vec<&str> = shapes.keys().copied().collect();
        shape_ids.sort_unstable();
        for shape_id in shape_ids {
            let (d0, d1) = &shapes[shape_id];
            let has0 = !d0.routes.is_empty() || !d0.services.is_empty() || !d0.deps.is_empty();
            let has1 = !d1.routes.is_empty() || !d1.services.is_empty() || !d1.deps.is_empty();
            if !(has0 && has1) {
                continue;
            }

            let fwd_routes = join_capped(&d0.routes, 5);
            let fwd_services = join_capped(&d0.services, 5);
            let fwd_deps = join_capped(&d0.deps, 6);
            let bwd_routes = join_capped(&d1.routes, 5);
            let bwd_services = join_capped(&d1.services, 5);
            let bwd_deps = join_capped(&d1.deps, 6);

            let mut details: std::collections::BTreeMap<String, String> =
                std::collections::BTreeMap::new();
            details.insert("fwd_routes".into(), fwd_routes.clone());
            details.insert("fwd_services".into(), fwd_services.clone());
            details.insert("fwd_deps".into(), fwd_deps.clone());
            details.insert("bwd_routes".into(), bwd_routes.clone());
            details.insert("bwd_services".into(), bwd_services.clone());
            details.insert("bwd_deps".into(), bwd_deps.clone());

            let mut n = notice(
                ctr,
                "XFL_013",
                EntityType::Shape,
                Some(shape_id.to_string()),
                Some(shape_id.to_string()),
                "trips.txt",
                None,
                Some("shape_id"),
                Some(shape_id.to_string()),
                None,
                format!(
                    "shape_id '{shape_id}' is used by both outbound (direction 0) and inbound (direction 1) trips. Outbound → route {fwd_routes}, calendar {fwd_services}, departure {fwd_deps}; Inbound → route {bwd_routes}, calendar {bwd_services}, departure {bwd_deps}.",
                ),
                "Define a separate shape_id for each travel direction.",
            );
            n.details = Some(details.into());
            notices.push(n);
        }
    }
    // TRN_016: a `field_value`-form translation matches no record.
    //
    // Spec: "The field must have exactly the value defined in field_value." This form matches
    // by VALUE instead of `record_id`; without a matching row the translation silently has no
    // effect (the producer thinks it translated something). `XFL_014` covers only the `record_id` branch.
    //
    // Scope: in addition to tables carrying raw `row`, check trips and stop_times from their
    // typed/indexed values. No raw-row copy is kept: use intern tables for trips, and the
    // stop_headsign side map plus CompactStopTime index for stop_times.
    //
    // ⚠️ If `field_name` is NOT A COLUMN in the target file, do not count it here — that is
    // `TRN_002`'s violation ("field_name is invalid for this table"). Without this distinction,
    // measurement produced 2,546 false findings in one feed.
    {
        let mut unmatched: Vec<String> = Vec::new();
        // (table, field) → value set. The same pair occurs in multiple translation rows;
        // build the set once, then answer subsequent queries in O(1).
        let mut value_cache: HashMap<(&str, &str), Option<HashSet<&str>>> = HashMap::new();
        for rec in &records.translations {
            let Some(want) = rec.field_value.as_deref().filter(|v| !v.is_empty()) else {
                continue;
            };
            if rec.record_id.as_deref().is_some_and(|r| !r.is_empty()) {
                continue; // `record_id` form → XFL_014's scope.
            }
            let field = rec.field_name.as_str();
            if field.is_empty() {
                continue;
            }
            let table = rec.table_name.as_str();
            let entry = value_cache
                .entry((table, field))
                .or_insert_with(|| translation_target_values(records, table, field));
            let Some(values) = entry.as_ref() else {
                continue; // file absent, column absent, or unsupported table.
            };
            if !values.contains(want) {
                unmatched.push(format!("{table}.{field}={want}"));
            }
        }
        if !unmatched.is_empty() {
            unmatched.sort_unstable();
            unmatched.dedup();
            let total = unmatched.len();
            let sample: Vec<&str> = unmatched.iter().take(5).map(String::as_str).collect();
            let examples = sample.join(", ");
            let mut n = notice(
                ctr,
                "TRN_016",
                EntityType::Feed,
                None,
                None,
                "translations.txt",
                None,
                Some("field_value"),
                Some(total.to_string()),
                None,
                format!(
                    "The 'field_value' of {total} translation records matches no row of the target file — these translations are not applied. Example: {examples}."
                ),
                "Match field_value exactly to the real content of the target field, including leading/trailing spaces and letter case.",
            );
            // 🔴 EXAMPLES ALSO GO INTO `details` (run-17 review, 2026-09-12).
            // Localization keeps ONE template per rule and en/fr/ja templates printed only the
            // COUNT: a Japanese producer with 3,013 dead translations could not see where to
            // start in its own language. The Turkish message's "Example: …" list existed nowhere
            // else — without `details`, its trail was lost. `i18n.rs::resolve` checks `details`
            // first, so templates can resolve the same list through `{examples}`.
            let mut details: BTreeMap<String, String> = BTreeMap::new();
            details.insert("examples".to_string(), examples);
            details.insert("unmatched_values".to_string(), total.to_string());
            n.details = Some(details.into());
            notices.push(n);
        }
    }

    // XFL_014: translated record was deleted or is undefined (dangling translation feed summary).
    {
        let mut bad_keys: HashSet<String> = HashSet::new();
        let extra_ids = translation_extra_record_ids(records);
        for rec in &records.translations {
            if let Some(ref rid) = rec.record_id {
                if rid.is_empty() {
                    continue;
                }
                let table = rec.table_name.as_str();
                let exists =
                    translation_record_exists(records, availability, map, &extra_ids, table, rid)
                        .unwrap_or(true);
                if !exists {
                    bad_keys.insert(format!("{}:{}", rec.table_name, rid));
                }
            }
        }
        if !bad_keys.is_empty() {
            let mut bad_list: Vec<&str> = bad_keys.iter().map(String::as_str).collect();
            bad_list.sort_unstable();
            notices.push(notice(
                ctr,
                "XFL_014",
                EntityType::Feed,
                None,
                None,
                "translations.txt",
                None,
                Some("record_id"),
                Some(bad_list.join(", ")),
                None,
                format!(
                    "Translations in translations.txt referring to deleted or undefined records: {}.",
                    bad_list.join(", ")
                ),
                "Remove the translation rows or re-add the referenced records.",
            ));
            mark_whitespace_summary(notices, records, &bad_list, "translations.txt");
        }
    }

    // XFL_015: attribution reference errors, feed-level summary.
    {
        let mut bad_refs: HashSet<String> = HashSet::new();
        let read = |table: &str| crate::recovery::table_fully_read(records, availability, table);
        let (agencies_read, routes_read, trips_read) = (read("agency"), read("routes"), read("trips"));
        for rec in &records.attributions {
            if let Some(ref aid) = rec.agency_id {
                if agencies_read && !map.agencies.contains_key(aid.as_str()) {
                    bad_refs.insert(format!("agency_id:{aid}"));
                }
            }
            if let Some(ref rid) = rec.route_id {
                if routes_read && !map.routes.contains_key(rid.as_str()) {
                    bad_refs.insert(format!("route_id:{rid}"));
                }
            }
            if let Some(ref tid) = rec.trip_id {
                if trips_read && !map.trips.contains_key(tid.as_str()) {
                    bad_refs.insert(format!("trip_id:{tid}"));
                }
            }
        }
        if !bad_refs.is_empty() {
            let mut bad_list: Vec<&str> = bad_refs.iter().map(String::as_str).collect();
            bad_list.sort_unstable();
            notices.push(notice(
                ctr,
                "XFL_015",
                EntityType::Feed,
                None,
                None,
                "attributions.txt",
                None,
                None,
                Some(bad_list.join(", ")),
                None,
                format!(
                    "Invalid references in attributions.txt: {}.",
                    bad_list.join(", ")
                ),
                "Fix the agency_id, route_id and trip_id references in attributions.txt.",
            ));
            mark_whitespace_summary(notices, records, &bad_list, "attributions.txt");
        }
    }

    // XFL_016: translations with table_name=feed_info require feed_info.txt.
    {
        let has_feed_info_trn = records
            .translations
            .iter()
            .any(|r| r.table_name == "feed_info");
        if has_feed_info_trn && records.feed_info.is_empty() {
            notices.push(notice(
                ctr,
                "XFL_016",
                EntityType::Feed,
                None,
                None,
                "translations.txt",
                None,
                Some("table_name"),
                Some("feed_info".to_string()),
                None,
                "translations.txt has table_name='feed_info' records but feed_info.txt is missing.".to_string(),
                "Add feed_info.txt or remove the translation rows referencing feed_info.",
            ));
        }
    }

    // XFL_031: shared identity namespace collision (GTFS-Flex).
    // Spec (location_groups.location_group_id): "ID must be unique across all stops.stop_id,
    // locations.geojson id, and location_groups.location_group_id values." The three files share
    // ONE namespace. A colliding ID makes the `stop_times.location_id` /
    // `stop_times.location_group_id` reference ambiguous: consumers cannot know which entity
    // to inspect. Emit ONE notice per colliding ID (source pairs are in the message).
    {
        let stop_ids: std::collections::HashSet<&str> = records
            .stops
            .iter()
            .map(|s| s.stop_id.as_str())
            .filter(|s| !s.is_empty())
            .collect();
        // Determinism: sets are unordered → collect collisions in sorted order.
        let mut clashes: Vec<(String, &'static str)> = Vec::new();
        for lg in &records.location_groups {
            let id = lg.location_group_id.as_str();
            if id.is_empty() {
                continue;
            }
            if stop_ids.contains(id) {
                clashes.push((id.to_string(), "stops.stop_id"));
            } else if map.geojson_location_ids.contains(id) {
                clashes.push((id.to_string(), "locations.geojson id"));
            }
        }
        for gid in &map.geojson_location_ids {
            if stop_ids.contains(gid.as_str()) {
                clashes.push((gid.clone(), "stops.stop_id (with locations.geojson id)"));
            }
        }
        clashes.sort();
        clashes.dedup();
        for (id, other) in clashes {
            let source = if other.starts_with("stops") {
                "stop"
            } else {
                "location"
            };
            notices.push(notice(
                ctr, "XFL_031", EntityType::Row,
                Some(id.clone()), Some(id.clone()),
                "location_groups.txt", None, Some("location_group_id"),
                Some(id.clone()), None,
                format!("ID '{id}' conflicts with '{other}' — stop_id, locations.geojson id and location_group_id share one namespace."),
                "Rename one of the clashing IDs; every ID must be unique across these three sources.",
            ));
            // Planner context: which kind of record shares the code.
            if let Some(last) = notices.last_mut() {
                last.details
                    .get_or_insert_with(Default::default)
                    .insert("clashes_with".to_string(), source.to_string());
            }
        }
    }

    // XFL_019: routes.network_id is used together with a separate network file → conflict.
    // Spec (routes.network_id): "Conditionally Forbidden: Forbidden if the route_networks.txt
    // OR networks.txt file exists." Previously only the route_networks.txt branch was checked;
    // using networks.txt was equally forbidden but went undetected.
    if records.has_route_networks_file || records.has_networks_file {
        let has_route_network_id = records
            .routes
            .iter()
            .any(|r| r.network_id.as_deref().is_some_and(|n| !n.is_empty()));
        if has_route_network_id {
            // Planner context: how many routes carry a network code, with the first few.
            let mut with_network: Vec<&str> = records
                .routes
                .iter()
                .filter(|r| r.network_id.as_deref().is_some_and(|n| !n.is_empty()))
                .map(|r| r.route_id.as_str())
                .collect();
            with_network.sort_unstable();
            let other = if records.has_route_networks_file {
                "route_networks.txt"
            } else {
                "networks.txt"
            };
            // The ANCHOR is `routes.txt`, not the separate network file (2026-08-01, WP-3):
            // the forbidden item is the `routes.network_id` column; the PRESENCE of
            // networks.txt/route_networks.txt is legitimate. Attaching the notice to that file
            // sent users somewhere other than the fix and made the spec ledger show
            // `routes.txt:network_id` as "not measured". The conflicting file name is already in the message.
            notices.push(notice(
                ctr,
                "XFL_019",
                EntityType::Feed,
                None,
                None,
                "routes.txt",
                None,
                Some("network_id"),
                None,
                None,
                format!("routes.txt defines network_id AND the {other} file also exists — the network is defined in two places."),
                "Define the network assignment in only one place: either routes.txt network_id or networks.txt/route_networks.txt.",
            ));
            if let Some(last) = notices.last_mut() {
                let d = last.details.get_or_insert_with(Default::default);
                d.insert("route_count".to_string(), with_network.len().to_string());
                d.insert(
                    "example_routes".to_string(),
                    with_network
                        .iter()
                        .take(10)
                        .copied()
                        .collect::<Vec<_>>()
                        .join(","),
                );
            }
        }
    }

}

/// Field-value set in TRN_016's target table. `None` = file absent or `field` is NOT A COLUMN
/// in that file (that violation belongs to `TRN_002`).
///
/// ⚠️ Build the set ONCE per `(table, field)` pair, not once per translation. Previously every
/// translation scanned the target table end to end and the `has_field` check performed a second
/// full scan. Measurement (`mdb-865`: 776,265 translation rows, 907 MB `stop_times.txt`):
/// K4 took 98,420 ms, of which 97,237 ms was only the `stop_times` branch; disabling it reduced
/// K4 to 1,183 ms. The set reduces scans from `translations × rows` to `rows`.
fn translation_target_values<'a>(
    records: &'a EntityRecords,
    table: &str,
    field: &str,
) -> Option<HashSet<&'a str>> {
    fn from_rows<'b, T>(
        items: &'b [T],
        row_of: impl Fn(&'b T) -> &'b RowMap,
        field: &str,
    ) -> Option<HashSet<&'b str>> {
        // Column presence is read from the first row; headers do not change per row.
        row_of(items.first()?).get(field)?;
        Some(
            items
                .iter()
                .filter_map(|it| row_of(it).get(field))
                .collect(),
        )
    }

    match table {
        "agency" => from_rows(&records.agencies, |r| &r.row, field),
        "stops" => from_rows(&records.stops, |r| &r.row, field),
        "routes" => from_rows(&records.routes, |r| &r.row, field),
        "levels" => from_rows(&records.levels, |r| &r.row, field),
        "pathways" => from_rows(&records.pathways, |r| &r.row, field),
        "calendar" => from_rows(&records.calendars, |r| &r.row, field),
        // Keep a column list plus values instead of raw rows; semantics match `from_rows`.
        "fare_attributes" => {
            records.fare_attributes.first()?.raw_field(field)?;
            Some(
                records
                    .fare_attributes
                    .iter()
                    .filter_map(|f| f.raw_field(field))
                    .collect(),
            )
        }
        "feed_info" => from_rows(&records.feed_info, |r| &r.row, field),
        // trips does not retain raw rows; read values from the intern tables.
        "trips" => {
            let interns = &records.trip_interns;
            let has_field = match field {
                "trip_headsign" => interns.has_headsign_field || interns.headsigns.len() > 1,
                "trip_short_name" => interns.has_short_name_field || interns.short_names.len() > 1,
                "jp_trip_desc" => {
                    interns.has_jp_trip_desc_field || !interns.jp_descriptions.is_empty()
                }
                _ => false,
            };
            if records.trips.is_empty() || !has_field {
                return None;
            }
            Some(
                records
                    .trips
                    .iter()
                    .filter_map(|t| match field {
                        "trip_headsign" => interns.headsign(t),
                        "trip_short_name" => interns.short_name(t),
                        "jp_trip_desc" => interns.jp_trip_desc(t),
                        _ => None,
                    })
                    .collect(),
            )
        }
        // stop_times also does not retain raw rows; collect from the `stop_headsign` side map
        // and typed records. Scan both paths because streaming (CompactStopTime) and in-memory
        // (StopTimeRecord) branches can expose different populated values in the same feed.
        "stop_times" => {
            if field != "stop_headsign" {
                return None;
            }
            let index = &records.stop_times_index;
            let has_field = index.has_stop_headsign_field
                || !index.stop_headsigns.is_empty()
                || records
                    .stop_times
                    .iter()
                    .any(|st| st.stop_headsign.is_some());
            if !has_field {
                return None;
            }
            let mut values: HashSet<&str> = index
                .stop_headsigns
                .texts()
                .iter()
                .map(smol_str::SmolStr::as_str)
                .collect();
            values.extend(
                records
                    .stop_times
                    .iter()
                    .filter_map(|st| st.stop_headsign.as_deref()),
            );
            if values.is_empty() && index.rows.is_empty() && records.stop_times.is_empty() {
                return None;
            }
            Some(values)
        }
        _ => None, // unsupported table → silent
    }
}

fn station_context<'a>(
    stop_id: &'a str,
    stop_parent: &HashMap<&str, &'a str>,
    stop_loc: &HashMap<&str, Option<u32>>,
) -> Option<&'a str> {
    // Resolve the parent_station chain to the TOP station. In nested modeling
    // (boarding area → platform → station), the direct parent is an intermediate level;
    // PTH_014's station-boundary comparison must use the top station, or pathways within
    // one station produce false KRİTİK findings (#49, mdb-3127 Santiago Metro 966 FP).
    let mut cur = stop_id;
    for _ in 0..8 {
        match stop_parent.get(cur) {
            Some(&parent) => cur = parent, // move up one level
            None => {
                if cur == stop_id {
                    // No parent: only the station itself (lt=1) provides context.
                    return if stop_loc.get(cur).is_some_and(|t| *t == Some(1)) {
                        Some(cur)
                    } else {
                        None
                    };
                }
                return Some(cur); // top of the chain (highest ancestor without a parent)
            }
        }
    }
    Some(cur) // cycle guard (broken/circular parent chain)
}

// ── STM_060: simultaneous geojson region + window + behavior overlap in one trip ──
//
// Spec (`stop_times.txt` prose): *"Simultaneous overlap of locations.geojson id
// geometry, start/end_pickup_drop_off_window time, and pickup_type or drop_off_type
// between two or more stop_times.txt records with the same trip_id is forbidden."*
//
// ALL THREE conditions must hold — if any one fails, there is NO violation:
//   1. the two records' geojson regions share AREA
//   2. the `[start, end)` windows intersect IN TIME
//   3. both offer pickup OR both offer drop-off (behavior overlap)
//
// "Intersect in space" means SHARED AREA. Neighbouring zones share a border, which is how service
// areas are normally drawn: mdb-2052 had 3 findings on four zones with no common area at all. The
// earlier test asked whether one vertex of a ring lies in the other, and a vertex on the border
// counted as inside.

/// Below this the shared area is rounding of the coordinates, not an overlap.
const MIN_SHARED_AREA_M2: f64 = 1.0;

/// The area two polygons (outer ring first, then holes) have in common, in square metres.
///
/// The plane is cut into horizontal bands at every vertex and every crossing. No edges cross
/// inside a band, so the shared width at its middle times its height is its exact shared area.
fn shared_area_m2(a: &[Vec<(f64, f64)>], b: &[Vec<(f64, f64)>]) -> f64 {
    type Edge = ((f64, f64), (f64, f64));
    // Horizontal edges do not bound a band sideways.
    let edges = |polygon: &[Vec<(f64, f64)>]| -> Vec<Edge> {
        polygon
            .iter()
            .flat_map(|ring| (0..ring.len()).map(move |i| (ring[i], ring[(i + 1) % ring.len()])))
            .filter(|(p, q)| p.1 != q.1)
            .collect()
    };
    let (ea, eb) = (edges(a), edges(b));
    let range = |edges: &[Edge]| {
        edges.iter().fold((f64::MAX, f64::MIN), |(lo, hi), (p, q)| {
            (lo.min(p.1.min(q.1)), hi.max(p.1.max(q.1)))
        })
    };
    let (ra, rb) = (range(&ea), range(&eb));
    let (lo, hi) = (ra.0.max(rb.0), ra.1.min(rb.1));
    if lo >= hi {
        return 0.0;
    }
    let mut cuts: Vec<f64> = ea
        .iter()
        .chain(&eb)
        .flat_map(|(p, q)| [p.1, q.1])
        .filter(|y| (lo..=hi).contains(y))
        .collect();
    for &(p, q) in &ea {
        for &(r, s) in &eb {
            let apart = p.1.max(q.1) < r.1.min(s.1)
                || r.1.max(s.1) < p.1.min(q.1)
                || p.0.max(q.0) < r.0.min(s.0)
                || r.0.max(s.0) < p.0.min(q.0);
            if !apart && crate::k1_parse::segments_cross(p, q, r, s) {
                let (dx, dy, ex, ey) = (q.0 - p.0, q.1 - p.1, s.0 - r.0, s.1 - r.1);
                let t = ((r.0 - p.0) * ey - (r.1 - p.1) * ex) / (dx * ey - dy * ex);
                cuts.push(p.1 + t * dy);
            }
        }
    }
    cuts.sort_unstable_by(f64::total_cmp);
    cuts.dedup();
    // The x values at which `y` enters and leaves the polygon, in pairs; a hole is left out.
    let spans = |edges: &[Edge], y: f64, xs: &mut Vec<f64>| {
        xs.clear();
        xs.extend(
            edges
                .iter()
                .filter(|(p, q)| (p.1 > y) != (q.1 > y))
                .map(|(p, q)| p.0 + (y - p.1) * (q.0 - p.0) / (q.1 - p.1)),
        );
        xs.sort_unstable_by(f64::total_cmp);
    };
    const M_PER_DEGREE: f64 = 111_195.0;
    let (mut xa, mut xb) = (Vec::new(), Vec::new());
    let mut shared_m2 = 0.0;
    for band in cuts.windows(2) {
        let y = (band[0] + band[1]) / 2.0;
        spans(&ea, y, &mut xa);
        spans(&eb, y, &mut xb);
        let (mut i, mut j, mut width) = (0, 0, 0.0);
        while i + 1 < xa.len() && j + 1 < xb.len() {
            width += (xa[i + 1].min(xb[j + 1]) - xa[i].max(xb[j])).max(0.0);
            if xa[i + 1] < xb[j + 1] {
                i += 2;
            } else {
                j += 2;
            }
        }
        shared_m2 += width * y.to_radians().cos() * (band[1] - band[0]) * M_PER_DEGREE * M_PER_DEGREE;
    }
    shared_m2
}

fn geoms_overlap(
    g1: &crate::k1_parse::LocationGeometry,
    g2: &crate::k1_parse::LocationGeometry,
) -> bool {
    // bbox prefilter — never start the O(n·m) scan for disjoint boxes.
    let (a, b) = (g1.bbox, g2.bbox);
    if a.2 < b.0 || b.2 < a.0 || a.3 < b.1 || b.3 < a.1 {
        return false;
    }
    let shares = |p1: &Vec<_>, p2: &Vec<_>| shared_area_m2(p1, p2) > MIN_SHARED_AREA_M2;
    g1.polygons.iter().any(|p1| g2.polygons.iter().any(|p2| shares(p1, p2)))
}

fn secs(t: (u32, u32, u32)) -> u32 {
    t.0 * 3600 + t.1 * 60 + t.2
}

fn check_flex_zone_overlap(
    records: &EntityRecords,
    map: &EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    if map.geojson_geometries.is_empty() {
        return;
    }
    // ⚠️ NOT `records.stop_times`, but `stop_times_index` — after #38 streaming, the Vec is
    // EMPTY in PRODUCTION (as the comment at the start of K4 says). The first implementation
    // scanned the Vec and silently never fired on real feeds; the test exposed it.
    //
    // `flex_map` is empty in ~99% of feeds → scanning never starts for those feeds.
    let idx = &records.stop_times_index;
    if idx.flex_map.is_empty() {
        return;
    }
    // (location_id, window start, window end, offers pickup, offers drop-off, line, stop_sequence)
    type FlexWindow<'a> = (&'a str, u32, u32, bool, bool, u64, Option<u32>);
    type FlexWindowsByTrip<'a> = HashMap<&'a str, Vec<FlexWindow<'a>>>;
    let mut by_trip: FlexWindowsByTrip<'_> = HashMap::new();
    for (trip_id, stops) in idx.iter_trips() {
        for st in stops {
            let Some(f) = idx.flex_of(st) else { continue };
            let (Some(loc), Some(s), Some(e)) = (
                f.location_id.as_deref(),
                f.start_pickup_drop_off_window,
                f.end_pickup_drop_off_window,
            ) else {
                continue;
            };
            if !map.geojson_geometries.contains_key(loc) {
                continue; // undefined ID → XFL_025's scope
            }
            // pickup_type/drop_off_type: 1 = "none". An empty field means the service IS offered.
            by_trip.entry(trip_id.as_str()).or_default().push((
                loc,
                secs(s),
                secs(e),
                f.pickup_type != Some(1),
                f.drop_off_type != Some(1),
                st.line_u64(),
                st.stop_sequence(),
            ));
        }
    }

    // HashMap iteration is nondeterministic → sort the keys.
    let mut trips: Vec<&str> = by_trip.keys().copied().collect();
    trips.sort_unstable();
    // Trips of one line use the same zones: each pair is measured once.
    let mut shared: HashMap<(&str, &str), bool> = HashMap::new();
    for trip in trips {
        let rows = &by_trip[trip];
        if rows.len() < 2 {
            continue;
        }
        let mut found: Option<(usize, usize)> = None;
        'pairs: for i in 0..rows.len() {
            for j in (i + 1)..rows.len() {
                let (l1, s1, e1, p1, d1, _, _) = rows[i];
                let (l2, s2, e2, p2, d2, _, _) = rows[j];
                if s1 >= e2 || s2 >= e1 {
                    continue; // time windows do not overlap
                }
                if !((p1 && p2) || (d1 && d2)) {
                    continue; // no behavior overlap
                }
                // 🔴 THE SAME REGION IS NOT A VIOLATION — the spec ITSELF requires it:
                // *"Travel within the same location group or GeoJSON location requires two
                // records in stop_times.txt with the same location_group_id or location_id."*
                // Two records with the same `location_id` are the ONLY representation of travel
                // within one region, and there is no other field to distinguish them. The first
                // implementation treated this as a violation: it produced 21 findings in
                // `ch-odv-flex`/`mdb-2053`, while MD stayed SILENT despite applying the SAME rule
                // (`overlapping_zone_and_pickup_drop_off_window`). Treating a spec requirement
                // as a prohibition elsewhere repeats the `PTH_017` mistake → compare only DIFFERENT regions.
                if l1 == l2 {
                    continue;
                }
                let overlap = *shared.entry((l1.min(l2), l1.max(l2))).or_insert_with(|| {
                    geoms_overlap(&map.geojson_geometries[l1], &map.geojson_geometries[l2])
                });
                if !overlap {
                    continue; // regions are disjoint in space or only share a border
                }
                found = Some((i, j));
                break 'pairs;
            }
        }
        if let Some((i, j)) = found {
            let (l1, l2, line) = (rows[i].0, rows[j].0, rows[j].5);
            let zones = format!("zones '{l1}' and '{l2}'");
            let mut n = notice(
                ctr, "STM_060", EntityType::Trip,
                Some(trip.to_string()), Some(trip.to_string()),
                "stop_times.txt", Some(line), Some("location_id"),
                Some(format!("location_ids={l1},{l2}")), None,
                format!(
                    "In trip '{trip}', {zones} overlap at the same time: the geojson geometries intersect, the pickup/drop-off windows overlap and both offer the same service."
                ),
                "Separate the time windows, redraw the zones so they do not intersect, or turn off pickup or drop-off on one of the records.",
            );
            n.details = Some(stm060_details(&rows[i], &rows[j], map).into());
            notices.push(n);
        }
    }
}

/// STM_060 planner context: each record's zone, sequence, window and offered sides, which side
/// overlaps, and each zone's outer ring (`lat,lon;…`, at most 64 points) so the map can draw it.
fn stm060_details(
    a: &(&str, u32, u32, bool, bool, u64, Option<u32>),
    b: &(&str, u32, u32, bool, bool, u64, Option<u32>),
    map: &EntityMap,
) -> BTreeMap<String, String> {
    let hms = |secs: u32| format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
    let mut d = BTreeMap::new();
    for (prefix, row) in [("zone_a", a), ("zone_b", b)] {
        let &(loc, start, end, pickup, drop_off, _, sequence) = row;
        d.insert(format!("{prefix}_id"), loc.to_string());
        if let Some(seq) = sequence {
            d.insert(format!("{prefix}_stop_sequence"), seq.to_string());
        }
        d.insert(format!("{prefix}_window_start"), hms(start));
        d.insert(format!("{prefix}_window_end"), hms(end));
        d.insert(format!("{prefix}_pickup"), pickup.to_string());
        d.insert(format!("{prefix}_drop_off"), drop_off.to_string());
        if let Some(ring) = map
            .geojson_geometries
            .get(loc)
            .and_then(|g| g.polygons.first())
            .and_then(|rings| rings.first())
        {
            let step = ring.len().div_ceil(64).max(1);
            let points: Vec<String> = ring
                .iter()
                .step_by(step)
                .map(|&(lon, lat)| format!("{lat:.5},{lon:.5}"))
                .collect();
            d.insert(format!("{prefix}_ring"), points.join(";"));
        }
    }
    let overlap = match (a.3 && b.3, a.4 && b.4) {
        (true, true) => "both",
        (true, false) => "pickup",
        _ => "drop_off",
    };
    d.insert("overlap".to_string(), overlap.to_string());
    d.insert("window_overlap_start".to_string(), hms(a.1.max(b.1)));
    d.insert("window_overlap_end".to_string(), hms(a.2.min(b.2)));
    d
}

// ── JPN_034–JPN_037: GTFS-JP quality hints (2026-12-06) ──
// Called only behind the JP detection gate (check_gtfs_jp). All four are Quality/Dusuk
// hints, and each emits at most one finding per feed (JPN_036: one per stop name).

/// Reading comparison key: no spaces, hiragana folded to katakana.
fn jp_reading_key(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '\u{3041}'..='\u{3096}' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// English words that translate a Japanese stop-name word instead of romanizing it.
/// Institution and facility words only, ordered by how often they were translated in 623
/// GTFS-JP sample feeds (2026-12-06; each kept word appeared in 10+ feeds). Left out on
/// purpose: 駅 and 空港 ("Station", "Airport" are the usual English forms) and place words
/// (橋, 港, 浜, 川, 山), which official English signs commonly translate.
const JPN037_WORDS: &[(&str, &[&str])] = &[
    ("病院", &["hospital"]),
    ("公園", &["park"]),
    ("高校", &["high school"]),
    ("小学校", &["elementary school", "primary school"]),
    ("市役所", &["city hall", "city office"]),
    ("郵便局", &["post office"]),
    ("神社", &["shrine"]),
    ("寺", &["temple"]),
    ("警察", &["police", "police station"]),
    ("中学校", &["junior high school", "middle school"]),
    ("入口", &["entrance"]),
    ("公民館", &["community center", "community centre", "public hall"]),
    ("役場", &["town hall", "town office", "village office"]),
    ("体育館", &["gymnasium", "gym"]),
    ("温泉", &["hot spring", "hot springs"]),
    ("保育園", &["nursery", "nursery school"]),
    ("大学", &["university"]),
    ("城", &["castle"]),
    ("団地", &["housing complex", "apartments"]),
    ("医院", &["clinic"]),
    ("図書館", &["library"]),
    ("支所", &["branch office"]),
];

/// Text outside (…) and （…）: "Shiyakusho-mae (City Hall)" gives the romaji first and
/// explains it in brackets, which is the recommended form, so the brackets are not checked.
fn outside_brackets(text: &str) -> String {
    let mut depth = 0u32;
    text.chars()
        .filter(|c| match c {
            '(' | '（' => {
                depth += 1;
                false
            }
            ')' | '）' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect()
}

fn contains_word_phrase(text: &str, phrase: &str) -> bool {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let target: Vec<&str> = phrase.split(' ').collect();
    words
        .windows(target.len())
        .any(|w| w.iter().zip(&target).all(|(a, b)| a == b))
}

fn check_jp_quality_hints(records: &EntityRecords, notices: &mut Vec<Notice>, ctr: &mut u32) {
    check_jpn034_holidays(records, notices, ctr);

    // JPN_035: a timetable symbol without the note that explains it.
    let ti = &records.trip_interns;
    if let Some((trip_id, symbol, line)) = ti.jp_symbol_without_desc_examples.first() {
        let count = ti.jp_symbol_without_desc_count;
        let examples = ti
            .jp_symbol_without_desc_examples
            .iter()
            .map(|(t, s, _)| format!("{t} ({s})"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut finding = notice(
            ctr,
            "JPN_035",
            EntityType::Trip,
            Some(trip_id.to_string()),
            None,
            "trips.txt",
            Some(*line),
            Some("jp_trip_desc_symbol"),
            Some(symbol.to_string()),
            None,
            format!("{count} trips set jp_trip_desc_symbol but leave jp_trip_desc empty, so the symbol is not explained. Examples: {examples}."),
            "Fill jp_trip_desc with the note the symbol stands for, or clear the symbol.",
        );
        finding.details = Some(
            BTreeMap::from([
                ("affected_records".to_string(), count.to_string()),
                ("example_record_ids".to_string(), examples),
            ])
            .into(),
        );
        notices.push(finding);
    }

    // Stop-name translations, looked up by record_id first, then by field_value.
    let mut by_record: HashMap<(&str, &str), &str> = HashMap::new();
    let mut by_value: HashMap<(&str, &str), &str> = HashMap::new();
    for t in &records.translations {
        if t.table_name != "stops" || t.field_name != "stop_name" {
            continue;
        }
        let lang = if t.language.eq_ignore_ascii_case("ja-Hrkt") {
            "ja-Hrkt"
        } else if t.language.eq_ignore_ascii_case("en") {
            "en"
        } else {
            continue;
        };
        let value = t.translation.trim();
        if value.is_empty() {
            continue;
        }
        if let Some(rid) = t.record_id.as_deref().filter(|v| !v.is_empty()) {
            by_record.entry((lang, rid)).or_insert(value);
        } else if let Some(fv) = t.field_value.as_deref().filter(|v| !v.is_empty()) {
            by_value.entry((lang, fv)).or_insert(value);
        }
    }
    let lookup = |lang: &'static str, stop_id: &str, name: &str| {
        by_record
            .get(&(lang, stop_id))
            .or_else(|| by_value.get(&(lang, name)))
            .copied()
    };

    // JPN_036: one stop name, several readings.
    let mut readings: BTreeMap<&str, BTreeMap<String, (&str, &str, u64)>> = BTreeMap::new();
    // JPN_037: translated instead of romanized.
    let mut jpn037: Vec<(String, &str, u64)> = Vec::new();
    let mut jpn037_count = 0u32;
    for stop in &records.stops {
        let Some(name) = stop.stop_name.as_deref().map(str::trim).filter(|n| !n.is_empty())
        else {
            continue;
        };
        if let Some(reading) = lookup("ja-Hrkt", &stop.stop_id, name) {
            readings
                .entry(name)
                .or_default()
                .entry(jp_reading_key(reading))
                .or_insert((reading, stop.stop_id.as_str(), stop.line));
        }
        if let Some(en_raw) = lookup("en", &stop.stop_id, name) {
            let en = outside_brackets(en_raw);
            let en = en.as_str();
            let hit = JPN037_WORDS.iter().find(|(ja, words)| {
                name.contains(ja) && words.iter().any(|w| contains_word_phrase(en, w))
            });
            if hit.is_some() {
                jpn037_count += 1;
                let example = format!("{name} → '{en_raw}'");
                if jpn037.len() < 5 && !jpn037.iter().any(|(e, _, _)| *e == example) {
                    jpn037.push((example, stop.stop_id.as_str(), stop.line));
                }
            }
        }
    }
    for (name, variants) in &readings {
        if variants.len() < 2 {
            continue;
        }
        let n = variants.len();
        let (_, first_stop, first_line) = variants.values().next().copied().expect("len >= 2");
        let list = variants
            .values()
            .map(|(r, s, _)| format!("'{r}' ({s})"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut finding = notice(
            ctr,
            "JPN_036",
            EntityType::Stop,
            Some(first_stop.to_string()),
            Some(name.to_string()),
            "translations.txt",
            Some(first_line),
            Some("stop_name"),
            Some(name.to_string()),
            None,
            format!("Stop name '{name}' has {n} different ja-Hrkt readings: {list}."),
            "Use one reading for the same stop name, unless the places really are read differently.",
        );
        finding.details = Some(
            BTreeMap::from([("readings".to_string(), list)]).into(),
        );
        notices.push(finding);
    }
    if let Some((_, first_stop, first_line)) = jpn037.first() {
        let examples = jpn037
            .iter()
            .map(|(e, _, _)| e.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let mut finding = notice(
            ctr,
            "JPN_037",
            EntityType::Stop,
            Some(first_stop.to_string()),
            None,
            "translations.txt",
            Some(*first_line),
            Some("translation"),
            Some(jpn037_count.to_string()),
            None,
            format!("{jpn037_count} English stop names translate a word of the Japanese name instead of writing it in romaji. Examples: {examples}."),
            "Write English stop names in the romaji used in announcements (for example Shiyakusho-mae), unless signs and announcements use the English words.",
        );
        finding.details = Some(
            BTreeMap::from([
                ("affected_records".to_string(), jpn037_count.to_string()),
                ("example_record_ids".to_string(), examples),
            ])
            .into(),
        );
        notices.push(finding);
    }
}

/// JPN_034: weekday national holidays on which weekday services run as usual
/// and calendar_dates.txt has no row at all for that date.
fn check_jpn034_holidays(records: &EntityRecords, notices: &mut Vec<Notice>, ctr: &mut u32) {
    use chrono::{Datelike, NaiveDate};
    let to_date = |(y, m, d): (u32, u32, u32)| NaiveDate::from_ymd_opt(y as i32, m, d);
    let to_num = |d: NaiveDate| d.year() as u32 * 10_000 + d.month() * 100 + d.day();
    let used: HashSet<&str> = records.trip_interns.service_ids.iter().map(SmolStr::as_str).collect();
    let cd = &records.calendar_dates;
    // Exceptions per (service_id, date): an exception on one service does not
    // excuse another weekday service that runs as usual on the holiday (2026-12-06).
    let has_exception = |service: &str, date: u32| {
        [&cd.added, &cd.removed]
            .iter()
            .any(|m| m.get(service).is_some_and(|dates| dates.binary_search(&date).is_ok()))
    };
    let feed_window = records.feed_info.first().map(|f| {
        (
            f.feed_start_date.and_then(to_date),
            f.feed_end_date.and_then(to_date),
        )
    });
    // "Weekday" services: run on some Monday–Friday, never on Sunday.
    let weekday_services: Vec<(&str, [bool; 7], NaiveDate, NaiveDate, u64)> = records
        .calendars
        .iter()
        .filter(|c| used.contains(c.service_id.as_str()))
        .filter_map(|c| {
            let days = c.days.map(|d| d == Some(1));
            if !days[..5].iter().any(|d| *d) || days[6] {
                return None;
            }
            Some((
                c.service_id.as_str(),
                days,
                to_date(c.start_date?)?,
                to_date(c.end_date?)?,
                c.line,
            ))
        })
        .collect();
    let (Some(first), Some(last)) = (
        weekday_services.iter().map(|s| s.2).min(),
        weekday_services.iter().map(|s| s.3).max(),
    ) else {
        return;
    };
    let mut missed: Vec<(NaiveDate, &str, u64)> = Vec::new();
    let mut handled = 0u32;
    // Some running weekday service has its own exception on some holiday: the
    // producer handles holidays, so the `all` wording ("nothing handled") is wrong.
    let mut any_service_handled = false;
    // Every weekday service that runs as usual on a missed holiday (details only).
    let mut affected_services: BTreeSet<&str> = BTreeSet::new();
    for year in first.year()..=last.year() {
        for day in crate::jp_holidays::holidays_of_year(year) {
            let wd = day.weekday().num_days_from_monday() as usize;
            if wd >= 5 || day < first || day > last {
                continue;
            }
            if let Some((start, end)) = feed_window {
                if start.is_some_and(|s| day < s) || end.is_some_and(|e| day > e) {
                    continue;
                }
            }
            // The first weekday service that runs on the holiday with no exception
            // of its own for that date.
            let date = to_num(day);
            any_service_handled |= weekday_services
                .iter()
                .any(|s| s.1[wd] && s.2 <= day && day <= s.3 && has_exception(s.0, date));
            let unhandled = |s: &&(&str, [bool; 7], NaiveDate, NaiveDate, u64)| {
                s.1[wd] && s.2 <= day && day <= s.3 && !has_exception(s.0, date)
            };
            affected_services.extend(weekday_services.iter().filter(unhandled).map(|s| s.0));
            let runs = weekday_services.iter().find(unhandled);
            match runs {
                Some(service) => missed.push((day, service.0, service.4)),
                None => handled += 1,
            }
        }
    }
    let Some(&(_, first_service, first_line)) = missed.first() else {
        return;
    };
    let count = missed.len();
    let dates = missed
        .iter()
        .take(5)
        .map(|(d, _, _)| format!("{:04}{:02}{:02}", d.year(), d.month(), d.day()))
        .collect::<Vec<_>>()
        .join(", ");
    let all = handled == 0 && !any_service_handled;
    let message = if all {
        format!("Weekday services run as usual on all {count} weekday national holidays in the service period, and calendar_dates.txt has no exception for that service on those dates. First dates: {dates}.")
    } else {
        format!("Weekday services run as usual on {count} weekday national holidays while other holidays or services are handled, and calendar_dates.txt has no exception for that service on those dates. First dates: {dates}.")
    };
    let mut finding = notice(
        ctr,
        "JPN_034",
        EntityType::Service,
        Some(first_service.to_string()),
        None,
        "calendar.txt",
        Some(first_line),
        Some("service_id"),
        Some(dates.clone()),
        None,
        message,
        "Add the holidays to calendar_dates.txt (remove the weekday service, add the holiday service), or keep them if the weekday timetable really runs on holidays.",
    );
    let mut details = BTreeMap::from([
        ("affected_records".to_string(), count.to_string()),
        ("example_dates".to_string(), dates),
        ("affected_services".to_string(), affected_services.len().to_string()),
        (
            "example_service_ids".to_string(),
            affected_services.iter().take(10).copied().collect::<Vec<_>>().join(", "),
        ),
    ]);
    if all {
        details.insert("message_variant".to_string(), "all".to_string());
    }
    finding.details = Some(details.into());
    notices.push(finding);
}

// ── JPN_039–JPN_048: GTFS-JP v4 recommendations and Japanese-layer hints (2026-12-06) ──
// Behind the JP detection gate. JPN_040/042/044/048 come from the V4 requirement table
// (推奨 / 不要) and run only with the explicit V4 profile, like JPN_022/029. All are
// Quality; one finding per feed, or per (file, field) for JPN_040/042.

/// Japan's extent with a margin: 沖ノ鳥島 20.4°N … 択捉島 45.6°N, 与那国島 122.9°E … 南鳥島 154.0°E.
fn inside_japan(lat: f64, lon: f64) -> bool {
    (20.0..=46.0).contains(&lat) && (122.0..=154.5).contains(&lon)
}

/// Full-width letters/digits and enclosed alphanumerics (①, Ⓐ, ㉑), which route
/// planners show differently from the half-width "1" the spec examples use.
fn has_full_width_alnum(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c,
            '\u{FF10}'..='\u{FF19}' | '\u{FF21}'..='\u{FF3A}' | '\u{FF41}'..='\u{FF5A}'
            | '\u{2460}'..='\u{24FF}' // ①–⓿, Ⓐ–ⓩ
            | '\u{3251}'..='\u{325F}' | '\u{32B1}'..='\u{32BF}' // ㉑–㊿
        )
    })
}

/// First kanji, digit or Latin letter in a reading (kana, the long vowel mark,
/// iteration marks, punctuation and spaces are fine).
fn reading_non_kana_letter(s: &str) -> Option<char> {
    s.chars().find(|c| {
        (c.is_alphabetic() || c.is_numeric())
            && !matches!(c,
                '\u{3040}'..='\u{309F}'
                | '\u{30A0}'..='\u{30FF}'
                | '\u{31F0}'..='\u{31FF}'
                | '\u{FF66}'..='\u{FF9F}'
            )
    })
}

/// GTFS-JP 4.13 form: half-width digits and hyphens, optionally a leading "+".
fn phone_is_half_width_form(phone: &str) -> bool {
    let body = phone.strip_prefix('+').unwrap_or(phone);
    !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

/// A dash-like character right after a kana letter: the long vowel mark typed as a minus.
fn reading_has_dash_for_long_vowel(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    chars.windows(2).any(|w| {
        matches!(w[0], '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}')
            && matches!(w[1], '-' | '\u{FF0D}' | '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}' | '\u{2212}')
    })
}

fn has_half_width_katakana(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '\u{FF65}'..='\u{FF9F}'))
}

/// Domestic number written as digits only: 0 + 9 or 10 digits (03-5253-8111 → 0352538111).
fn phone_without_hyphen(raw: &str) -> bool {
    let v = raw.trim();
    v.starts_with('0') && (10..=11).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit())
}

/// A platform number inside a stop name: 「1番のりば」「3番線」「のりばA」「２番乗り場」.
fn stop_name_has_platform(name: &str) -> bool {
    let is_id = |c: char| c.is_ascii_alphanumeric() || has_full_width_alnum(&c.to_string());
    let chars: Vec<char> = name.chars().collect();
    let text: String = chars.iter().collect();
    for word in ["番線", "番のりば", "番乗り場", "番乗場"] {
        let mut from = 0;
        while let Some(pos) = text[from..].find(word) {
            let at = text[..from + pos].chars().count();
            if at > 0 && is_id(chars[at - 1]) {
                return true;
            }
            from += pos + word.len();
        }
    }
    for word in ["のりば", "乗り場", "乗場"] {
        let mut from = 0;
        while let Some(pos) = text[from..].find(word) {
            let at = text[..from + pos].chars().count();
            let after = text[..from + pos + word.len()].chars().count();
            // 「のりばA」 and 「1のりば」 both name a platform.
            if chars.get(after).is_some_and(|c| is_id(*c)) || (at > 0 && is_id(chars[at - 1])) {
                return true;
            }
            from += pos + word.len();
        }
    }
    false
}

/// Groups hits by file, keeping file order of first appearance. Each group carries the
/// field of its first hit, up to five examples (with their lines) and the full count.
#[allow(clippy::type_complexity)]
fn jp_group_by_file<'a>(
    hits: impl Iterator<Item = (&'a str, &'a str, String, u64)>,
) -> Vec<(&'a str, &'a str, Vec<(String, u64)>, usize)> {
    let mut groups: Vec<(&'a str, &'a str, Vec<(String, u64)>, usize)> = Vec::new();
    for (file, field, example, line) in hits {
        let i = match groups.iter().position(|g| g.0 == file) {
            Some(i) => i,
            None => {
                groups.push((file, field, Vec::new(), 0));
                groups.len() - 1
            }
        };
        groups[i].3 += 1;
        push_example(&mut groups[i].2, example, line);
    }
    groups
}

/// One aggregate finding: count, first five examples, first location.
#[allow(clippy::too_many_arguments)]
fn jp_aggregate(
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    rule: &str,
    entity_type: EntityType,
    file: &str,
    field: &str,
    hits: &[(String, u64)],
    count: usize,
    message: String,
    remediation: &str,
) {
    let Some((first, line)) = hits.first() else {
        return;
    };
    let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
    let mut finding = notice(
        ctr,
        rule,
        entity_type,
        Some(first.clone()),
        None,
        file,
        Some(*line),
        Some(field),
        Some(count.to_string()),
        None,
        message,
        remediation,
    );
    finding.details = Some(
        BTreeMap::from([
            ("affected_records".to_string(), count.to_string()),
            ("example_record_ids".to_string(), examples),
            ("field".to_string(), field.to_string()),
        ])
        .into(),
    );
    notices.push(finding);
}

fn push_example(hits: &mut Vec<(String, u64)>, example: String, line: u64) {
    if hits.len() < 5 && !hits.iter().any(|(e, _)| *e == example) {
        hits.push((example, line));
    }
}

fn check_jp_profile_hints(
    records: &EntityRecords,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
    flex_files: &[&str],
) {
    let v4 = matches!(records.gtfs_jp_profile, GtfsJpProfile::V4);
    use crate::k2::common::get_trimmed_field;

    // JPN_039: stop coordinates outside Japan.
    let (mut hits, mut count) = (Vec::new(), 0usize);
    for stop in &records.stops {
        if let (Some(lat), Some(lon)) = (stop.stop_lat, stop.stop_lon) {
            if lat == 0.0 && lon == 0.0 {
                continue; // STP rules own the 0,0 placeholder.
            }
            if !inside_japan(lat, lon) {
                count += 1;
                let swapped = if inside_japan(lon, lat) { ", lat/lon swapped?" } else { "" };
                push_example(&mut hits, format!("{} ({lat}, {lon}{swapped})", stop.stop_id), stop.line);
            }
        }
    }
    let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
    jp_aggregate(notices, ctr, "JPN_039", EntityType::Stop, "stops.txt", "stop_lat", &hits, count,
        format!("{count} stops lie outside Japan. Examples: {examples}."),
        "Check the coordinates; latitude and longitude may be swapped or mistyped.");

    // JPN_040: V4 推奨 fields missing or empty, one finding per (file, field).
    if v4 {
        let mut missing: Vec<JpFieldGap> = Vec::new();
        let mut field = |file: &'static str, name: &'static str, rows: Vec<(bool, String, u64)>| {
            let total = rows.len();
            let (mut hits, mut count) = (Vec::new(), 0usize);
            for (empty, id, line) in rows {
                if empty {
                    count += 1;
                    push_example(&mut hits, id, line);
                }
            }
            if count > 0 {
                missing.push((file, name, hits, count, total));
            }
        };
        let empty = |v: Option<&str>| v.is_none_or(|v| v.trim().is_empty());
        let agency_id = |a: &crate::k2::agency::AgencyRecord| a.agency_id.clone().unwrap_or_else(|| a.agency_name.clone());
        field("agency.txt", "agency_phone", records.agencies.iter().map(|a| (empty(a.agency_phone.as_deref()), agency_id(a), a.line)).collect());
        field("agency.txt", "agency_fare_url", records.agencies.iter().map(|a| (empty(a.agency_fare_url.as_deref()), agency_id(a), a.line)).collect());
        field("agency.txt", "agency_email", records.agencies.iter().map(|a| (empty(a.agency_email.as_deref()), agency_id(a), a.line)).collect());
        field("feed_info.txt", "feed_contact_email", records.feed_info.iter().map(|f| (empty(f.feed_contact_email.as_deref()), f.feed_publisher_name.clone(), f.line)).collect());
        field("feed_info.txt", "feed_contact_url", records.feed_info.iter().map(|f| (empty(f.feed_contact_url.as_deref()), f.feed_publisher_name.clone(), f.line)).collect());
        field("routes.txt", "route_color", records.routes.iter().map(|r| (empty(r.route_color.as_deref()), r.route_id.clone(), r.line)).collect());
        field("routes.txt", "route_text_color", records.routes.iter().map(|r| (empty(r.route_text_color.as_deref()), r.route_id.clone(), r.line)).collect());
        // platform_code is 推奨 for platforms: stops that belong to a station.
        field("stops.txt", "platform_code", records.stops.iter()
            .filter(|s| matches!(s.location_type, None | Some(0)) && get_trimmed_field(&s.row, "parent_station").is_some_and(|v| !v.is_empty()))
            .map(|s| (empty(get_trimmed_field(&s.row, "platform_code")), s.stop_id.clone(), s.line)).collect());
        let ti = &records.trip_interns;
        field("trips.txt", "trip_headsign", records.trips.iter().map(|t| (empty(ti.headsign(t)), t.trip_id.to_string(), 0)).collect());
        field("trips.txt", "direction_id", records.trips.iter().map(|t| (t.direction_id.is_none(), t.trip_id.to_string(), 0)).collect());
        let st = &records.stop_times_index;
        if st.total_rows > 0 {
            let filled = st.stop_headsigns.filled() as usize;
            let count = st.total_rows.saturating_sub(filled);
            if count > 0 {
                missing.push(("stop_times.txt", "stop_headsign", Vec::new(), count, st.total_rows));
            }
        }
        for (file, name, hits, count, total) in missing {
            let list = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
            let message = if hits.is_empty() {
                format!("GTFS-JP v4 recommends {name} in {file}; it is missing or empty in {count} of {total} rows.")
            } else {
                format!("GTFS-JP v4 recommends {name} in {file}; it is missing or empty in {count} of {total} rows. Examples: {list}.")
            };
            let line = hits.first().map(|(_, l)| *l).filter(|l| *l > 0);
            let mut finding = notice(
                ctr,
                "JPN_040",
                EntityType::Feed,
                None,
                None,
                file,
                line,
                Some(name),
                Some(format!("{count}/{total}")),
                None,
                message,
                "Fill the recommended field where the information exists.",
            );
            finding.details = Some(
                BTreeMap::from([
                    ("affected_records".to_string(), count.to_string()),
                    ("total_records".to_string(), total.to_string()),
                    ("field".to_string(), name.to_string()),
                    ("example_record_ids".to_string(), hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ")),
                ])
                .into(),
            );
            notices.push(finding);
        }
    }

    // JPN_041: half-width katakana in ja-Hrkt readings.
    let (mut hits, mut count) = (Vec::new(), 0usize);
    for t in &records.translations {
        if t.language.eq_ignore_ascii_case("ja-Hrkt") && has_half_width_katakana(&t.translation) {
            count += 1;
            push_example(&mut hits, t.translation.trim().to_string(), t.line);
        }
    }
    let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
    jp_aggregate(notices, ctr, "JPN_041", EntityType::Feed, "translations.txt", "translation", &hits, count,
        format!("{count} ja-Hrkt readings use half-width katakana. Examples: {examples}."),
        "Write readings in full-width kana (シヤクショ instead of ｼﾔｸｼｮ).");

    // JPN_049: ja-Hrkt readings that still contain kanji, digits or Latin letters.
    // Readings with no kana letter at all are JPN_021's; punctuation and spaces
    // that mirror the written name are allowed.
    let (mut hits, mut count) = (Vec::new(), 0usize);
    for t in &records.translations {
        if t.language.eq_ignore_ascii_case("ja-Hrkt")
            && has_kana_reading(&t.translation)
            && reading_non_kana_letter(&t.translation).is_some()
        {
            count += 1;
            push_example(&mut hits, t.translation.trim().to_string(), t.line);
        }
    }
    let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
    jp_aggregate(notices, ctr, "JPN_049", EntityType::Feed, "translations.txt", "translation", &hits, count,
        format!("{count} ja-Hrkt readings contain kanji, digits or Latin letters. Examples: {examples}."),
        "Write the whole reading in kana, spelling out digits and letters as they are read (４ → よん, A → えー).");

    // JPN_053: a dash written instead of the long vowel mark ー in a reading (ぶる－こまち).
    let (mut hits, mut count) = (Vec::new(), 0usize);
    for t in &records.translations {
        if t.language.eq_ignore_ascii_case("ja-Hrkt") && reading_has_dash_for_long_vowel(&t.translation) {
            count += 1;
            push_example(&mut hits, t.translation.trim().to_string(), t.line);
        }
    }
    let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
    jp_aggregate(notices, ctr, "JPN_053", EntityType::Feed, "translations.txt", "translation", &hits, count,
        format!("{count} ja-Hrkt readings use a dash where the long vowel mark ー belongs. Examples: {examples}."),
        "Write the long vowel with ー (ぶるーこまち), not with a dash or minus sign.");

    // JPN_042: V4 不要 fields that are filled.
    if v4 {
        let mut unneeded: Vec<JpFieldFill> = Vec::new();
        let mut add = |file: &'static str, name: &'static str, rows: Vec<(String, u64)>| {
            let count = rows.len();
            let mut hits = Vec::new();
            for (id, line) in rows {
                push_example(&mut hits, id, line);
            }
            if count > 0 {
                unneeded.push((file, name, hits, count));
            }
        };
        add("feed_info.txt", "default_lang", records.feed_info.iter()
            .filter(|f| get_trimmed_field(&f.row, "default_lang").is_some_and(|v| !v.is_empty()))
            .map(|f| (f.feed_publisher_name.clone(), f.line)).collect());
        add("stops.txt", "tts_stop_name", records.stops.iter()
            .filter(|s| s.tts_stop_name.as_deref().is_some_and(|v| !v.trim().is_empty()))
            .map(|s| (s.stop_id.clone(), s.line)).collect());
        add("stops.txt", "stop_timezone", records.stops.iter()
            .filter(|s| s.stop_timezone.as_deref().is_some_and(|v| !v.trim().is_empty()))
            .map(|s| (s.stop_id.clone(), s.line)).collect());
        for (file, name, hits, count) in unneeded {
            let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
            let mut finding = notice(
                ctr,
                "JPN_042",
                EntityType::Feed,
                hits.first().map(|(e, _)| e.clone()),
                None,
                file,
                hits.first().map(|(_, l)| *l),
                Some(name),
                Some(count.to_string()),
                None,
                format!("GTFS-JP v4 marks {name} in {file} as not needed for Japan; {count} rows fill it. Examples: {examples}."),
                "The field can be left empty for a domestic feed; keep it only if a consumer needs it.",
            );
            finding.details = Some(
                BTreeMap::from([
                    ("affected_records".to_string(), count.to_string()),
                    ("field".to_string(), name.to_string()),
                    ("example_record_ids".to_string(), examples),
                ])
                .into(),
            );
            notices.push(finding);
        }
    }

    // JPN_043: GTFS-Flex files in a GTFS-JP feed.
    if let Some(first) = flex_files.first() {
        let list = flex_files.join(", ");
        let mut finding = notice(
            ctr,
            "JPN_043",
            EntityType::Feed,
            None,
            None,
            first,
            None,
            None,
            Some(list.clone()),
            None,
            format!("The feed contains GTFS-Flex files ({list}); some journey planners do not read GTFS-Flex yet."),
            "Check that the services you publish to accept GTFS-Flex; trips that use only Flex may not appear there.",
        );
        finding.details = Some(BTreeMap::from([("flex_files".to_string(), list)]).into());
        notices.push(finding);
    }

    // JPN_044: V4 recommends a date in feed_version.
    if v4 {
        for f in &records.feed_info {
            let Some(version) = f.feed_version.as_deref().map(str::trim).filter(|v| !v.is_empty()) else {
                continue; // FIN_007 owns a missing version.
            };
            let has_date = feed_version_has_date(version);
            if !has_date {
                notices.push(notice(
                    ctr,
                    "JPN_044",
                    EntityType::Feed,
                    None,
                    None,
                    "feed_info.txt",
                    Some(f.line),
                    Some("feed_version"),
                    Some(version.to_string()),
                    Some("a date, e.g. 20260401_1".to_string()),
                    format!("feed_version '{version}' contains no date; GTFS-JP v4 recommends combining the timetable revision date with a number."),
                    "Include the revision date in feed_version (for example 20260401_1).",
                ));
            }
        }
    }

    // JPN_045 / JPN_050 / JPN_051: one finding per file, so file, field and line
    // always belong together (2026-12-06; agency.txt and attributions.txt were merged).
    let phones: Vec<(&str, &str, &str, u64)> = records
        .agencies
        .iter()
        .filter_map(|a| a.agency_phone.as_deref().map(|p| ("agency.txt", "agency_phone", p.trim(), a.line)))
        .chain(records.attributions.iter().filter_map(|a| {
            get_trimmed_field(&a.row, "attribution_phone").map(|p| ("attributions.txt", "attribution_phone", p, a.line))
        }))
        .collect();

    // JPN_045: phone numbers written as digits only.
    for (file, field, hits, count) in jp_group_by_file(phones.iter().filter(|p| phone_without_hyphen(p.2)).map(|&(f, fd, v, l)| (f, fd, v.to_string(), l))) {
        let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
        jp_aggregate(notices, ctr, "JPN_045", EntityType::Agency, file, field, &hits, count,
            format!("{count} phone numbers are written as digits only; GTFS-JP asks for the hyphenated domestic form (03-5253-8111). Examples: {examples}."),
            "Write phone numbers with hyphens, as dialled in Japan (03-5253-8111).");
    }

    // JPN_050: v4 4.13 — phone numbers are half-width digits with hyphens; notes,
    // extensions (内線) or full-width digits do not belong in the field. A leading
    // "+" for the international form is accepted; digits-only is JPN_045.
    for (file, field, hits, count) in jp_group_by_file(phones.iter().filter(|p| !p.2.is_empty() && !phone_is_half_width_form(p.2)).map(|&(f, fd, v, l)| (f, fd, v.to_string(), l))) {
        let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
        jp_aggregate(notices, ctr, "JPN_050", EntityType::Agency, file, field, &hits, count,
            format!("{count} phone numbers contain characters other than half-width digits and hyphens. Examples: {examples}."),
            "Keep only the number in half-width digits and hyphens (0574-25-2111); put extensions or opening hours elsewhere.");
    }

    // JPN_051: v4 4.10 — Japanese and other special characters in a URL must be
    // encoded. GTFS itself accepts an IRI with a canonical ASCII form (#144), so
    // this is a GTFS-JP hint, not a URL-type error.
    let mut urls: Vec<(&str, &str, &str, u64)> = Vec::new();
    for a in &records.agencies {
        urls.push(("agency.txt", "agency_url", a.agency_url.as_str(), a.line));
        if let Some(u) = a.agency_fare_url.as_deref() { urls.push(("agency.txt", "agency_fare_url", u, a.line)); }
    }
    for f in &records.feed_info {
        urls.push(("feed_info.txt", "feed_publisher_url", f.feed_publisher_url.as_str(), f.line));
        if let Some(u) = f.feed_contact_url.as_deref() { urls.push(("feed_info.txt", "feed_contact_url", u, f.line)); }
    }
    for r in &records.routes {
        if let Some(u) = r.route_url.as_deref() { urls.push(("routes.txt", "route_url", u, r.line)); }
    }
    for st in &records.stops {
        if let Some(u) = st.stop_url.as_deref() { urls.push(("stops.txt", "stop_url", u, st.line)); }
    }
    for a in &records.attributions {
        if let Some(u) = a.attribution_url.as_deref() { urls.push(("attributions.txt", "attribution_url", u, a.line)); }
    }
    let bad_urls = urls.into_iter().filter_map(|(f, fd, u, l)| {
        let u = u.trim();
        (!u.is_empty() && !u.is_ascii()).then(|| (f, fd, format!("{fd}={u}"), l))
    });
    for (file, field, hits, count) in jp_group_by_file(bad_urls) {
        let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
        jp_aggregate(notices, ctr, "JPN_051", EntityType::Feed, file, field, &hits, count,
            format!("{count} URLs contain unencoded non-ASCII characters (full-width letters or Japanese). Examples: {examples}."),
            "Write the host in half-width characters and percent-encode Japanese in the path.");
    }

    // JPN_052: v4 routes.txt [JP] — route_text_color is set exactly when route_color is.
    // One finding per missing field, so the finding names the field that is empty.
    let mut by_missing: [JpFieldHits; 2] =
        [("route_text_color", Vec::new(), 0), ("route_color", Vec::new(), 0)];
    for r in &records.routes {
        let color = r.route_color.as_deref().is_some_and(|v| !v.trim().is_empty());
        let text = r.route_text_color.as_deref().is_some_and(|v| !v.trim().is_empty());
        if color != text {
            let (which, g) = if color { ("route_text_color missing", &mut by_missing[0]) } else { ("route_color missing", &mut by_missing[1]) };
            g.2 += 1;
            push_example(&mut g.1, format!("{} ({which})", r.route_id), r.line);
        }
    }
    for (field, hits, count) in by_missing {
        let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
        jp_aggregate(notices, ctr, "JPN_052", EntityType::Route, "routes.txt", field, &hits, count,
            format!("{count} routes set only one of route_color and route_text_color; GTFS-JP asks for both or neither. Examples: {examples}."),
            "Set route_text_color whenever route_color is set, and leave both empty when the route has no colour.");
    }

    // JPN_046: full-width letters or digits in platform_code.
    let (mut hits, mut count) = (Vec::new(), 0usize);
    for s in &records.stops {
        if let Some(pc) = get_trimmed_field(&s.row, "platform_code").filter(|v| has_full_width_alnum(v)) {
            count += 1;
            push_example(&mut hits, format!("{} ({pc})", s.stop_id), s.line);
        }
    }
    let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
    jp_aggregate(notices, ctr, "JPN_046", EntityType::Stop, "stops.txt", "platform_code", &hits, count,
        format!("{count} platform_code values use full-width letters or digits. Examples: {examples}."),
        "Write platform_code in half-width letters and digits (1, A).");

    // JPN_047: a platform number inside the stop name of a platform.
    let (mut hits, mut count) = (Vec::new(), 0usize);
    for s in &records.stops {
        if !matches!(s.location_type, None | Some(0)) {
            continue;
        }
        if let Some(name) = s.stop_name.as_deref().filter(|n| stop_name_has_platform(n)) {
            count += 1;
            push_example(&mut hits, format!("{} ({name})", s.stop_id), s.line);
        }
    }
    let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
    jp_aggregate(notices, ctr, "JPN_047", EntityType::Stop, "stops.txt", "stop_name", &hits, count,
        format!("{count} stop names contain a platform number. Examples: {examples}."),
        "Keep the stop name without the platform and put the platform number in platform_code.");

    // JPN_048: V4 recommends English (en) translations for the ★ fields of the
    // translations table (v4 補足2): agency_name, stop_name, route_short_name,
    // route_long_name, trip_headsign, stop_headsign, organization_name.
    // One finding per field; only Japanese source text is checked.
    if v4 {
        let mut by_record: HashSet<(&str, &str, &str)> = HashSet::new();
        let mut by_value: HashSet<(&str, &str, &str)> = HashSet::new();
        for t in &records.translations {
            if !t.language.eq_ignore_ascii_case("en") || t.translation.trim().is_empty() {
                continue;
            }
            let key = (t.table_name.as_str(), t.field_name.as_str());
            if let Some(r) = t.record_id.as_deref().filter(|v| !v.is_empty()) {
                by_record.insert((key.0, key.1, r));
            } else if let Some(v) = t.field_value.as_deref() {
                by_value.insert((key.0, key.1, v));
            }
        }
        let ti = &records.trip_interns;
        let mut fields: Vec<JpTranslatedField> = vec![
            ("agency", "agency_name", records.agencies.iter()
                .map(|a| (a.agency_id.clone().unwrap_or_default(), a.agency_name.clone(), a.line)).collect()),
            ("stops", "stop_name", records.stops.iter()
                .filter_map(|s| s.stop_name.clone().map(|n| (s.stop_id.clone(), n, s.line))).collect()),
            ("routes", "route_short_name", records.routes.iter()
                .filter_map(|r| r.route_short_name.clone().map(|n| (r.route_id.clone(), n, r.line))).collect()),
            ("routes", "route_long_name", records.routes.iter()
                .filter_map(|r| r.route_long_name.clone().map(|n| (r.route_id.clone(), n, r.line))).collect()),
            ("trips", "trip_headsign", records.trips.iter()
                .filter_map(|t| ti.headsign(t).map(|h| (t.trip_id.to_string(), h.to_string(), 0))).collect()),
            ("attributions", "organization_name", records.attributions.iter()
                .map(|a| (a.attribution_id.clone().unwrap_or_default(), a.organization_name.clone(), a.line)).collect()),
        ];
        // stop_headsign: stop_times keeps no raw rows. A row is covered by a value-based
        // en translation or by a record-based one keyed on (trip_id, stop_sequence);
        // distinct values of the uncovered rows are reported (2026-12-06: previously one
        // record-based translation silenced the whole field).
        let st_records: HashSet<(&str, u32)> = records
            .translations
            .iter()
            .filter(|t| {
                t.language.eq_ignore_ascii_case("en")
                    && !t.translation.trim().is_empty()
                    && t.table_name == "stop_times"
                    && t.field_name == "stop_headsign"
            })
            .filter_map(|t| {
                let r = t.record_id.as_deref().filter(|v| !v.is_empty())?;
                // stop_sequence is a number: record_sub_id 001 names stop_sequence 1.
                let seq = t.record_sub_id.as_deref().unwrap_or("").trim().parse::<u32>().ok()?;
                Some((r, seq))
            })
            .collect();
        let mut uncovered: BTreeMap<&str, u64> = BTreeMap::new();
        for (trip_id, rows) in records.stop_times_index.iter_trips() {
            for st in rows {
                let Some(v) = records.stop_times_index.stop_headsign_of(st).map(SmolStr::as_str) else {
                    continue;
                };
                if st_records.is_empty() || !st_records.contains(&(trip_id.as_str(), st.sequence)) {
                    let line = u64::from(st.line);
                    uncovered.entry(v).and_modify(|l| *l = (*l).min(line)).or_insert(line);
                }
            }
        }
        for st in &records.stop_times {
            if let Some(v) = st.stop_headsign.as_deref() {
                uncovered.entry(v).or_insert(0);
            }
        }
        fields.push(("stop_times", "stop_headsign",
            uncovered.into_iter().map(|(v, line)| (v.to_string(), v.to_string(), line)).collect()));
        for (table, field, rows) in fields {
            let (mut hits, mut count) = (Vec::new(), 0usize);
            for (id, value, line) in rows {
                let value = value.trim();
                if !has_japanese(value) {
                    continue;
                }
                let translated = (!id.is_empty() && by_record.contains(&(table, field, id.as_str())))
                    || by_value.contains(&(table, field, value));
                if !translated {
                    count += 1;
                    let example = if id == value { value.to_string() } else { format!("{id} ({value})") };
                    push_example(&mut hits, example, line);
                }
            }
            let name = format!("{table}.{field}");
            let examples = hits.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(", ");
            jp_aggregate(notices, ctr, "JPN_048", EntityType::Feed, "translations.txt", &name, &hits, count,
                format!("{count} Japanese {name} values have no English (en) translation, which GTFS-JP v4 recommends. Examples: {examples}."),
                "Add English translations in translations.txt; for stop names use the romaji used in announcements.");
        }
    }
}

/// JPN_040 row: (file, field, examples, missing rows, total rows).
type JpFieldGap = (&'static str, &'static str, Vec<(String, u64)>, usize, usize);
/// JPN_052 group: (field, examples with lines, count).
type JpFieldHits = (&'static str, Vec<(String, u64)>, usize);
/// JPN_048 field: (table, field, rows of (record id, value, line)).
type JpTranslatedField = (&'static str, &'static str, Vec<(String, String, u64)>);
/// JPN_042 row: (file, field, examples, filled rows).
type JpFieldFill = (&'static str, &'static str, Vec<(String, u64)>, usize);

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod shared_area_tests {
    use super::shared_area_m2;

    /// Shared area in square degrees at the equator, checked in both directions.
    fn shared(a: &[&[(f64, f64)]], b: &[&[(f64, f64)]]) -> f64 {
        let own = |p: &[&[(f64, f64)]]| p.iter().map(|r| r.to_vec()).collect::<Vec<_>>();
        let (ab, ba) = (shared_area_m2(&own(a), &own(b)), shared_area_m2(&own(b), &own(a)));
        assert!((ab - ba).abs() <= ab * 1e-9, "{ab} {ba}");
        ab / (111_195.0 * 111_195.0)
    }

    fn close(value: f64, expected: f64) {
        assert!((value - expected).abs() < 1e-5 * expected.max(0.01), "{value}, expected {expected}");
    }

    #[test]
    fn shared_area_is_exact() {
        // Shapes of a few hundredths of a degree, where the latitude scale is 1.
        let square = [(0.0, 0.0), (0.1, 0.0), (0.1, 0.1), (0.0, 0.1), (0.0, 0.0)];
        let shifted = [(0.05, 0.02), (0.15, 0.02), (0.15, 0.12), (0.05, 0.12), (0.05, 0.02)];
        close(shared(&[&square], &[&shifted]), 0.05 * 0.08);
        close(shared(&[&square], &[&square]), 0.01);
        // Two crossing triangles: their edges cross between the vertex heights. The shared part is
        // the triangle (0.02, 0), (0.08, 0), (0.05, 0.03).
        let left = [(0.0, 0.0), (0.08, 0.0), (0.0, 0.08), (0.0, 0.0)];
        let right = [(0.02, 0.0), (0.1, 0.0), (0.1, 0.08), (0.02, 0.0)];
        close(shared(&[&left], &[&right]), 0.06 * 0.03 / 2.0);
        // A comb with three teeth under a wide bar: several separate shared parts on one height.
        let comb = [
            (0.0, 0.0), (0.09, 0.0), (0.09, 0.05), (0.07, 0.05), (0.07, 0.01), (0.05, 0.01),
            (0.05, 0.05), (0.03, 0.05), (0.03, 0.01), (0.02, 0.01), (0.02, 0.05), (0.0, 0.05), (0.0, 0.0),
        ];
        let bar = [(0.01, 0.02), (0.08, 0.02), (0.08, 0.04), (0.01, 0.04), (0.01, 0.02)];
        close(shared(&[&comb], &[&bar]), (0.01 + 0.02 + 0.01) * 0.02);
        // A hole is not part of its polygon.
        let hole = [(0.02, 0.03), (0.02, 0.07), (0.08, 0.07), (0.08, 0.03), (0.02, 0.03)];
        close(shared(&[&square, &hole], &[&shifted]), 0.05 * 0.08 - 0.03 * 0.04);
        close(shared(&[&square, &hole], &[&hole]), 0.0);
    }

    #[test]
    fn shared_area_shrinks_with_the_latitude() {
        let at = |lat: f64| vec![vec![(0.0, lat), (0.01, lat), (0.01, lat + 0.01), (0.0, lat + 0.01), (0.0, lat)]];
        let ratio = shared_area_m2(&at(59.995), &at(59.995)) / shared_area_m2(&at(-0.005), &at(-0.005));
        assert!((ratio - 0.5).abs() < 1e-3, "{ratio}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k2::agency::AgencyRecord;
    use crate::k2::agency_jp::AgencyJpRecord;
    use crate::k2::attributions::AttributionRecord;
    use crate::k2::calendar::CalendarRecord;
    use crate::k2::fare_attributes::FareAttributeRecord;
    use crate::k2::fare_rules::FareRuleRecord;
    use crate::k2::feed_info::FeedInfoRecord;
    use crate::k2::frequencies::FrequencyRecord;
    use crate::k2::levels::LevelRecord;
    use crate::k2::office_jp::OfficeJpRecord;
    use crate::k2::pathways::PathwayRecord;
    use crate::k2::pattern_jp::PatternJpRecord;
    use crate::k2::routes::RouteRecord;
    use crate::k2::routes_jp::RoutesJpRecord;
    use crate::k2::shapes::ShapeInternTable;
    use crate::k2::stop_times::{StopTimeRecord, StopTimesIndex};
    use crate::k2::stops::StopRecord;
    use crate::k2::transfers::TransferRecord;
    use crate::k2::translations::TranslationRecord;
    use crate::k2::trips::{TripInternTable, TripRecord};

    fn empty() -> (EntityRecords, EntityMap) {
        // This helper represents the synthetic feed used by the legacy JPN_* fixtures to test
        // V3 extension rules. Because the production default is V4, legacy tests must state
        // their profile intent explicitly; V4 behavior is also tested by
        // `v4_profile_treats_v3_extension_files_as_reference_only`.
        let records = EntityRecords {
            gtfs_jp_profile: GtfsJpProfile::V3,
            ..EntityRecords::default()
        };
        (records, EntityMap::default())
    }

    fn route(id: &str) -> RouteRecord {
        RouteRecord {
            route_id: id.into(),
            agency_id: None,
            route_short_name: None,
            route_long_name: None,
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
        }
    }

    /// Creates a basic trip record; adds rid/sid to the intern tables (index 0 is the sentinel).
    fn trip(ti: &mut TripInternTable, id: &str, rid: &str, sid: &str) -> TripRecord {
        let ri = ti.route_ids.len() as u32;
        ti.route_ids.push(SmolStr::new(rid));
        let si = ti.service_ids.len() as u32;
        ti.service_ids.push(SmolStr::new(sid));
        TripRecord {
            trip_id: id.into(),
            route_idx: ri,
            service_idx: si,
            shape_idx: 0,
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
        }
    }

    /// Creates a trip record with shape and direction; adds values to the intern tables.
    fn trip_s(
        ti: &mut TripInternTable,
        id: &str,
        rid: &str,
        sid: &str,
        shape: &str,
        dir: Option<u32>,
    ) -> TripRecord {
        let mut t = trip(ti, id, rid, sid);
        t.direction_id = dir;
        if !shape.is_empty() {
            let shi = ti.shape_ids.len() as u32;
            ti.shape_ids.push(SmolStr::new(shape));
            t.shape_idx = shi;
        }
        t
    }

    fn stop(id: &str) -> StopRecord {
        StopRecord {
            stop_id: id.into(),
            stop_code: None,
            stop_name: None,
            stop_lat: None,
            stop_lon: None,
            location_type: None,
            stop_timezone: None,
            wheelchair_boarding: None,
            stop_access: None,
            level_id: None,
            tts_stop_name: None,
            row: Default::default(),
            line: 2,
            ..Default::default()
        }
    }

    // ── RTS_002 ───────────────────────────────────────────────────────────────

    /// A whitespace-only `parent_station` is EMPTY — all three rules must read it this way.
    ///
    /// 🔴 Regression (measured in run 7): while `STP_009`'s FK comparison was changed to raw
    /// values, three `is_empty()` checks in the same block were skipped. Reading raw values
    /// treated `" "` as populated and changed `STP_036` from 0 -> 14 in `tfs-535` — in a feed
    /// with a byte-for-byte identical archive, so catalog drift cannot explain it.
    ///
    /// Two separate questions, two separate reads: POPULATED always uses `trim()`, ID always uses raw.
    #[test]
    fn whitespace_only_parent_station_counts_as_absent() {
        let (mut recs, mut map) = empty();
        map.stops.insert("STATION".into(), 0);
        let mut station = stop("STATION");
        station.location_type = Some(1);
        station
            .row
            .insert("parent_station".to_string(), " ".to_string());
        recs.stops = vec![station];
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "STP_036"),
            "yalnız boşluk taşıyan parent_station DOLU sayılmamalı: {:?}",
            result
                .notices
                .iter()
                .map(|n| &n.rule_id)
                .collect::<Vec<_>>()
        );
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "STP_009"),
            "boş parent için FK ihlali de üretilmemeli"
        );
    }

    /// STP_036 must still fire for a genuinely populated parent_station — keep the gate narrow.
    #[test]
    fn station_with_real_parent_still_produces_stp_036() {
        let (mut recs, mut map) = empty();
        map.stops.insert("STATION".into(), 0);
        map.stops.insert("PARENT".into(), 1);
        let mut station = stop("STATION");
        station.location_type = Some(1);
        station
            .row
            .insert("parent_station".to_string(), "PARENT".to_string());
        let mut parent = stop("PARENT");
        parent.location_type = Some(1);
        // Both records must be in `recs.stops`: `map.stops` indexes this vector.
        recs.stops = vec![station, parent];
        let result = check(&recs, &map, 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "STP_036"),
            "istasyonun GERÇEK parent'ı varsa STP_036 ateşlemeli: {:?}",
            result
                .notices
                .iter()
                .map(|n| &n.rule_id)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn invalid_agency_ref_in_route_produces_rts_002() {
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        recs.routes = vec![RouteRecord {
            agency_id: Some("NONEXISTENT".into()),
            ..route("R1")
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "RTS_002"));
    }

    #[test]
    fn xfl_013_lists_routes_and_services_per_direction() {
        let (mut recs, map) = empty();
        let mut ti = TripInternTable::new();
        recs.trips = vec![
            trip_s(&mut ti, "T1", "R1", "WD", "S1", Some(0)),
            trip_s(&mut ti, "T2", "R2", "WD", "S1", Some(0)),
            trip_s(&mut ti, "T3", "R1", "SAT", "S1", Some(1)),
        ];
        recs.trip_interns = ti;
        let result = check(&recs, &map, 20260515);
        let xfl: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "XFL_013")
            .collect();
        assert_eq!(
            xfl.len(),
            1,
            "tek XFL_013 bekleniyor: {:?}",
            xfl.iter().map(|n| &n.message).collect::<Vec<_>>()
        );
        let m = &xfl[0].message;
        assert!(
            m.contains("R1") && m.contains("R2"),
            "gidiş iki hattı listelemeli: {m}"
        );
        assert!(
            m.contains("WD") && m.contains("SAT"),
            "takvimler listelenmeli: {m}"
        );
        assert!(
            m.contains("Outbound") && m.contains("Inbound"),
            "yön etiketleri olmalı: {m}"
        );
        let d = xfl[0].details.as_ref().expect("details olmalı");
        assert_eq!(d.get("fwd_routes").map(String::as_str), Some("R1, R2"));
        assert_eq!(d.get("bwd_routes").map(String::as_str), Some("R1"));
        assert_eq!(d.get("bwd_services").map(String::as_str), Some("SAT"));
    }

    // ── BKR_015: prior_notice_service_id → calendar/calendar_dates ──────────────

    fn booking_rule(
        id: &str,
        btype: Option<u8>,
        svc: Option<&str>,
    ) -> crate::k2::booking_rules::BookingRuleRecord {
        crate::k2::booking_rules::BookingRuleRecord {
            booking_rule_id: id.into(),
            booking_type: btype,
            prior_notice_duration_min: None,
            prior_notice_duration_max: None,
            prior_notice_last_day: None,
            prior_notice_last_time: None,
            prior_notice_start_day: None,
            prior_notice_start_time: None,
            prior_notice_service_id: svc.map(str::to_string),
            row: Default::default(),
            line: 2,
        }
    }

    /// Builds the stop_times index from one Flex row (with pickup/drop_off booking_rule_id).
    fn stm_index_with_booking_rules(
        pickup: Option<&str>,
        drop_off: Option<&str>,
    ) -> crate::k2::stop_times::StopTimesIndex {
        use crate::k2::stop_times::{StopTimeRecord, StopTimesIndex};
        StopTimesIndex::from_records(&[StopTimeRecord {
            trip_id: "T1".into(),
            stop_sequence: Some(1),
            start_pickup_drop_off_window: Some((9, 0, 0)),
            end_pickup_drop_off_window: Some((17, 0, 0)),
            location_id: Some("Z1".into()),
            pickup_booking_rule_id: pickup.map(Into::into),
            drop_off_booking_rule_id: drop_off.map(Into::into),
            line: 2,
            ..Default::default()
        }])
    }

    #[test]
    fn unknown_pickup_booking_rule_produces_bkr_017() {
        let (mut recs, map) = empty();
        recs.booking_rules = vec![booking_rule("BR1", Some(2), None)];
        recs.stop_times_index = stm_index_with_booking_rules(Some("MISSING_BR"), None);
        let result = check(&recs, &map, 20260515);
        let n = result
            .notices
            .iter()
            .find(|n| n.rule_id == "BKR_017")
            .expect("BKR_017 bekleniyor");
        assert_eq!(n.file.as_deref(), Some("stop_times.txt"));
        assert_eq!(n.field.as_deref(), Some("pickup_booking_rule_id"));
    }

    #[test]
    fn unknown_drop_off_booking_rule_produces_bkr_018() {
        let (mut recs, map) = empty();
        recs.booking_rules = vec![booking_rule("BR1", Some(2), None)];
        recs.stop_times_index = stm_index_with_booking_rules(None, Some("MISSING_BR"));
        let result = check(&recs, &map, 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "BKR_018"
                && n.field.as_deref() == Some("drop_off_booking_rule_id")),
            "BKR_018 bekleniyor"
        );
    }

    #[test]
    fn known_booking_rule_silent_for_bkr_017_018() {
        let (mut recs, map) = empty();
        recs.booking_rules = vec![booking_rule("BR1", Some(2), None)];
        recs.stop_times_index = stm_index_with_booking_rules(Some("BR1"), Some("BR1"));
        let result = check(&recs, &map, 20260515);
        assert!(
            !result
                .notices
                .iter()
                .any(|n| n.rule_id == "BKR_017" || n.rule_id == "BKR_018"),
            "tanımlı booking_rule_id → notice yok"
        );
    }

    #[test]
    fn unknown_prior_notice_service_produces_bkr_015() {
        let (mut recs, map) = empty();
        recs.booking_rules = vec![booking_rule("BR1", Some(2), Some("MISSING_SVC"))];
        let result = check(&recs, &map, 20260515);
        let n = result
            .notices
            .iter()
            .find(|n| n.rule_id == "BKR_015")
            .expect("BKR_015 bekleniyor");
        assert_eq!(n.file.as_deref(), Some("booking_rules.txt"));
        assert_eq!(n.field.as_deref(), Some("prior_notice_service_id"));
    }

    #[test]
    fn known_prior_notice_service_silent_for_bkr_015() {
        let (mut recs, mut map) = empty();
        map.services.insert("SVC1".to_string());
        recs.booking_rules = vec![booking_rule("BR1", Some(2), Some("SVC1"))];
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "BKR_015"),
            "tanımlı service_id → BKR_015 üretilmemeli"
        );
    }

    #[test]
    fn bkr_015_defers_to_bkr_014_when_field_is_forbidden() {
        // For booking_type=1 the field is already forbidden (BKR_014, K2) → no second notice for the same field.
        let (mut recs, map) = empty();
        recs.booking_rules = vec![booking_rule("BR1", Some(1), Some("MISSING_SVC"))];
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "BKR_015"),
            "type=1'de BKR_015 susmalı (BKR_014 kapsıyor)"
        );
    }

    #[test]
    fn bkr_015_checks_rows_with_unreadable_booking_type() {
        // If booking_type is unreadable, BKR_014 is also silent → do not leave the reference unchecked.
        let (mut recs, map) = empty();
        recs.booking_rules = vec![booking_rule("BR1", None, Some("MISSING_SVC"))];
        let result = check(&recs, &map, 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "BKR_015"),
            "booking_type okunamayan satırda BKR_015 çalışmalı"
        );
    }

    #[test]
    fn xfl_013_silent_for_single_direction() {
        let (mut recs, map) = empty();
        let mut ti = TripInternTable::new();
        recs.trips = vec![
            trip_s(&mut ti, "T1", "R1", "WD", "S1", Some(0)),
            trip_s(&mut ti, "T2", "R1", "WD", "S1", Some(0)),
        ];
        recs.trip_interns = ti;
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "XFL_013"),
            "tek yön → XFL_013 üretilmemeli"
        );
    }

    // ── TRP_002 ───────────────────────────────────────────────────────────────

    #[test]
    fn invalid_route_ref_in_trip_produces_trp_002() {
        let (mut recs, map) = empty();
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip(&mut ti, "T1", "MISSING_ROUTE", "SVC1")];
        recs.trip_interns = ti;
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRP_002"));
    }

    // ── TRP_003 ───────────────────────────────────────────────────────────────

    #[test]
    fn invalid_service_ref_in_trip_produces_trp_003() {
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip(&mut ti, "T1", "R1", "MISSING_SERVICE")];
        recs.trip_interns = ti;
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRP_003"));
    }

    // ── TRP_004 ───────────────────────────────────────────────────────────────

    #[test]
    fn invalid_shape_ref_in_trip_produces_trp_004() {
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        map.services.insert("SVC1".into());
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip_s(&mut ti, "T1", "R1", "SVC1", "MISSING_SHAPE", None)];
        recs.trip_interns = ti;
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRP_004"));
    }

    /// Measurement, corpus run 16: per-trip emission produced 32,797 findings in `mdb-3412`.
    /// The defective object is the REFERENCED route. N trips using the same dangling `shape_id`
    /// must produce ONE finding, with the count in `details.affected_trips`.
    #[test]
    fn trp_004_collapses_many_trips_of_one_dangling_shape_into_a_single_notice() {
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        map.services.insert("SVC1".into());
        let mut ti = TripInternTable::new();
        recs.trips = vec![
            trip_s(&mut ti, "T1", "R1", "SVC1", "MISSING_SHAPE", None),
            trip_s(&mut ti, "T2", "R1", "SVC1", "MISSING_SHAPE", None),
            trip_s(&mut ti, "T3", "R1", "SVC1", "MISSING_SHAPE", None),
        ];
        recs.trip_interns = ti;
        let result = check(&recs, &map, 20260515);
        let found: Vec<&Notice> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "TRP_004")
            .collect();
        assert_eq!(found.len(), 1, "üç sefer tek güzergah bulgusu vermeli");
        assert_eq!(found[0].entity_id.as_deref(), Some("MISSING_SHAPE"));
        let details = found[0].details.as_ref().expect("details bekleniyor");
        assert_eq!(details.get("affected_trips").map(String::as_str), Some("3"));
        assert_eq!(details.get("example_trip").map(String::as_str), Some("T1"));
    }

    /// Two different dangling routes produce two findings, ordered deterministically by `shape_id`.
    #[test]
    fn trp_004_emits_one_notice_per_distinct_shape_in_sorted_order() {
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        map.services.insert("SVC1".into());
        let mut ti = TripInternTable::new();
        recs.trips = vec![
            trip_s(&mut ti, "T1", "R1", "SVC1", "ZZ_SHAPE", None),
            trip_s(&mut ti, "T2", "R1", "SVC1", "AA_SHAPE", None),
        ];
        recs.trip_interns = ti;
        let result = check(&recs, &map, 20260515);
        let ids: Vec<&str> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "TRP_004")
            .filter_map(|n| n.entity_id.as_deref())
            .collect();
        assert_eq!(ids, vec!["AA_SHAPE", "ZZ_SHAPE"]);
    }

    /// `mdb-992`: `shape_id` contained only whitespace and the rule said "' ' route not
    /// defined". The field is optional; a value empty after trimming is an EMPTY FIELD.
    /// `DQ_016` reports surrounding whitespace, and K7 suppression cannot see this (the
    /// trimmed counterpart, the empty string, is not in the target set), so protection stops at emission.
    #[test]
    fn trp_004_treats_a_whitespace_only_shape_id_as_an_empty_field() {
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        map.services.insert("SVC1".into());
        // `\0`: mdb-922, tfs-276.
        for blank in [" ", "\0", " \0"] {
            let mut ti = TripInternTable::new();
            recs.trips = vec![trip_s(&mut ti, "T1", "R1", "SVC1", blank, None)];
            recs.trip_interns = ti;
            let result = check(&recs, &map, 20260515);
            assert!(
                !result.notices.iter().any(|n| n.rule_id == "TRP_004"),
                "yalnız boşluk taşıyan shape_id sarkan referans değildir: {blank:?}"
            );
        }
    }

    // ── STM_001 ───────────────────────────────────────────────────────────────

    #[test]
    fn invalid_trip_ref_in_stop_times_produces_stm_001() {
        let (mut recs, map) = empty();
        recs.stop_times = vec![StopTimeRecord {
            trip_id: "MISSING".into(),
            stop_id: "S1".into(),
            stop_sequence: Some(1),
            line: 2,
            ..Default::default()
        }];
        recs.stop_times_index = StopTimesIndex::from_records(&recs.stop_times);
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "STM_001"));
    }

    // ── STM_002 ───────────────────────────────────────────────────────────────

    #[test]
    fn invalid_stop_ref_in_stop_times_produces_stm_002() {
        let (mut recs, mut map) = empty();
        map.trips.insert("T1".into(), 0);
        recs.stop_times = vec![StopTimeRecord {
            trip_id: "T1".into(),
            stop_id: "MISSING_STOP".into(),
            stop_sequence: Some(1),
            line: 2,
            ..Default::default()
        }];
        recs.stop_times_index = StopTimesIndex::from_records(&recs.stop_times);
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "STM_002"));
    }

    #[test]
    fn stm002_includes_using_trip_route_service_and_flex_window() {
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        map.services.insert("SVC1".into());
        map.trips.insert("T1".into(), 0);
        map.geojson_location_ids.insert("MISSING_STOP".into());
        recs.calendars = vec![CalendarRecord {
            service_id: "SVC1".into(),
            days: [
                Some(1),
                Some(1),
                Some(1),
                Some(1),
                Some(1),
                Some(0),
                Some(0),
            ],
            start_date: None,
            end_date: None,
            row: RowMap::from([("service_name".into(), "Weekday service".into())]),
            line: 2,
        }];
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip(&mut ti, "T1", "R1", "SVC1")];
        recs.trip_interns = ti;
        recs.stop_times = vec![StopTimeRecord {
            trip_id: "T1".into(),
            stop_id: "MISSING_STOP".into(),
            stop_sequence: Some(1),
            pickup_booking_rule_id: Some("booking_route_R1".into()),
            drop_off_booking_rule_id: Some("booking_route_R1".into()),
            line: 2,
            ..Default::default()
        }];
        recs.stop_times_index = StopTimesIndex::from_records(&recs.stop_times);
        for flex in recs.stop_times_index.flex_map.values_mut() {
            flex.context_window_start = Some((6, 0, 0));
            flex.context_window_end = Some((21, 0, 0));
        }
        let result = check(&recs, &map, 20260515);
        let finding = result
            .notices
            .iter()
            .find(|n| n.rule_id == "STM_002")
            .unwrap();
        let details = finding.details.as_ref().expect("trip context");
        assert_eq!(details.get("trip_count").map(String::as_str), Some("1"));
        assert_eq!(
            details.get("example_1_trip_id").map(String::as_str),
            Some("T1")
        );
        assert_eq!(
            details.get("example_1_route_id").map(String::as_str),
            Some("R1")
        );
        assert_eq!(
            details.get("example_1_service_id").map(String::as_str),
            Some("SVC1")
        );
        assert_eq!(
            details.get("example_1_service_name").map(String::as_str),
            Some("Weekday service")
        );
        assert_eq!(
            details.get("example_1_window_start").map(String::as_str),
            Some("06:00:00")
        );
        assert_eq!(
            details.get("example_1_window_end").map(String::as_str),
            Some("21:00:00")
        );
        assert_eq!(
            details.get("geojson_location").map(String::as_str),
            Some("true")
        );
        assert_eq!(details.get("example_1_departure"), None);
    }

    // ── RTS_012 ───────────────────────────────────────────────────────────────

    #[test]
    fn route_with_no_trips_produces_rts_012() {
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        recs.routes = vec![route("R1")];
        // trips empty → route unused
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "RTS_012"));
    }

    // ── CAL_011 ───────────────────────────────────────────────────────────────

    #[test]
    fn unused_service_produces_cal_011() {
        let (mut recs, _map) = empty();
        recs.calendars = vec![CalendarRecord {
            service_id: "UNUSED".into(),
            days: [Some(1); 7],
            start_date: None,
            end_date: None,
            row: Default::default(),
            line: 2,
        }];
        // trips empty → service unused
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "CAL_011"));
    }

    // ── FRQ_001 ───────────────────────────────────────────────────────────────

    #[test]
    fn invalid_trip_ref_in_frequencies_produces_frq_001() {
        let (mut recs, map) = empty();
        recs.frequencies = vec![FrequencyRecord {
            trip_id: "MISSING".into(),
            start_time: None,
            end_time: None,
            headway_secs: Some(600),
            exact_times: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "FRQ_001"));
    }

    // ── TRF_006 ───────────────────────────────────────────────────────────────

    #[test]
    fn invalid_from_trip_in_transfer_produces_trf_006() {
        let (mut recs, map) = empty();
        recs.transfers = vec![TransferRecord {
            from_stop_id: "S1".into(),
            to_stop_id: "S2".into(),
            transfer_type: Some(3),
            min_transfer_time: None,
            from_trip_id: Some("MISSING_TRIP".into()),
            to_trip_id: None,
            from_route_id: None,
            to_route_id: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRF_006"));
    }

    #[test]
    fn transfer_time_of_24_hours_produces_trf_010() {
        let (mut recs, map) = empty();
        recs.transfers = vec![TransferRecord {
            from_stop_id: "S1".into(),
            to_stop_id: "S2".into(),
            transfer_type: Some(2),
            min_transfer_time: Some(86_400),
            from_trip_id: None,
            to_trip_id: None,
            from_route_id: None,
            to_route_id: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRF_010"));
    }
    #[test]
    fn transfer_walking_speed_over_two_mps_produces_trf_020() {
        let (mut recs, mut map) = empty();
        let mut a = stop("S1");
        a.stop_lat = Some(41.0);
        a.stop_lon = Some(29.0);
        let mut b = stop("S2");
        b.stop_lat = Some(41.01);
        b.stop_lon = Some(29.0);
        recs.stops = vec![a, b];
        map.stops.insert("S1".into(), 0);
        map.stops.insert("S2".into(), 1);
        recs.transfers = vec![TransferRecord {
            from_stop_id: "S1".into(),
            to_stop_id: "S2".into(),
            transfer_type: Some(2),
            min_transfer_time: Some(60),
            from_trip_id: None,
            to_trip_id: None,
            from_route_id: None,
            to_route_id: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRF_020"));
        // Planner context: both stops, the time and the distance (details only).
        let d = result
            .notices
            .iter()
            .find(|n| n.rule_id == "TRF_020")
            .and_then(|n| n.details.as_ref())
            .expect("TRF_020 details");
        assert_eq!(d.get("from_stop_id").map(String::as_str), Some("S1"));
        assert_eq!(d.get("to_stop_id").map(String::as_str), Some("S2"));
        assert_eq!(d.get("min_transfer_time").map(String::as_str), Some("60"));
        assert_eq!(d.get("distance_m").map(String::as_str), Some("1112"));
    }

    #[test]
    fn zero_transfer_time_is_reported_only_beyond_100_m() {
        // min_transfer_time = 0: 56 m (same-platform style) stays silent, 1.1 km is reported.
        let run = |lat2: f64| {
            let (mut recs, mut map) = empty();
            let mut a = stop("S1");
            a.stop_lat = Some(41.0);
            a.stop_lon = Some(29.0);
            let mut b = stop("S2");
            b.stop_lat = Some(lat2);
            b.stop_lon = Some(29.0);
            recs.stops = vec![a, b];
            map.stops.insert("S1".into(), 0);
            map.stops.insert("S2".into(), 1);
            recs.transfers = vec![TransferRecord {
                from_stop_id: "S1".into(),
                to_stop_id: "S2".into(),
                transfer_type: Some(2),
                min_transfer_time: Some(0),
                from_trip_id: None,
                to_trip_id: None,
                from_route_id: None,
                to_route_id: None,
                row: Default::default(),
                line: 2,
            }];
            check(&recs, &map, 20260515)
                .notices
                .into_iter()
                .filter(|n| n.rule_id == "TRF_020")
                .collect::<Vec<_>>()
        };
        assert!(run(41.0005).is_empty(), "56 m with 0 s is not reported");
        let hits = run(41.01);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].observed_value.as_deref(), Some("1112 m in 0 s"));
    }

    // ── TRF_013 ───────────────────────────────────────────────────────────────

    #[test]
    fn type4_transfer_missing_trip_ids_produces_trf_013() {
        let (mut recs, map) = empty();
        recs.transfers = vec![TransferRecord {
            from_stop_id: "S1".into(),
            to_stop_id: "S2".into(),
            transfer_type: Some(4),
            min_transfer_time: None,
            from_trip_id: None, // missing
            to_trip_id: None,   // missing
            from_route_id: None,
            to_route_id: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRF_013"));
    }

    // ── FAR_008 ───────────────────────────────────────────────────────────────

    #[test]
    fn invalid_agency_ref_in_fare_produces_far_008() {
        let (mut recs, map) = empty();
        recs.fare_attributes = vec![FareAttributeRecord {
            fare_id: "F1".into(),
            price: Some(2.0),
            currency_type: "TRY".into(),
            payment_method: Some(0),
            transfers: None,
            transfer_duration: None,
            agency_id: Some("MISSING_AGENCY".into()),
            columns: Default::default(),
            values: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "FAR_008"));
    }

    // ── FRL_001 ───────────────────────────────────────────────────────────────

    #[test]
    fn invalid_fare_ref_in_fare_rules_produces_frl_001() {
        let (mut recs, map) = empty();
        recs.fare_rules = vec![FareRuleRecord {
            fare_id: "MISSING_FARE".into(),
            route_id: None,
            origin_id: None,
            destination_id: None,
            contains_id: None,
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "FRL_001"));
    }

    /// A whitespace-only fare_id is FRL_010's missing value (K2), not an undefined fare.
    #[test]
    fn whitespace_only_fare_id_is_not_frl_001() {
        let (mut recs, map) = empty();
        recs.fare_rules = vec![FareRuleRecord {
            fare_id: " ".into(),
            route_id: None,
            origin_id: None,
            destination_id: None,
            contains_id: None,
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "FRL_001"));
    }

    /// ONE notice per DISTINCT ID even when the same undefined fare_id appears hundreds of times.
    /// Real case (mdb-2837): fare_attributes.txt absent + 1,128,840 fare_rules rows → row-level
    /// emission produced 1.1M notices and took 178 s; distinct aggregation reduced it to 486 and 2.8 s.
    #[test]
    fn repeated_invalid_fare_ref_produces_one_frl_001_per_distinct_id() {
        let (mut recs, map) = empty();
        recs.fare_rules = (0..50)
            .map(|i| FareRuleRecord {
                fare_id: if i % 2 == 0 {
                    "MISSING_A".into()
                } else {
                    "MISSING_B".into()
                },
                route_id: None,
                origin_id: None,
                destination_id: None,
                contains_id: None,
                line: (i + 2) as u64,
            })
            .collect();
        let result = check(&recs, &map, 20260515);
        let hits: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "FRL_001")
            .collect();
        assert_eq!(
            hits.len(),
            2,
            "2 distinct fare_id → 2 notice, alınan: {}",
            hits.len()
        );
        // Preserve the row-count information (repeated 25 times).
        assert!(
            hits.iter().all(|n| n.message.contains("25 fare_rules")),
            "mesaj kaç satırda tekrarladığını taşımalı: {:?}",
            hits.iter().map(|n| &n.message).collect::<Vec<_>>()
        );
    }

    /// Undefined zone_id also gets one notice per distinct ID (FRL_003/004).
    #[test]
    fn repeated_invalid_zone_ref_produces_one_notice_per_distinct_zone() {
        let (mut recs, mut map) = empty();
        map.fare_attrs.insert("F1".into(), Default::default());
        recs.fare_rules = (0..30)
            .map(|i| FareRuleRecord {
                fare_id: "F1".into(),
                route_id: None,
                origin_id: Some("NO_ZONE".into()),
                destination_id: Some("NO_ZONE".into()),
                contains_id: None,
                line: (i + 2) as u64,
            })
            .collect();
        let result = check(&recs, &map, 20260515);
        assert_eq!(
            result
                .notices
                .iter()
                .filter(|n| n.rule_id == "FRL_003")
                .count(),
            1
        );
        assert_eq!(
            result
                .notices
                .iter()
                .filter(|n| n.rule_id == "FRL_004")
                .count(),
            1
        );
    }

    // ── LVL_004 ───────────────────────────────────────────────────────────────

    #[test]
    fn unreferenced_level_produces_lvl_004() {
        let (mut recs, _map) = empty();
        recs.levels = vec![LevelRecord {
            level_id: "L1".into(),
            level_index: Some(0.0),
            level_name: None,
            row: Default::default(),
            line: 2,
        }];
        // stop is empty → level is unused
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "LVL_004"));
    }

    // ── ATR_009 ───────────────────────────────────────────────────────────────

    #[test]
    fn attribution_with_multiple_refs_produces_atr_009() {
        let (mut recs, _map) = empty();
        recs.attributions = vec![AttributionRecord {
            attribution_id: None,
            organization_name: "Org".into(),
            is_producer: Some(1),
            is_operator: None,
            is_authority: None,
            agency_id: Some("A1".into()),
            route_id: Some("R1".into()), // both agency and route → error
            trip_id: None,
            attribution_url: None,
            attribution_email: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "ATR_009"));
    }

    // ── XFL_002 ───────────────────────────────────────────────────────────────

    #[test]
    fn trip_without_stop_times_produces_xfl_002() {
        let (mut recs, mut map) = empty();
        map.trips.insert("T1".into(), 0);
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip(&mut ti, "T1", "R1", "SVC1")];
        recs.trip_interns = ti;
        // stop_times is empty → no record for T1
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "XFL_002"));
        // Planner context: the trip's calendar (details only).
        let service = result
            .notices
            .iter()
            .find(|n| n.rule_id == "XFL_002")
            .and_then(|n| n.details.as_ref())
            .and_then(|d| d.get("service_id").cloned());
        assert!(service.is_some_and(|s| !s.is_empty()));
    }

    /// A whitespace-only trip_id is TRP_001's (missing id), not a trip without times.
    #[test]
    fn whitespace_only_trip_id_is_not_xfl_002() {
        let (mut recs, map) = empty();
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip(&mut ti, " ", "R1", "SVC1")];
        recs.trip_interns = ti;
        let result = check(&recs, &map, 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "XFL_002"));
    }

    // ── XFL_008 ───────────────────────────────────────────────────────────────

    #[test]
    fn pathway_with_missing_stop_produces_pth_002() {
        let (mut recs, map) = empty();
        recs.pathways = vec![PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "MISSING".into(),
            to_stop_id: "S2".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(1),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "PTH_002"));
    }

    fn stop_ctx(id: &str, lt: Option<u32>, parent: &str) -> StopRecord {
        let mut s = stop(id);
        s.location_type = lt;
        if !parent.is_empty() {
            s.row
                .insert("parent_station".to_string(), parent.to_string());
        }
        s
    }

    #[test]
    fn pth_014_nested_station_no_false_positive() {
        // Nested modeling (#49): station ST → platform PL(parent=ST) →
        // boarding BA(parent=PL); concourse CN(parent=ST). The CN→BA pathway is within the
        // SAME station; station_context must resolve to the top station (ST) → PTH_014 MUST NOT fire.
        let (mut recs, map) = empty();
        recs.stops = vec![
            stop_ctx("ST", Some(1), ""),   // station
            stop_ctx("PL", Some(0), "ST"), // platform (parent=station)
            stop_ctx("BA", Some(4), "PL"), // boarding area (parent=platform) — 2 levels
            stop_ctx("CN", Some(3), "ST"), // generic node (parent=station)
        ];
        recs.pathways = vec![PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "CN".into(),
            to_stop_id: "BA".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(1),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "PTH_014"),
            "iç içe istasyonda PTH_014 sahte-pozitif çıkmamalı"
        );
    }

    #[test]
    fn pth_014_genuine_cross_station_fires() {
        // Real boundary violation: PA(parent=A) ↔ PB(parent=B), A≠B → PTH_014 MUST fire.
        let (mut recs, map) = empty();
        recs.stops = vec![
            stop_ctx("A", Some(1), ""),
            stop_ctx("B", Some(1), ""),
            stop_ctx("PA", Some(0), "A"),
            stop_ctx("PB", Some(0), "B"),
        ];
        recs.pathways = vec![PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "PA".into(),
            to_stop_id: "PB".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(1),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "PTH_014"),
            "gerçek cross-station geçidinde PTH_014 çıkmalı"
        );
    }

    /// #187 · MBTA `dwnxg-385/386` (Winter Street Concourse, Park St ↔ Downtown
    /// Crossing): both endpoints are generic nodes (lt=3), one WITHOUT COORDINATES — generic
    /// node coordinates are optional in GTFS. Declared `length` is 142.34 m, far below the
    /// 300 m guard → PTH_014 MUST NOT fire.
    #[test]
    fn pth_014_short_declared_length_without_coordinate_is_suppressed() {
        let (mut recs, map) = empty();
        let mut with_coord = stop_ctx("N_A", Some(3), "A");
        with_coord.stop_lat = Some(42.3564);
        with_coord.stop_lon = Some(-71.0624);
        recs.stops = vec![
            stop_ctx("A", Some(1), ""),
            stop_ctx("B", Some(1), ""),
            with_coord,
            stop_ctx("N_B", Some(3), "B"), // generic node without coordinates
        ];
        recs.pathways = vec![PathwayRecord {
            pathway_id: "dwnxg-385".into(),
            from_stop_id: "N_A".into(),
            to_stop_id: "N_B".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(0),
            length: Some(142.3416),
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "PTH_014"),
            "koordinatsız uçta kısa beyan edilen length PTH_014'ü bastırmalı: {:?}",
            result
                .notices
                .iter()
                .filter(|n| n.rule_id == "PTH_014")
                .collect::<Vec<_>>()
        );
    }

    /// The guard checks the VALUE of `length`, not its PRESENCE: a long declaration must still
    /// fire when coordinates are absent, or writing length would disable the rule.
    #[test]
    fn pth_014_long_declared_length_without_coordinate_fires() {
        let (mut recs, map) = empty();
        recs.stops = vec![
            stop_ctx("A", Some(1), ""),
            stop_ctx("B", Some(1), ""),
            stop_ctx("N_A", Some(3), "A"),
            stop_ctx("N_B", Some(3), "B"),
        ];
        recs.pathways = vec![PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "N_A".into(),
            to_stop_id: "N_B".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(0),
            length: Some(5_000.0),
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "PTH_014"),
            "5 km'lik beyan cross-station PTH_014'ü tetiklemeli"
        );
    }

    /// Priority decision (#187): the guard asks for WALKING distance. Coordinate distance is
    /// straight-line, not walking distance; if the pathway declares its own `length`, use that
    /// direct measurement before coordinates.
    #[test]
    fn pth_014_declared_length_outranks_coordinates() {
        let (mut recs, map) = empty();
        let mut from = stop_ctx("N_A", Some(3), "A");
        from.stop_lat = Some(42.3564);
        from.stop_lon = Some(-71.0624);
        let mut to = stop_ctx("N_B", Some(3), "B");
        to.stop_lat = Some(42.4064); // ~5,5 km kuzey
        to.stop_lon = Some(-71.0624);
        recs.stops = vec![
            stop_ctx("A", Some(1), ""),
            stop_ctx("B", Some(1), ""),
            from,
            to,
        ];
        recs.pathways = vec![PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "N_A".into(),
            to_stop_id: "N_B".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(0),
            length: Some(10.0),
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "PTH_014"),
            "geçerli kısa length beyanı, uzak koordinatlara rağmen PTH_014'ü bastırmalı: {:?}",
            result
                .notices
                .iter()
                .filter(|n| n.rule_id == "PTH_014")
                .collect::<Vec<_>>()
        );
    }

    /// PTH_006 reports a negative `length` but still returns the value; an invalid
    /// declaration must not count as distance evidence → the rule takes its normal path.
    #[test]
    fn pth_014_negative_declared_length_is_not_distance_evidence() {
        let (mut recs, map) = empty();
        recs.stops = vec![
            stop_ctx("A", Some(1), ""),
            stop_ctx("B", Some(1), ""),
            stop_ctx("N_A", Some(3), "A"),
            stop_ctx("N_B", Some(3), "B"),
        ];
        recs.pathways = vec![PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "N_A".into(),
            to_stop_id: "N_B".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(0),
            length: Some(-1.0),
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "PTH_014"),
            "negatif length bastırma kanıtı olmamalı"
        );
    }

    #[test]
    fn pth_014_entrance_cross_station_suppressed() {
        // A-narrowing (VBB mdb-782): a pathway between the ENTRANCES (lt=2) of two different
        // stations is a legitimate street-level transfer walk (Alexanderplatz ↔ Memhardstr.,
        // Spandau ↔ Rathaus Spandau) → PTH_014 MUST NOT fire.
        let (mut recs, map) = empty();
        recs.stops = vec![
            stop_ctx("A", Some(1), ""),
            stop_ctx("B", Some(1), ""),
            stop_ctx("EA", Some(2), "A"), // entrance to station A
            stop_ctx("EB", Some(2), "B"), // entrance to station B
        ];
        recs.pathways = vec![PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "EA".into(),
            to_stop_id: "EB".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(1),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "PTH_014"),
            "giriş↔giriş istasyon-arası pathway PTH_014 üretmemeli (meşru aktarma)"
        );
    }

    #[test]
    fn pth_014_short_distance_cross_station_suppressed() {
        // Internal location (platform) ↔ internal location, different stations BUT endpoints ~110 m apart
        // (VBB Potsdam "Platz der Einheit" child-stop pattern) → legitimate walk,
        // PTH_014 MUST NOT fire (distance guard).
        let (mut recs, map) = empty();
        let mut pa = stop_ctx("PA", Some(0), "A");
        pa.stop_lat = Some(52.4000);
        pa.stop_lon = Some(13.0000);
        let mut pb = stop_ctx("PB", Some(0), "B");
        pb.stop_lat = Some(52.4010); // ~111 m kuzey
        pb.stop_lon = Some(13.0000);
        recs.stops = vec![
            stop_ctx("A", Some(1), ""),
            stop_ctx("B", Some(1), ""),
            pa,
            pb,
        ];
        recs.pathways = vec![PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "PA".into(),
            to_stop_id: "PB".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(1),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "PTH_014"),
            "kısa mesafeli (~110 m) cross-station pathway PTH_014 üretmemeli"
        );
    }

    #[test]
    fn pth_014_far_distance_cross_station_fires() {
        // Internal↔internal, different stations AND distant endpoints (~5.5 km) → possible wrong
        // stop_id reference; PTH_014 MUST fire (distance guard must not suppress it).
        let (mut recs, map) = empty();
        let mut pa = stop_ctx("PA", Some(0), "A");
        pa.stop_lat = Some(52.4000);
        pa.stop_lon = Some(13.0000);
        let mut pb = stop_ctx("PB", Some(0), "B");
        pb.stop_lat = Some(52.4500); // ~5.5 km kuzey
        pb.stop_lon = Some(13.0000);
        recs.stops = vec![
            stop_ctx("A", Some(1), ""),
            stop_ctx("B", Some(1), ""),
            pa,
            pb,
        ];
        recs.pathways = vec![PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "PA".into(),
            to_stop_id: "PB".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(1),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "PTH_014"),
            "uzak (~5.5 km) cross-station pathway PTH_014 üretmeli"
        );
    }

    // ── XFL_009 ───────────────────────────────────────────────────────────────

    #[test]
    fn stop_with_missing_level_produces_stp_015() {
        let (mut recs, _map) = empty();
        recs.stops = vec![StopRecord {
            level_id: Some("MISSING_LEVEL".into()),
            ..stop("S1")
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "STP_015"));
    }

    // ── AGN_005 ───────────────────────────────────────────────────────────────

    fn agency_tz(id: &str, tz: &str) -> AgencyRecord {
        AgencyRecord {
            agency_id: Some(id.into()),
            agency_name: id.into(),
            agency_url: "https://a.com".into(),
            agency_timezone: tz.into(),
            agency_lang: None,
            agency_phone: None,
            agency_fare_url: None,
            agency_email: None,
            agency_cemv_support: None,
            row: Default::default(),
            line: 2,
        }
    }

    #[test]
    fn agn_005_ignores_an_empty_timezone() {
        // mdb-2946: 10 agencies use Europe/Kyiv; one zone is empty. This is a missing field,
        // not a time-zone DISAGREEMENT, and AGN_004 already reports it.
        let (mut recs, _map) = empty();
        recs.agencies = vec![
            agency_tz("A1", "Europe/Kyiv"),
            agency_tz("A2", "Europe/Kyiv"),
            agency_tz("A3", ""),
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "AGN_005"));
    }

    #[test]
    fn agn_005_ignores_a_repeated_header_row() {
        // mdb-1003/mdb-1004: a header row is repeated in the middle of agency.txt, making the
        // phantom agency's zone the literal "agency_timezone". All real agencies use Europe/Madrid.
        let (mut recs, _map) = empty();
        recs.agencies = vec![
            agency_tz("A1", "Europe/Madrid"),
            agency_tz("agency_id", "agency_timezone"),
            agency_tz("A2", "Europe/Madrid"),
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "AGN_005"));
    }

    #[test]
    fn agn_005_still_reports_a_real_disagreement() {
        let (mut recs, _map) = empty();
        recs.agencies = vec![
            agency_tz("A1", "Europe/Madrid"),
            agency_tz("A2", "America/New_York"),
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "AGN_005"));
    }

    #[test]
    fn agencies_with_different_timezones_produce_agn_005() {
        let (mut recs, _map) = empty();
        recs.agencies = vec![
            AgencyRecord {
                agency_id: Some("A1".into()),
                agency_name: "A".into(),
                agency_url: "https://a.com".into(),
                agency_timezone: "Europe/Istanbul".into(),
                agency_lang: None,
                agency_phone: None,
                agency_fare_url: None,
                agency_email: None,
                agency_cemv_support: None,
                row: Default::default(),
                line: 2,
            },
            AgencyRecord {
                agency_id: Some("A2".into()),
                agency_name: "B".into(),
                agency_url: "https://b.com".into(),
                agency_timezone: "America/New_York".into(),
                agency_lang: None,
                agency_phone: None,
                agency_fare_url: None,
                agency_email: None,
                agency_cemv_support: None,
                row: Default::default(),
                line: 3,
            },
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "AGN_005"));
    }

    // ── STP_011 ───────────────────────────────────────────────────────────────

    #[test]
    fn entrance_without_parent_produces_stp_011() {
        let (mut recs, _map) = empty();
        recs.stops = vec![StopRecord {
            location_type: Some(2), // entrance → parent_station required
            ..stop("E1")
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "STP_011"));
    }

    // ── TRN_006 ───────────────────────────────────────────────────────────────

    #[test]
    fn identical_translation_rows_produce_trn_005() {
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        let base = TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "tr".into(),
            translation: "Durak".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        };
        // Same key + same value → exact copy → TRN_005.
        recs.translations = vec![base.clone(), TranslationRecord { line: 3, ..base }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRN_005"));
        assert!(!result.notices.iter().any(|n| n.rule_id == "TRN_006"));
    }

    #[test]
    fn conflicting_translation_key_produces_trn_006() {
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        let base = TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "tr".into(),
            translation: "Durak".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        };
        // Same key + different value → conflict → TRN_006.
        recs.translations = vec![
            base.clone(),
            TranslationRecord {
                line: 3,
                translation: "İstasyon".into(),
                ..base
            },
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRN_006"));
        assert!(!result.notices.iter().any(|n| n.rule_id == "TRN_005"));
    }

    #[test]
    fn trn_010_validates_stop_sequence_within_the_referenced_trip() {
        let (mut recs, _map) = empty();
        recs.stop_times_index = StopTimesIndex::from_records(&[
            StopTimeRecord {
                trip_id: "T1".into(),
                stop_sequence: Some(5),
                ..Default::default()
            },
            StopTimeRecord {
                trip_id: "T2".into(),
                stop_sequence: Some(7),
                ..Default::default()
            },
        ]);
        let translation = |sub: &str| TranslationRecord {
            table_name: "stop_times".into(),
            field_name: "stop_headsign".into(),
            language: "en".into(),
            translation: "Centre".into(),
            record_id: Some("T1".into()),
            record_sub_id: Some(sub.into()),
            field_value: None,
            row: Default::default(),
            line: 6,
        };

        recs.translations = vec![translation("5")];
        let valid = check(&recs, &EntityMap::default(), 20260824);
        assert!(!valid.notices.iter().any(|n| n.rule_id == "TRN_010"));

        // 7 may occur in another trip but is not part of T1's stop_sequence set.
        recs.translations = vec![translation("7")];
        let invalid = check(&recs, &EntityMap::default(), 20260824);
        let hit = invalid
            .notices
            .iter()
            .find(|n| n.rule_id == "TRN_010")
            .expect("geçersiz trip-bazlı stop_sequence için TRN_010 bekleniyor");
        assert_eq!(hit.entity_type, EntityType::Translation);
        assert_eq!(hit.entity_id.as_deref(), Some("T1"));
        assert_eq!(hit.observed_value.as_deref(), Some("7"));

        recs.translations = vec![translation("4294967295")];
        let sentinel = check(&recs, &EntityMap::default(), 20260824);
        assert!(sentinel.notices.iter().any(|n| n.rule_id == "TRN_010"));
    }

    #[test]
    fn trn_010_and_jpn_019_can_report_distinct_axes_together() {
        let (mut recs, _map) = empty();
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip(&mut ti, "T1", "R1", "S1")];
        recs.trip_interns = ti;
        recs.stop_times_index = StopTimesIndex::from_records(&[StopTimeRecord {
            trip_id: "T1".into(),
            stop_sequence: Some(5),
            ..Default::default()
        }]);
        recs.translations = vec![TranslationRecord {
            table_name: "stop_times".into(),
            field_name: "stop_headsign".into(),
            language: "ja-Hrkt".into(),
            translation: "とうきょう".into(),
            record_id: Some("T1".into()),
            record_sub_id: Some("6".into()),
            field_value: None,
            row: Default::default(),
            line: 6,
        }];

        let result = check(&recs, &EntityMap::default(), 20260824);
        assert_eq!(
            result
                .notices
                .iter()
                .filter(|n| n.rule_id == "TRN_010")
                .count(),
            1
        );
        assert_eq!(
            result
                .notices
                .iter()
                .filter(|n| n.rule_id == "JPN_019")
                .count(),
            1
        );
    }

    #[test]
    fn missing_kana_produces_jpn_001() {
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        let mut s1 = stop("S1");
        s1.stop_name = Some("六本木".into());
        let mut s2 = stop("S2");
        s2.stop_name = Some("赤坂".into());
        recs.stops = vec![s1, s2];
        // S1 has kana; S2 does not. The presence of ja-Hrkt opens the GTFS-JP gate.
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "ろっぽんぎ".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        let jpn: Vec<&str> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "JPN_001")
            .filter_map(|n| n.entity_id.as_deref())
            .collect();
        assert_eq!(jpn, vec!["S2"], "yalnız kanası eksik S2 işaretlenmeli");
    }

    #[test]
    fn missing_route_kana_produces_jpn_008() {
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        let mut r1 = route("R1");
        r1.route_long_name = Some("東京駅行".into());
        let mut r2 = route("R2");
        r2.route_long_name = Some("渋谷行".into());
        recs.routes = vec![r1, r2];
        // R1 has kana; R2 does not. The presence of ja-Hrkt opens the GTFS-JP gate.
        recs.translations = vec![TranslationRecord {
            table_name: "routes".into(),
            field_name: "route_long_name".into(),
            language: "ja-Hrkt".into(),
            translation: "とうきょうえきゆき".into(),
            record_id: Some("R1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        let jpn: Vec<&str> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "JPN_008")
            .filter_map(|n| n.entity_id.as_deref())
            .collect();
        assert_eq!(
            jpn,
            vec!["R2"],
            "yalnız kanası eksik R2 hattı işaretlenmeli"
        );
    }

    #[test]
    fn japanese_route_short_name_without_kana_produces_jpn_008() {
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        // Tokyo pattern: route_long_name EMPTY, name in route_short_name (Japanese).
        let mut r1 = route("R1");
        r1.route_long_name = None;
        r1.route_short_name = Some("波０１".into());
        recs.routes = vec![r1];
        // Gate: ja-Hrkt translation exists in another field; route_short_name has no kana → JPN_008.
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "x".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "JPN_008"),
            "Japonca route_short_name kana yok → JPN_008"
        );
    }

    #[test]
    fn kana_rules_point_at_the_file_their_line_belongs_to() {
        // `line` is the line of the record that owns the missing value; `file` must identify it too.
        // Previously the file was "translations.txt" and the line was from routes.txt — anyone
        // verifying the finding was sent to that line in the wrong file.
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        let mut r1 = route("R1");
        r1.route_long_name = Some("香取市循環バス".into());
        r1.line = 7;
        recs.routes = vec![r1];
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "x".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        let found = result
            .notices
            .iter()
            .find(|n| n.rule_id == "JPN_008")
            .expect("kanası eksik hat için JPN_008 bekleniyor");
        assert_eq!(found.file.as_deref(), Some("routes.txt"));
        assert_eq!(found.line, Some(7));
    }

    #[test]
    fn numeric_route_short_name_no_jpn_008() {
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        // route_long_name empty, route_short_name numeric code → not Japanese → no JPN_008.
        let mut r1 = route("R1");
        r1.route_long_name = None;
        r1.route_short_name = Some("42".into());
        recs.routes = vec![r1];
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "x".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "JPN_008"),
            "sayısal route_short_name → JPN_008 olmamalı"
        );
    }

    #[test]
    fn missing_trip_headsign_kana_produces_jpn_009() {
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        let mut ti = TripInternTable::new();
        let mut t1 = trip(&mut ti, "T1", "R1", "SVC1");
        let hi = ti.headsigns.len() as u32;
        ti.headsigns.push(SmolStr::new("東京行"));
        t1.headsign_idx = hi;
        recs.trips = vec![t1];
        recs.trip_interns = ti;
        // Gate: ja-Hrkt translation exists in another field; trip_headsign has no kana → JPN_009.
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "x".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "JPN_009"),
            "trip_headsign kana yok → JPN_009"
        );
    }

    #[test]
    fn missing_agency_name_kana_produces_jpn_010() {
        use crate::k2::agency::AgencyRecord;
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        recs.agencies = vec![AgencyRecord {
            agency_id: Some("A1".into()),
            agency_name: "都営バス".into(),
            agency_url: "https://example.jp".into(),
            agency_timezone: "Asia/Tokyo".into(),
            agency_lang: None,
            agency_phone: None,
            agency_fare_url: None,
            agency_email: None,
            agency_cemv_support: None,
            row: Default::default(),
            line: 2,
        }];
        // Gate: ja-Hrkt translation exists in another field; agency_name has no kana → JPN_010.
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "x".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "JPN_010"),
            "agency_name kana yok → JPN_010"
        );
    }

    #[test]
    fn empty_gtfs_jp_file_inventory_activates_jp_profile() {
        let (recs, _map) = empty();
        for file in GTFS_JP_FILES {
            let present = HashSet::from([file.to_string()]);
            let availability = FileAvailability::from_k1(&present, &[]);
            let result = check_with_files(&recs, &EntityMap::default(), 20260515, &availability);
            assert!(
                result.notices.iter().any(|n| n.rule_id == "JPN_007"),
                "boş/başlıksız {file} dosyası GTFS-JP profilini açmalı"
            );
        }
    }

    #[test]
    fn missing_agency_id_in_jp_feed_produces_jpn_011() {
        use crate::k2::agency::AgencyRecord;
        use crate::k2::office_jp::OfficeJpRecord;
        let mk_agency = |id: Option<&str>| AgencyRecord {
            agency_id: id.map(|s| s.into()),
            agency_name: "X".into(),
            agency_url: "https://example.jp".into(),
            agency_timezone: "Asia/Tokyo".into(),
            agency_lang: None,
            agency_phone: None,
            agency_fare_url: None,
            agency_email: None,
            agency_cemv_support: None,
            row: Default::default(),
            line: 2,
        };
        let mk_office = || OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: Some("本社".into()),
            row: Default::default(),
            line: 2,
        };

        // is_gtfs_jp gate: office_jp exists. One agency, agency_id MISSING → JPN_011.
        let (mut recs, _m) = empty();
        recs.office_jp = vec![mk_office()];
        recs.agencies = vec![mk_agency(None)];
        let r = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            r.notices.iter().any(|n| n.rule_id == "JPN_011"),
            "JP + agency_id yok → JPN_011"
        );

        // agency_id populated → no JPN_011.
        let (mut recs2, _m2) = empty();
        recs2.office_jp = vec![mk_office()];
        recs2.agencies = vec![mk_agency(Some("A1"))];
        let r2 = check(&recs2, &EntityMap::default(), 20260515);
        assert!(
            !r2.notices.iter().any(|n| n.rule_id == "JPN_011"),
            "agency_id dolu → JPN_011 yok"
        );

        // No JP signal + no agency_id → no JPN_011 (optional in a standard feed).
        let (mut recs3, _m3) = empty();
        recs3.gtfs_jp_profile = GtfsJpProfile::Auto;
        recs3.is_gtfs_jp = Some(false);
        recs3.agencies = vec![mk_agency(None)];
        let r3 = check(&recs3, &EntityMap::default(), 20260515);
        assert!(
            !r3.notices.iter().any(|n| n.rule_id == "JPN_011"),
            "JP değil → JPN_011 yok"
        );
    }

    #[test]
    fn inconsistent_agency_lang_produces_agn_017() {
        use crate::k2::agency::AgencyRecord;
        let mk = |id: &str, lang: &str| AgencyRecord {
            agency_id: Some(id.into()),
            agency_name: "X".into(),
            agency_url: "https://example.com".into(),
            agency_timezone: "Europe/Istanbul".into(),
            agency_lang: Some(lang.into()),
            agency_phone: None,
            agency_fare_url: None,
            agency_email: None,
            agency_cemv_support: None,
            row: Default::default(),
            line: 2,
        };
        let (mut recs, _map) = empty();
        recs.agencies = vec![mk("A1", "tr"), mk("A2", "en")];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "AGN_017"),
            "farklı agency_lang → AGN_017"
        );
    }

    #[test]
    fn consistent_agency_lang_no_agn_017() {
        use crate::k2::agency::AgencyRecord;
        let mk = |id: &str| AgencyRecord {
            agency_id: Some(id.into()),
            agency_name: "X".into(),
            agency_url: "https://example.com".into(),
            agency_timezone: "Europe/Istanbul".into(),
            agency_lang: Some("tr".into()),
            agency_phone: None,
            agency_fare_url: None,
            agency_email: None,
            agency_cemv_support: None,
            row: Default::default(),
            line: 2,
        };
        let (mut recs, _map) = empty();
        recs.agencies = vec![mk("A1"), mk("A2")];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "AGN_017"),
            "aynı agency_lang → AGN_017 olmamalı"
        );
    }

    #[test]
    fn non_japanese_feed_no_jpn_001() {
        let (mut recs, _map) = empty();
        let mut s1 = stop("S1");
        s1.stop_name = Some("Main St".into());
        recs.stops = vec![s1];
        // No JP signal (no feed_lang, no ja-Hrkt) → gate closed → no JPN_001.
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "JPN_001"));
    }

    // ── JPN_002 ───────────────────────────────────────────────────────────────

    #[test]
    fn dangling_jp_office_id_produces_jpn_002() {
        use crate::k2::office_jp::OfficeJpRecord;
        let (mut recs, _map) = empty();
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: Some("本社".into()),
            row: Default::default(),
            line: 2,
        }];
        // T1 points to a valid office, T2 to an undefined office → only T2 should be flagged.
        let mut ti = TripInternTable::new();
        let jpo1 = ti.jp_offices.len() as u32;
        ti.jp_offices.push(SmolStr::new("OF1"));
        let mut t1 = trip(&mut ti, "T1", "R1", "SVC1");
        t1.jp_office_idx = jpo1;
        let jpo2 = ti.jp_offices.len() as u32;
        ti.jp_offices.push(SmolStr::new("MISSING"));
        let mut t2 = trip(&mut ti, "T2", "R1", "SVC1");
        t2.jp_office_idx = jpo2;
        recs.trips = vec![t1, t2];
        recs.trip_interns = ti;
        let result = check(&recs, &EntityMap::default(), 20260515);
        let jpn: Vec<&str> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "JPN_002")
            .filter_map(|n| n.entity_id.as_deref())
            .collect();
        assert_eq!(
            jpn,
            vec!["T2"],
            "yalnız tanımsız ofise işaret eden T2 işaretlenmeli"
        );
    }

    #[test]
    fn dangling_route_jp_office_id_produces_jpn_002() {
        use crate::k2::office_jp::OfficeJpRecord;
        let (mut recs, _map) = empty();
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: Some("本社".into()),
            row: Default::default(),
            line: 2,
        }];
        // routes.jp_office_id (official spec location): R1 valid, R2 undefined office → only R2.
        recs.routes = vec![
            RouteRecord {
                jp_office_id: Some("OF1".into()),
                ..route("R1")
            },
            RouteRecord {
                jp_office_id: Some("MISSING".into()),
                ..route("R2")
            },
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        let jpn: Vec<&str> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "JPN_002")
            .filter_map(|n| n.entity_id.as_deref())
            .collect();
        assert_eq!(
            jpn,
            vec!["R2"],
            "yalnız tanımsız ofise işaret eden R2 işaretlenmeli"
        );
    }

    #[test]
    fn valid_jp_office_id_no_jpn_002() {
        use crate::k2::office_jp::OfficeJpRecord;
        let (mut recs, _map) = empty();
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: None,
            row: Default::default(),
            line: 2,
        }];
        let mut ti = TripInternTable::new();
        let jpo1 = ti.jp_offices.len() as u32;
        ti.jp_offices.push(SmolStr::new("OF1"));
        let mut t = trip(&mut ti, "T1", "R1", "SVC1");
        t.jp_office_idx = jpo1;
        recs.trips = vec![t];
        recs.trip_interns = ti;
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "JPN_002"));
    }

    // ── JPN_003 ───────────────────────────────────────────────────────────────

    #[test]
    fn dangling_agency_jp_id_produces_jpn_003() {
        use crate::k2::agency::AgencyRecord;
        use crate::k2::agency_jp::AgencyJpRecord;
        let (mut recs, _map) = empty();
        recs.agencies = vec![AgencyRecord {
            agency_id: Some("A1".into()),
            agency_name: "都営".into(),
            agency_url: "https://example.jp".into(),
            agency_timezone: "Asia/Tokyo".into(),
            agency_lang: None,
            agency_phone: None,
            agency_fare_url: None,
            agency_email: None,
            agency_cemv_support: None,
            row: Default::default(),
            line: 2,
        }];
        recs.agency_jp = vec![AgencyJpRecord {
            agency_id: Some("NONEXISTENT".into()),
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "JPN_003"));
    }

    #[test]
    fn valid_agency_jp_id_no_jpn_003() {
        use crate::k2::agency::AgencyRecord;
        use crate::k2::agency_jp::AgencyJpRecord;
        let (mut recs, _map) = empty();
        recs.agencies = vec![AgencyRecord {
            agency_id: Some("A1".into()),
            agency_name: "都営".into(),
            agency_url: "https://example.jp".into(),
            agency_timezone: "Asia/Tokyo".into(),
            agency_lang: None,
            agency_phone: None,
            agency_fare_url: None,
            agency_email: None,
            agency_cemv_support: None,
            row: Default::default(),
            line: 2,
        }];
        recs.agency_jp = vec![AgencyJpRecord {
            agency_id: Some("A1".into()),
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "JPN_003"));
    }

    #[test]
    fn missing_translations_in_jp_feed_produces_jpn_004() {
        use crate::k2::office_jp::OfficeJpRecord;
        let (mut recs, _map) = empty();
        // *_jp file = GTFS-JP signal; translations empty → JPN_004.
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: Some("本社".into()),
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "JPN_004"),
            "GTFS-JP sinyali + translations yok → JPN_004"
        );
    }

    #[test]
    fn jp_feed_with_translations_no_jpn_004() {
        use crate::k2::office_jp::OfficeJpRecord;
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: Some("本社".into()),
            row: Default::default(),
            line: 2,
        }];
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "ろっぽんぎ".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "JPN_004"),
            "translations mevcut → JPN_004 olmamalı"
        );
    }

    #[test]
    fn non_jp_feed_no_jpn_004() {
        // No JP signal (no feed_lang, no *_jp file) + no translations → no JPN_004.
        let (mut recs, _map) = empty();
        recs.gtfs_jp_profile = GtfsJpProfile::Auto;
        recs.is_gtfs_jp = Some(false);
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "JPN_004"));
    }

    #[test]
    fn empty_office_name_produces_jpn_005() {
        use crate::k2::office_jp::OfficeJpRecord;
        let (mut recs, _map) = empty();
        recs.office_jp = vec![
            OfficeJpRecord {
                office_id: "OF1".into(),
                office_name: Some("本社".into()),
                row: Default::default(),
                line: 2,
            },
            OfficeJpRecord {
                office_id: "OF2".into(),
                office_name: None,
                row: Default::default(),
                line: 3,
            },
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        let ids: Vec<&str> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "JPN_005")
            .filter_map(|n| n.entity_id.as_deref())
            .collect();
        assert_eq!(ids, vec!["OF2"], "yalnız office_name boş OF2 işaretlenmeli");
    }

    #[test]
    fn missing_fares_in_jp_feed_produces_jpn_006() {
        use crate::k2::office_jp::OfficeJpRecord;
        let (mut recs, _map) = empty();
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: Some("本社".into()),
            row: Default::default(),
            line: 2,
        }];
        // fare_attributes/fare_rules empty → JPN_006.
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "JPN_006"),
            "GTFS-JP + fares yok → JPN_006"
        );
    }

    #[test]
    fn uniform_fare_without_fare_rules_does_not_produce_jpn_006() {
        use crate::k2::office_jp::OfficeJpRecord;
        let (mut recs, _map) = empty();
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: Some("本社".into()),
            row: Default::default(),
            line: 2,
        }];
        recs.fare_attributes = vec![FareAttributeRecord {
            fare_id: "F1".into(),
            price: Some(200.0),
            currency_type: "JPY".into(),
            payment_method: Some(0),
            transfers: None,
            transfer_duration: None,
            agency_id: None,
            columns: ["price", "currency_type", "payment_method"].map(String::from).into(),
            values: ["200", "JPY", "0"].map(smol_str::SmolStr::from).into(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "JPN_006"),
            "tek tip ücrette fare_rules koşullu zorunluluk üretmemeli: {:?}",
            result.notices
        );
    }

    #[test]
    fn distinct_fare_profiles_without_fare_rules_produce_jpn_006() {
        use crate::k2::office_jp::OfficeJpRecord;
        let (mut recs, _map) = empty();
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: Some("本社".into()),
            row: Default::default(),
            line: 2,
        }];
        let fare = |id: &str, price: &str| {
            FareAttributeRecord {
                fare_id: id.into(),
                price: price.parse().ok(),
                currency_type: "JPY".into(),
                payment_method: Some(0),
                transfers: None,
                transfer_duration: None,
                agency_id: None,
                columns: ["price", "currency_type", "payment_method"].map(String::from).into(),
                values: [price, "JPY", "0"].map(smol_str::SmolStr::from).into(),
                line: 2,
            }
        };
        recs.fare_attributes = vec![fare("F1", "200"), fare("F2", "300")];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "JPN_006"),
            "farklı ücret profilleri için fare_rules eksikliği raporlanmalı"
        );
    }

    #[test]
    fn missing_feed_info_in_jp_feed_produces_jpn_007() {
        use crate::k2::office_jp::OfficeJpRecord;
        let (mut recs, _map) = empty();
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "OF1".into(),
            office_name: Some("本社".into()),
            row: Default::default(),
            line: 2,
        }];
        // feed_info empty → JPN_007.
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "JPN_007"),
            "GTFS-JP + feed_info yok → JPN_007"
        );
    }

    #[test]
    fn non_jp_feed_no_jpn_005_006_007() {
        // No GTFS-JP signal → office/fare/feed_info rules stay silent.
        let (mut recs, _map) = empty();
        recs.gtfs_jp_profile = GtfsJpProfile::Auto;
        recs.is_gtfs_jp = Some(false);
        let result = check(&recs, &EntityMap::default(), 20260515);
        let ids: Vec<&str> = result.notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(!ids.contains(&"JPN_005"));
        assert!(!ids.contains(&"JPN_006"));
        assert!(!ids.contains(&"JPN_007"));
    }

    // ── XFL_003 ───────────────────────────────────────────────────────────────

    #[test]
    fn trip_with_missing_shape_produces_trp_004() {
        let (mut recs, map) = empty();
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip_s(&mut ti, "T1", "R1", "SVC1", "MISSING_SHAPE", None)];
        recs.trip_interns = ti;
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRP_004"));
    }

    // ── SHP_019: shape is referenced by a trip, but the trips have no stop_times ────────

    #[test]
    fn shape_with_trip_no_stm_produces_shp_019() {
        let mut shape_ti = ShapeInternTable::new();
        use crate::k2::shapes::ShapePointRecord;
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        map.services.insert("SVC1".into());
        map.trips.insert("T1".into(), 0);
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip_s(&mut ti, "T1", "R1", "SVC1", "S1", None)];
        recs.trip_interns = ti;
        recs.shapes = vec![ShapePointRecord::new(
            shape_ti.intern("S1"),
            Some(41.0),
            Some(29.0),
            Some(1),
            None,
            2,
        )].into();
        recs.shape_interns = shape_ti.clone();
        // no stop_times → SHP_019 should fire
        let result = check(&recs, &map, 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "SHP_019"),
            "SHP_019 olmalı: trip var ama stop_times yok"
        );
    }

    #[test]
    fn shape_with_trip_having_stm_no_shp_019() {
        let mut shape_ti = ShapeInternTable::new();
        use crate::k2::shapes::ShapePointRecord;
        use crate::k2::stop_times::StopTimeRecord;
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        map.services.insert("SVC1".into());
        map.trips.insert("T1".into(), 0);
        map.stops.insert("STOP1".into(), 0);
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip_s(&mut ti, "T1", "R1", "SVC1", "S1", None)];
        recs.trip_interns = ti;
        recs.shapes = vec![ShapePointRecord::new(
            shape_ti.intern("S1"),
            Some(41.0),
            Some(29.0),
            Some(1),
            None,
            2,
        )].into();
        recs.shape_interns = shape_ti.clone();
        recs.stop_times = vec![StopTimeRecord {
            trip_id: "T1".into(),
            stop_id: "STOP1".into(),
            stop_sequence: Some(1),
            line: 10,
            ..Default::default()
        }];
        recs.stop_times_index = StopTimesIndex::from_records(&recs.stop_times);
        // stop_times exists → SHP_019 should not fire
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "SHP_019"),
            "stop_times olan trip için SHP_019 olmamalı"
        );
    }

    #[test]
    fn orphan_shape_no_shp_019() {
        let mut shape_ti = ShapeInternTable::new();
        use crate::k2::shapes::ShapePointRecord;
        let (mut recs, map) = empty();
        recs.shapes = vec![ShapePointRecord::new(
            shape_ti.intern("ORPHAN"),
            Some(41.0),
            Some(29.0),
            Some(1),
            None,
            2,
        )].into();
        recs.shape_interns = shape_ti.clone();
        // No trips → SHP_018 fires, SHP_019 does not.
        let result = check(&recs, &map, 20260515);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "SHP_019"),
            "orphan shape SHP_019 değil SHP_018 üretmeli"
        );
    }

    // ── XFL_004 ───────────────────────────────────────────────────────────────

    #[test]
    fn fare_rule_with_missing_route_produces_frl_002() {
        use crate::k2::fare_rules::FareRuleRecord;
        let (mut recs, map) = empty();
        recs.fare_rules = vec![FareRuleRecord {
            fare_id: "F1".into(),
            route_id: Some("MISSING_ROUTE".into()),
            origin_id: Some("Z1".into()),
            destination_id: None,
            contains_id: None,
            line: 2,
        }];
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "FRL_002"));
        // Planner context: what the rule row restricts (details only).
        let d = result
            .notices
            .iter()
            .find(|n| n.rule_id == "FRL_002")
            .and_then(|n| n.details.as_ref())
            .expect("FRL_002 details");
        assert_eq!(d.get("route_id").map(String::as_str), Some("MISSING_ROUTE"));
        assert_eq!(d.get("origin_id").map(String::as_str), Some("Z1"));
    }

    #[test]
    fn padded_frl_002_is_counted_not_built_when_fare_rules_has_a_whitespace_root() {
        // ' R1' only misses routes.txt because of the padding: with a DQ_016 root on
        // fare_rules.txt K7 would drop it, so K4 counts it instead. A route that is unknown
        // even after trimming stays a finding, and without the root nothing changes.
        let (mut recs, map) = empty();
        recs.routes = vec![route("R1")];
        let rule = |route: &str, line: u64| FareRuleRecord {
            fare_id: "F1".into(),
            route_id: Some(route.into()),
            origin_id: None,
            destination_id: None,
            contains_id: None,
            line,
        };
        recs.fare_rules = vec![rule(" R1", 2), rule(" NOPE", 3)];
        let frl002 = |r: &K4Result| {
            r.notices
                .iter()
                .filter(|n| n.rule_id == "FRL_002")
                .map(|n| n.observed_value.clone().unwrap_or_default())
                .collect::<Vec<_>>()
        };
        let roots: HashSet<String> = ["fare_rules.txt".to_string()].into();
        let with_root = check_with_files_and_whitespace_roots(
            &recs,
            &map,
            20260515,
            &FileAvailability::complete(),
            Some(&roots),
        );
        assert_eq!(frl002(&with_root), vec![" NOPE".to_string()]);
        assert_eq!(
            with_root.whitespace_suppressions.audit_for("fare_rules.txt"),
            Some((1, ["FRL_002".to_string()].into()))
        );
        // Repeated rows are counted one by one, and each still takes its notice id.
        let nope_id = |r: &K4Result| {
            r.notices
                .iter()
                .find(|n| n.observed_value.as_deref() == Some(" NOPE"))
                .map(|n| n.id.clone())
        };
        let two_rules = std::mem::replace(
            &mut recs.fare_rules,
            vec![rule(" R1", 2), rule(" R1", 3), rule(" R1", 4), rule(" NOPE", 5)],
        );
        let checked = |roots: Option<&HashSet<String>>| {
            check_with_files_and_whitespace_roots(&recs, &map, 20260515, &FileAvailability::complete(), roots)
        };
        let counted = checked(Some(&roots));
        assert_eq!(frl002(&counted), vec![" NOPE".to_string()]);
        assert_eq!(
            counted.whitespace_suppressions.audit_for("fare_rules.txt"),
            Some((3, ["FRL_002".to_string()].into()))
        );
        assert_eq!(nope_id(&counted), nope_id(&checked(None)));
        recs.fare_rules = two_rules;

        let without_root = check(&recs, &map, 20260515);
        assert_eq!(frl002(&without_root).len(), 2);
        assert!(without_root
            .whitespace_suppressions
            .audit_for("fare_rules.txt")
            .is_none());
    }

    // ── XFL_006 ───────────────────────────────────────────────────────────────

    #[test]
    fn removal_only_service_produces_xfl_006() {
        use crate::k2::calendar_dates::CalendarDateIndex;
        let (mut recs, _map) = empty();
        // Service has only an exception_type=2 (removed) record, absent from calendar.txt and type=1.
        // The key exists in removed but the Vec is empty (date=None): XFL_006 checks key presence.
        let mut idx = CalendarDateIndex::default();
        idx.removed.insert("GHOST_SVC".into(), vec![]);
        idx.exception_count.insert("GHOST_SVC".into(), 1);
        recs.calendar_dates = idx;
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "XFL_006"));
    }

    /// XFL_006's list comes from a `HashSet`; without sorting, the same feed produces a DIFFERENT
    /// `observed_value` on every run in the same binary. Measured (`mdb-2280`, 63 corpus feeds):
    /// three runs produced three orders, affecting corpus comparison, golden output, and the report.
    #[test]
    fn xfl_006_lists_service_ids_in_a_stable_order() {
        use crate::k2::calendar_dates::CalendarDateIndex;
        let (mut recs, _map) = empty();
        let mut idx = CalendarDateIndex::default();
        for sid in ["WK_3844", "MT", "FR", "P_Fri", "WK_3843"] {
            idx.removed.insert(sid.into(), vec![]);
            idx.exception_count.insert(sid.into(), 1);
        }
        recs.calendar_dates = idx;

        let result = check(&recs, &EntityMap::default(), 20260515);
        let hit = result
            .notices
            .iter()
            .find(|n| n.rule_id == "XFL_006")
            .expect("XFL_006 bekleniyor");
        let observed = hit
            .observed_value
            .as_deref()
            .expect("observed_value dolu olmalı");
        assert_eq!(
            observed, "FR, MT, P_Fri, WK_3843, WK_3844",
            "service_id listesi sıralı olmalı (HashSet sırası sızmamalı)"
        );
        assert!(
            hit.message.contains("FR, MT, P_Fri, WK_3843, WK_3844"),
            "mesaj da aynı sıralı listeyi taşımalı: {}",
            hit.message
        );
    }

    // ── XFL_012 ───────────────────────────────────────────────────────────────

    #[test]
    fn route_with_trips_but_no_stop_times_produces_xfl_012() {
        let (mut recs, mut map) = empty();
        map.routes.insert("R1".into(), 0);
        map.trips.insert("T1".into(), 0);
        recs.routes = vec![route("R1")];
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip(&mut ti, "T1", "R1", "SVC1")];
        recs.trip_interns = ti;
        // stop_times empty → no record for T1
        let result = check(&recs, &map, 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "XFL_012"));
    }

    // ── XFL_014 ───────────────────────────────────────────────────────────────

    #[test]
    fn dangling_translation_produces_xfl_014() {
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "tr".into(),
            translation: "Durak".into(),
            record_id: Some("DELETED_STOP".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "XFL_014"));
    }

    // ── XFL_015 ───────────────────────────────────────────────────────────────

    #[test]
    fn attribution_with_bad_refs_produces_xfl_015() {
        use crate::k2::attributions::AttributionRecord;
        let (mut recs, _map) = empty();
        recs.attributions = vec![AttributionRecord {
            attribution_id: None,
            organization_name: "Org".into(),
            is_producer: Some(1),
            is_operator: None,
            is_authority: None,
            agency_id: Some("MISSING_AGENCY".into()),
            route_id: None,
            trip_id: None,
            attribution_url: None,
            attribution_email: None,
            row: Default::default(),
            line: 2,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "XFL_015"));
    }

    // ── XFL_016 ───────────────────────────────────────────────────────────────

    #[test]
    fn feed_info_translation_without_feed_info_produces_xfl_016() {
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        recs.translations = vec![TranslationRecord {
            table_name: "feed_info".into(),
            field_name: "feed_publisher_name".into(),
            language: "tr".into(),
            translation: "Yayıncı".into(),
            record_id: None,
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 2,
        }];
        // feed_info empty → XFL_016
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "XFL_016"));
    }

    // ── XFL_017 ───────────────────────────────────────────────────────────────

    // ── TRF_016 ───────────────────────────────────────────────────────────────

    #[test]
    fn duplicate_transfer_key_produces_trf_016() {
        // ⚠️ This test used to create a CONTEXT-FREE duplicate and expect TRF_016.
        // Both cards say the opposite: a context-free pair belongs to TRF_012, while a
        // trip/route-context conflict belongs to TRF_016. HALF of the split existed in code
        // (TRF_012 filtered contextual rows), but TRF_016 lacked its half — so both fired on
        // the same 5,204 rows in `mdb-1859`. The test now carries context.
        let (mut recs, _map) = empty();
        let base = TransferRecord {
            from_stop_id: "S1".into(),
            to_stop_id: "S2".into(),
            transfer_type: Some(0),
            min_transfer_time: None,
            from_trip_id: Some("T1".into()),
            to_trip_id: Some("T2".into()),
            from_route_id: None,
            to_route_id: None,
            row: Default::default(),
            line: 2,
        };
        recs.transfers = vec![base.clone(), TransferRecord { line: 3, ..base }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRF_016"));
    }

    #[test]
    fn context_free_duplicate_transfer_belongs_to_trf_012_alone() {
        // The OTHER SIDE of the split. A context-free duplicate produces TRF_012 and NOT TRF_016;
        // otherwise the same fact is reported twice.
        let (mut recs, _map) = empty();
        let base = TransferRecord {
            from_stop_id: "S1".into(),
            to_stop_id: "S2".into(),
            transfer_type: Some(0),
            min_transfer_time: None,
            from_trip_id: None,
            to_trip_id: None,
            from_route_id: None,
            to_route_id: None,
            row: Default::default(),
            line: 2,
        };
        recs.transfers = vec![base.clone(), TransferRecord { line: 3, ..base }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            result.notices.iter().any(|n| n.rule_id == "TRF_012"),
            "bağlamsız yineleme TRF_012 üretmeli"
        );
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "TRF_016"),
            "bağlamsız yineleme TRF_016 ÜRETMEMELİ — aynı olgu iki kez raporlanır"
        );
    }

    // ── RCT_006 ───────────────────────────────────────────────────────────────

    fn rider_cats(specs: &[(&str, u32)]) -> Vec<crate::k2::rider_categories::RiderCategoryRecord> {
        use crate::k2::rider_categories::RiderCategoryRecord;
        specs
            .iter()
            .enumerate()
            .map(|(i, (id, def))| RiderCategoryRecord {
                rider_category_id: (*id).into(),
                rider_category_name: (*id).into(),
                is_default_fare_category: Some(*def),
                min_age: None,
                max_age: None,
                eligibility_url: None,
                row: Default::default(),
                line: i as u64 + 2,
            })
            .collect()
    }

    /// `None` rider_category_id = product is eligible for ALL defined categories (spec reading).
    fn fare_prods(
        specs: &[(&str, Option<&str>)],
    ) -> Vec<crate::k2::fare_products::FareProductRecord> {
        use crate::k2::fare_products::FareProductRecord;
        specs
            .iter()
            .enumerate()
            .map(|(i, (pid, rcid))| FareProductRecord {
                fare_product_id: (*pid).into(),
                fare_product_name: None,
                rider_category_id: rcid.map(Into::into),
                fare_media_id: None,
                amount: None,
                currency: String::new(),
                row: Default::default(),
                line: i as u64 + 10,
            })
            .collect()
    }

    #[test]
    fn multiple_default_rider_categories_per_fare_product_produces_rct_006() {
        use crate::k2::fare_products::FareProductRecord;
        use crate::k2::rider_categories::RiderCategoryRecord;
        let (mut recs, _map) = empty();
        recs.rider_categories = vec![
            RiderCategoryRecord {
                rider_category_id: "adult".into(),
                rider_category_name: "Adult".into(),
                is_default_fare_category: Some(1),
                min_age: None,
                max_age: None,
                eligibility_url: None,
                row: Default::default(),
                line: 2,
            },
            RiderCategoryRecord {
                rider_category_id: "senior".into(),
                rider_category_name: "Senior".into(),
                is_default_fare_category: Some(1),
                min_age: None,
                max_age: None,
                eligibility_url: None,
                row: Default::default(),
                line: 3,
            },
        ];
        recs.fare_products = vec![
            FareProductRecord {
                fare_product_id: "fp1".into(),
                fare_product_name: None,
                rider_category_id: Some("adult".into()),
                fare_media_id: None,
                amount: None,
                currency: String::new(),
                row: Default::default(),
                line: 10,
            },
            FareProductRecord {
                fare_product_id: "fp1".into(),
                fare_product_name: None,
                rider_category_id: Some("senior".into()),
                fare_media_id: None,
                amount: None,
                currency: String::new(),
                row: Default::default(),
                line: 11,
            },
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "RCT_006"));
    }

    #[test]
    fn single_default_rider_category_per_fare_product_is_ok() {
        use crate::k2::fare_products::FareProductRecord;
        use crate::k2::rider_categories::RiderCategoryRecord;
        let (mut recs, _map) = empty();
        recs.rider_categories = vec![
            RiderCategoryRecord {
                rider_category_id: "adult".into(),
                rider_category_name: "Adult".into(),
                is_default_fare_category: Some(1),
                min_age: None,
                max_age: None,
                eligibility_url: None,
                row: Default::default(),
                line: 2,
            },
            RiderCategoryRecord {
                rider_category_id: "child".into(),
                rider_category_name: "Child".into(),
                is_default_fare_category: Some(0),
                min_age: None,
                max_age: None,
                eligibility_url: None,
                row: Default::default(),
                line: 3,
            },
        ];
        recs.fare_products = vec![
            FareProductRecord {
                fare_product_id: "fp1".into(),
                fare_product_name: None,
                rider_category_id: Some("adult".into()),
                fare_media_id: None,
                amount: None,
                currency: String::new(),
                row: Default::default(),
                line: 10,
            },
            FareProductRecord {
                fare_product_id: "fp1".into(),
                fare_product_name: None,
                rider_category_id: Some("child".into()),
                fare_media_id: None,
                amount: None,
                currency: String::new(),
                row: Default::default(),
                line: 11,
            },
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "RCT_006"));
    }

    #[test]
    fn multiple_eligible_non_default_rider_categories_produces_rct_006() {
        use crate::k2::fare_products::FareProductRecord;
        use crate::k2::rider_categories::RiderCategoryRecord;
        let (mut recs, _map) = empty();
        recs.rider_categories = vec![
            RiderCategoryRecord {
                rider_category_id: "adult".into(),
                rider_category_name: "Adult".into(),
                is_default_fare_category: Some(0),
                min_age: None,
                max_age: None,
                eligibility_url: None,
                row: Default::default(),
                line: 2,
            },
            RiderCategoryRecord {
                rider_category_id: "senior".into(),
                rider_category_name: "Senior".into(),
                is_default_fare_category: Some(0),
                min_age: None,
                max_age: None,
                eligibility_url: None,
                row: Default::default(),
                line: 3,
            },
        ];
        recs.fare_products = vec![
            FareProductRecord {
                fare_product_id: "fp1".into(),
                fare_product_name: None,
                rider_category_id: Some("adult".into()),
                fare_media_id: None,
                amount: None,
                currency: String::new(),
                row: Default::default(),
                line: 10,
            },
            FareProductRecord {
                fare_product_id: "fp1".into(),
                fare_product_name: None,
                rider_category_id: Some("senior".into()),
                fare_media_id: None,
                amount: None,
                currency: String::new(),
                row: Default::default(),
                line: 11,
            },
        ];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "RCT_006"));
    }

    #[test]
    fn blank_rider_category_with_multiple_non_default_categories_produces_rct_006() {
        use crate::k2::fare_products::FareProductRecord;
        use crate::k2::rider_categories::RiderCategoryRecord;
        let (mut recs, _map) = empty();
        recs.rider_categories = vec![
            RiderCategoryRecord {
                rider_category_id: "adult".into(),
                rider_category_name: "Adult".into(),
                is_default_fare_category: Some(0),
                min_age: None,
                max_age: None,
                eligibility_url: None,
                row: Default::default(),
                line: 2,
            },
            RiderCategoryRecord {
                rider_category_id: "senior".into(),
                rider_category_name: "Senior".into(),
                is_default_fare_category: Some(0),
                min_age: None,
                max_age: None,
                eligibility_url: None,
                row: Default::default(),
                line: 3,
            },
        ];
        recs.fare_products = vec![FareProductRecord {
            fare_product_id: "fp1".into(),
            fare_product_name: None,
            rider_category_id: None,
            fare_media_id: None,
            amount: None,
            currency: String::new(),
            row: Default::default(),
            line: 10,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(result.notices.iter().any(|n| n.rule_id == "RCT_006"));
    }

    #[test]
    fn one_non_default_rider_category_does_not_produce_rct_006() {
        use crate::k2::fare_products::FareProductRecord;
        use crate::k2::rider_categories::RiderCategoryRecord;
        let (mut recs, _map) = empty();
        recs.rider_categories = vec![RiderCategoryRecord {
            rider_category_id: "adult".into(),
            rider_category_name: "Adult".into(),
            is_default_fare_category: Some(0),
            min_age: None,
            max_age: None,
            eligibility_url: None,
            row: Default::default(),
            line: 2,
        }];
        recs.fare_products = vec![FareProductRecord {
            fare_product_id: "fp1".into(),
            fare_product_name: None,
            rider_category_id: Some("adult".into()),
            fare_media_id: None,
            amount: None,
            currency: String::new(),
            row: Default::default(),
            line: 10,
        }];
        let result = check(&recs, &EntityMap::default(), 20260515);
        assert!(!result.notices.iter().any(|n| n.rule_id == "RCT_006"));
    }

    /// mdb-13 miniature: no default category, multiple products affected.
    /// Emit one feed notice and list resolver categories BY NAME — choosing the intuitive category
    /// left half the findings unresolved in that feed.
    #[test]
    fn zero_default_rider_categories_aggregate_to_one_feed_notice_naming_the_fix() {
        let (mut recs, _map) = empty();
        recs.rider_categories = rider_cats(&[("adult", 0), ("senior", 0), ("disabled", 0)]);
        recs.fare_products = fare_prods(&[
            // Eligible for all categories (empty rider_category_id).
            ("single_ride", None),
            // Only senior+disabled — this product narrows the intersection.
            ("day_pass_discount", Some("senior")),
            ("day_pass_discount", Some("disabled")),
        ]);
        let result = check(&recs, &EntityMap::default(), 20260515);
        let hits: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "RCT_006")
            .collect();
        assert_eq!(hits.len(), 1, "kök kusur tek → tek notice");
        assert_eq!(hits[0].entity_type, EntityType::Feed);
        let msg = &hits[0].message;
        assert!(
            msg.contains("disabled, senior"),
            "çözücü kategoriler adıyla: {msg}"
        );
        assert!(
            !msg.contains("adult"),
            "adult tek başına çözmez, önerilmemeli: {msg}"
        );
        let details = hits[0].details.as_ref().expect("feed özeti details taşır");
        assert_eq!(
            details.get("affected_products").map(String::as_str),
            Some("2")
        );
        assert_eq!(
            details.get("resolving_categories").map(String::as_str),
            Some("disabled, senior")
        );
    }

    /// A default EXISTS but is absent from the product's eligible set — product-specific, not a
    /// single root defect, so do not aggregate it.
    #[test]
    fn default_outside_eligible_set_stays_per_product() {
        let (mut recs, _map) = empty();
        recs.rider_categories = rider_cats(&[("adult", 1), ("senior", 0), ("disabled", 0)]);
        recs.fare_products = fare_prods(&[
            ("p1", Some("senior")),
            ("p1", Some("disabled")),
            ("p2", Some("senior")),
            ("p2", Some("disabled")),
        ]);
        let result = check(&recs, &EntityMap::default(), 20260515);
        let hits: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "RCT_006")
            .collect();
        assert_eq!(hits.len(), 2, "ürün başına kalmalı");
        assert!(hits.iter().all(|n| n.entity_type == EntityType::Row));
    }

    /// If eligible sets are disjoint, one category is insufficient; the summary must SAY SO,
    /// or the producer will search for an impossible solution.
    #[test]
    fn disjoint_eligible_sets_report_that_one_default_is_not_enough() {
        let (mut recs, _map) = empty();
        recs.rider_categories = rider_cats(&[("a", 0), ("b", 0), ("c", 0), ("d", 0)]);
        recs.fare_products = fare_prods(&[
            ("p1", Some("a")),
            ("p1", Some("b")),
            ("p2", Some("c")),
            ("p2", Some("d")),
        ]);
        let result = check(&recs, &EntityMap::default(), 20260515);
        let hits: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "RCT_006")
            .collect();
        assert_eq!(hits.len(), 1);
        assert!(
            hits[0].message.contains("do not overlap"),
            "{}",
            hits[0].message
        );
        assert!(hits[0]
            .details
            .as_ref()
            .is_some_and(|d| !d.contains_key("resolving_categories")));
    }

    #[test]
    fn missing_fare_agency_is_summarized_once_per_feed() {
        let (mut recs, map) = empty();
        recs.fare_attributes = ["F1", "F2"]
            .into_iter()
            .enumerate()
            .map(|(i, id)| FareAttributeRecord {
                fare_id: id.into(),
                price: Some(2.0),
                currency_type: "TRY".into(),
                payment_method: Some(0),
                transfers: None,
                transfer_duration: None,
                agency_id: None,
                columns: Default::default(),
                values: Default::default(),
                line: i as u64 + 2,
            })
            .collect();
        let result = check(&recs, &map, 20260515);
        let found: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "FIN_013")
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].entity_type, EntityType::Feed);
        assert!(found[0].message.contains("on 2 fare records"));
    }
    fn attributions_translation_fixture(
        attribution_id: &str,
        record_id: &str,
        language: &str,
    ) -> EntityRecords {
        let (mut recs, _map) = empty();
        recs.attributions = vec![AttributionRecord {
            attribution_id: Some(attribution_id.into()),
            organization_name: "Org".into(),
            is_producer: Some(1),
            is_operator: None,
            is_authority: None,
            agency_id: None,
            route_id: None,
            trip_id: None,
            attribution_url: None,
            attribution_email: None,
            row: Default::default(),
            line: 2,
        }];
        recs.translations = vec![TranslationRecord {
            table_name: "attributions".into(),
            field_name: "organization_name".into(),
            language: language.into(),
            translation: "Org Sales Office".into(),
            record_id: Some(record_id.into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 6,
        }];
        recs
    }

    #[test]
    fn trn_004_resolves_attributions_record_id() {
        // `attributions` used to be considered "lookup not feasible"; because its identity is
        // resolvable, it is now checked on the language-independent axis too. Existing identity stays silent.
        let recs = attributions_translation_fixture("A1", "A1", "en");
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(!result.notices.iter().any(|n| n.rule_id == "TRN_004"));
    }

    #[test]
    fn trn_004_reports_missing_attributions_record_id_in_any_language() {
        // JPN_019 checks only `ja-Hrkt` rows; the same defect must also be visible in an `en` row,
        // or referential integrity becomes dependent on the language axis.
        let recs = attributions_translation_fixture("A1", "A2", "en");
        let result = check(&recs, &EntityMap::default(), 20260824);
        let trn004 = result
            .notices
            .iter()
            .find(|n| n.rule_id == "TRN_004" && n.line == Some(6));
        let trn004 = trn004.expect("TRN_004 bulunmalı");
        // en/ja/fr templates are filled with `{entity_id}`; leaving it empty produces
        // "record_id '' not found.".
        assert_eq!(trn004.entity_id.as_deref(), Some("A2"));
        assert!(!result.notices.iter().any(|n| n.rule_id == "JPN_019"));
        // XFL_014 uses the same mapping; the feed summary must now see this row too.
        assert!(result.notices.iter().any(|n| n.rule_id == "XFL_014"));
    }

    #[test]
    fn trn_016_flags_field_value_matching_nothing() {
        use crate::k2::stops::StopRecord;
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        let mk = |id: &str, name: &str| {
            let mut row = RowMap::default();
            row.insert("stop_id".to_string(), id.to_string());
            row.insert("stop_name".to_string(), name.to_string());
            StopRecord {
                stop_id: id.to_string(),
                stop_name: Some(name.to_string()),
                row,
                line: 2,
                ..Default::default()
            }
        };
        recs.stops = vec![mk("S1", "Merkez"), mk("S2", "Sahil")];
        let base = TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "en".into(),
            translation: "Centre".into(),
            record_id: None,
            record_sub_id: None,
            field_value: Some("Merkez".into()),
            row: Default::default(),
            line: 2,
        };
        // Matching translation → silent.
        recs.translations = vec![base.clone()];
        let ok = check(&recs, &EntityMap::default(), 20260515);
        assert!(
            !ok.notices.iter().any(|n| n.rule_id == "TRN_016"),
            "{:?}",
            ok.notices
        );

        // Unmatched value → TRN_016.
        recs.translations = vec![TranslationRecord {
            field_value: Some("Yokistan".into()),
            ..base.clone()
        }];
        let bad = check(&recs, &EntityMap::default(), 20260515);
        let hits: Vec<_> = bad
            .notices
            .iter()
            .filter(|n| n.rule_id == "TRN_016")
            .collect();
        assert_eq!(hits.len(), 1, "feed başına tek özet: {hits:?}");
        assert!(hits[0].message.contains("Yokistan"), "{}", hits[0].message);
    }

    #[test]
    fn trn_016_defers_to_neighbours() {
        use crate::k2::stops::StopRecord;
        use crate::k2::translations::TranslationRecord;
        let (mut recs, _map) = empty();
        let mut row = RowMap::default();
        row.insert("stop_id".to_string(), "S1".to_string());
        row.insert("stop_name".to_string(), "Merkez".to_string());
        recs.stops = vec![StopRecord {
            stop_id: "S1".into(),
            stop_name: Some("Merkez".into()),
            row,
            line: 2,
            ..Default::default()
        }];
        let base = TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "en".into(),
            translation: "X".into(),
            record_id: None,
            record_sub_id: None,
            field_value: Some("Yok".into()),
            row: Default::default(),
            line: 2,
        };
        // (a) `record_id` form → XFL_014's scope, TRN_016 stays silent.
        recs.translations = vec![TranslationRecord {
            record_id: Some("S1".into()),
            field_value: None,
            ..base.clone()
        }];
        assert!(!check(&recs, &EntityMap::default(), 20260515)
            .notices
            .iter()
            .any(|n| n.rule_id == "TRN_016"));

        // (b) `field_name` is NOT a column in that file → TRN_002's scope, TRN_016 stays silent.
        recs.translations = vec![TranslationRecord {
            field_name: "long_name".into(),
            ..base.clone()
        }];
        assert!(!check(&recs, &EntityMap::default(), 20260515)
            .notices
            .iter()
            .any(|n| n.rule_id == "TRN_016"));

        // (c) if the target record is absent from trips, typed lookup also does not evaluate it.
        recs.translations = vec![TranslationRecord {
            table_name: "trips".into(),
            field_name: "trip_headsign".into(),
            ..base
        }];
        assert!(!check(&recs, &EntityMap::default(), 20260515)
            .notices
            .iter()
            .any(|n| n.rule_id == "TRN_016"));
    }

    #[test]
    fn trn_016_checks_typed_trips_and_indexed_stop_times_values() {
        use crate::k2::stop_times::{StopTimeRecord, StopTimesIndex};
        use crate::k2::translations::TranslationRecord;

        let (mut recs, _map) = empty();
        let mut ti = TripInternTable::new();
        let mut trip_record = trip(&mut ti, "T1", "R1", "SVC1");
        let headsign_idx = ti.headsigns.len() as u32;
        ti.headsigns.push("Merkez".into());
        ti.has_headsign_field = true;
        trip_record.headsign_idx = headsign_idx;
        recs.trips = vec![trip_record];
        recs.trip_interns = ti;
        recs.stop_times_index = StopTimesIndex::from_records(&[StopTimeRecord {
            trip_id: "T1".into(),
            stop_sequence: Some(1),
            stop_headsign: Some("Sahil".into()),
            line: 3,
            ..Default::default()
        }]);

        let translation =
            |table_name: &str, field_name: &str, field_value: &str| TranslationRecord {
                table_name: table_name.into(),
                field_name: field_name.into(),
                language: "en".into(),
                translation: "Translated".into(),
                record_id: None,
                record_sub_id: None,
                field_value: Some(field_value.into()),
                row: Default::default(),
                line: 2,
            };

        recs.translations = vec![
            translation("trips", "trip_headsign", "Merkez"),
            translation("stop_times", "stop_headsign", "Sahil"),
        ];
        let matched = check(&recs, &EntityMap::default(), 20260515);
        assert!(!matched.notices.iter().any(|n| n.rule_id == "TRN_016"));

        recs.translations = vec![
            translation("trips", "trip_headsign", "YokTrip"),
            translation("stop_times", "stop_headsign", "YokStop"),
        ];
        let unmatched = check(&recs, &EntityMap::default(), 20260515);
        let notice = unmatched
            .notices
            .iter()
            .find(|n| n.rule_id == "TRN_016")
            .expect("typed trips ve indexed stop_times değerleri TRN_016 üretmeli");
        assert!(notice.message.contains("trips.trip_headsign=YokTrip"));
        assert!(notice.message.contains("stop_times.stop_headsign=YokStop"));
    }

    #[test]
    fn pth_030_flags_pathway_on_platform_with_boarding_areas() {
        use crate::k2::pathways::PathwayRecord;
        use crate::k2::stops::StopRecord;
        let (mut recs, mut map) = empty();
        let stop = |id: &str, lt: Option<u32>, parent: &str| {
            let mut row = RowMap::default();
            row.insert("stop_id".to_string(), id.to_string());
            row.insert("parent_station".to_string(), parent.to_string());
            StopRecord {
                stop_id: id.to_string(),
                location_type: lt,
                row,
                line: 2,
                ..Default::default()
            }
        };
        // P1 has boarding areas; P2 does not.
        recs.stops = vec![
            stop("P1", Some(0), "ST1"),
            stop("BA1", Some(4), "P1"),
            stop("P2", Some(0), "ST1"),
            stop("E1", Some(2), "ST1"),
        ];
        for (i, s) in recs.stops.iter().enumerate() {
            map.stops.insert(s.stop_id.clone(), i);
        }
        let pw = |id: &str, from: &str, to: &str, line: u64| PathwayRecord {
            pathway_id: id.into(),
            from_stop_id: from.into(),
            to_stop_id: to.into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(0),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line,
        };
        recs.pathways = vec![pw("W1", "E1", "P1", 2), pw("W2", "E1", "P2", 3)];
        let result = check(&recs, &map, 20260515);
        let hits: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "PTH_030")
            .collect();
        assert_eq!(
            hits.len(),
            1,
            "yalnız boarding area'sı olan platforma bağlanan: {hits:?}"
        );
        assert_eq!(hits[0].entity_id.as_deref(), Some("W1"));
    }

    #[test]
    fn jpn_012_reports_missing_agency_jp_id() {
        let (mut recs, _map) = empty();
        recs.agency_jp = vec![AgencyJpRecord {
            agency_id: None,
            row: Default::default(),
            line: 7,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(result.notices.iter().any(|n| n.rule_id == "JPN_012"
            && n.file.as_deref() == Some("agency_jp.txt")
            && n.line == Some(7)));
    }

    #[test]
    fn jpn_013_reports_invalid_agency_zip_number() {
        let (mut recs, _map) = empty();
        let mut row = RowMap::default();
        row.insert("agency_zip_number".to_string(), "123-4567".to_string());
        recs.agency_jp = vec![AgencyJpRecord {
            agency_id: Some("A1".into()),
            row,
            line: 3,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(result.notices.iter().any(|n| n.rule_id == "JPN_013"));
    }

    #[test]
    fn jpn_014_reports_empty_and_duplicate_office_ids() {
        let (mut recs, _map) = empty();
        recs.office_jp = vec![
            OfficeJpRecord {
                office_id: String::new(),
                office_name: Some("A".into()),
                row: Default::default(),
                line: 2,
            },
            OfficeJpRecord {
                office_id: "O1".into(),
                office_name: Some("B".into()),
                row: Default::default(),
                line: 3,
            },
            OfficeJpRecord {
                office_id: "O1".into(),
                office_name: Some("C".into()),
                row: Default::default(),
                line: 4,
            },
        ];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert_eq!(
            result
                .notices
                .iter()
                .filter(|n| n.rule_id == "JPN_014")
                .count(),
            2
        );
        // Planner context: empty vs duplicate, and the first row of a duplicate (details only).
        let issues: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "JPN_014")
            .filter_map(|n| n.details.as_ref())
            .map(|d| (d.get("issue").cloned(), d.get("first_line").cloned()))
            .collect();
        assert!(issues.contains(&(Some("duplicate".into()), Some("3".into()))));
    }

    #[test]
    fn jpn_015_reports_dangling_routes_jp_route_id() {
        let (mut recs, _map) = empty();
        recs.routes = vec![route("R1")];
        recs.routes_jp = vec![RoutesJpRecord {
            route_id: "MISSING".into(),
            route_update_date: None,
            origin_stop: Some("metin".into()),
            via_stop: None,
            destination_stop: None,
            row: Default::default(),
            line: 8,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(result.notices.iter().any(|n| n.rule_id == "JPN_015"
            && n.file.as_deref() == Some("routes_jp.txt")
            && n.line == Some(8)));
        assert!(result.notices.iter().any(|n| n.rule_id == "JPN_015"
            && n.details
                .as_ref()
                .and_then(|d| d.get("issue"))
                .map(String::as_str)
                == Some("undefined")));
    }

    #[test]
    fn jpn_016_reports_invalid_pattern_jp_update_date() {
        let (mut recs, _map) = empty();
        recs.pattern_jp = vec![PatternJpRecord {
            jp_pattern_id: "P1".into(),
            route_update_date: Some("20260231".into()),
            origin_stop: None,
            via_stop: None,
            destination_stop: None,
            row: Default::default(),
            line: 5,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(result.notices.iter().any(|n| n.rule_id == "JPN_016"
            && n.file.as_deref() == Some("pattern_jp.txt")
            && n.line == Some(5)));
    }

    #[test]
    fn jpn_016_reports_invalid_legacy_routes_jp_update_date() {
        let (mut recs, _map) = empty();
        recs.routes_jp = vec![RoutesJpRecord {
            route_id: "R1".into(),
            route_update_date: Some("令和8年4月6日".into()),
            origin_stop: None,
            via_stop: None,
            destination_stop: None,
            row: Default::default(),
            line: 7,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(result.notices.iter().any(|n| n.rule_id == "JPN_016"
            && n.file.as_deref() == Some("routes_jp.txt")
            && n.line == Some(7)));
    }

    #[test]
    fn jpn_017_reports_missing_and_duplicate_pattern_ids() {
        let (mut recs, _map) = empty();
        let pattern = |id: &str, line| PatternJpRecord {
            jp_pattern_id: id.into(),
            route_update_date: None,
            origin_stop: None,
            via_stop: None,
            destination_stop: None,
            row: Default::default(),
            line,
        };
        recs.pattern_jp = vec![pattern("", 2), pattern("P1", 3), pattern("P1", 4)];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert_eq!(
            result
                .notices
                .iter()
                .filter(|n| n.rule_id == "JPN_017")
                .count(),
            2
        );
    }

    #[test]
    fn jpn_018_reports_trip_pattern_not_in_pattern_file() {
        let (mut recs, _map) = empty();
        let mut ti = TripInternTable::new();
        let mut t = trip(&mut ti, "T1", "R1", "S1");
        ti.jp_patterns.push("MISSING_PATTERN".into());
        t.jp_pattern_idx = 1;
        recs.trips = vec![t];
        recs.trip_interns = ti;
        recs.has_pattern_jp_file = true;
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(result
            .notices
            .iter()
            .any(|n| n.rule_id == "JPN_018" && n.entity_id.as_deref() == Some("T1")));
    }

    #[test]
    fn jpn_018_silent_when_pattern_file_is_absent() {
        let (mut recs, _map) = empty();
        let mut ti = TripInternTable::new();
        let mut t = trip(&mut ti, "T1", "R1", "S1");
        ti.jp_patterns.push("INTERNAL_PATTERN_CODE".into());
        t.jp_pattern_idx = 1;
        recs.trips = vec![t];
        recs.trip_interns = ti;
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(!result.notices.iter().any(|n| n.rule_id == "JPN_018"));
    }

    #[test]
    fn v4_profile_treats_v3_extension_files_as_reference_only() {
        let (mut recs, _map) = empty();
        recs.gtfs_jp_profile = GtfsJpProfile::V4;
        recs.agency_jp = vec![AgencyJpRecord {
            agency_id: None,
            row: Default::default(),
            line: 2,
        }];
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "O1".into(),
            office_name: None,
            row: Default::default(),
            line: 3,
        }];
        recs.routes = vec![route("R1")];
        recs.routes_jp = vec![RoutesJpRecord {
            route_id: "MISSING".into(),
            route_update_date: Some("令和8年4月6日".into()),
            origin_stop: None,
            via_stop: None,
            destination_stop: None,
            row: Default::default(),
            line: 4,
        }];
        recs.pattern_jp = vec![PatternJpRecord {
            jp_pattern_id: "P1".into(),
            route_update_date: Some("20260231".into()),
            origin_stop: None,
            via_stop: None,
            destination_stop: None,
            row: Default::default(),
            line: 5,
        }];
        recs.has_pattern_jp_file = true;

        let mut ti = TripInternTable::new();
        let mut t = trip(&mut ti, "T1", "R1", "S1");
        ti.jp_patterns.push("MISSING_PATTERN".into());
        t.jp_pattern_idx = 1;
        recs.trips = vec![t];
        recs.trip_interns = ti;

        let result = check(&recs, &EntityMap::default(), 20260824);
        for id in [
            "JPN_002", "JPN_003", "JPN_005", "JPN_012", "JPN_013", "JPN_014", "JPN_015", "JPN_016",
            "JPN_017", "JPN_018", "JPN_020",
        ] {
            assert!(
                !result.notices.iter().any(|n| n.rule_id == id),
                "v4 profilinde v3 uzantı kuralı çalışmamalı: {id}"
            );
        }
    }

    #[test]
    fn jpn_019_reports_invalid_kana_translation_reference() {
        let (mut recs, _map) = empty();
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "とうきょう".into(),
            record_id: Some("MISSING_STOP".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 6,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(result.notices.iter().any(|n| n.rule_id == "JPN_019"
            && n.file.as_deref() == Some("translations.txt")
            && n.line == Some(6)));
    }

    #[test]
    fn jpn_019_accepts_attributions_record_id() {
        let (mut recs, _map) = empty();
        recs.attributions = vec![AttributionRecord {
            attribution_id: Some("A1".into()),
            organization_name: "Org".into(),
            is_producer: Some(1),
            is_operator: None,
            is_authority: None,
            agency_id: None,
            route_id: None,
            trip_id: None,
            attribution_url: None,
            attribution_email: None,
            row: Default::default(),
            line: 2,
        }];
        recs.translations = vec![TranslationRecord {
            table_name: "attributions".into(),
            field_name: "organization_name".into(),
            language: "ja-Hrkt".into(),
            translation: "おーぐ".into(),
            record_id: Some("A1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 6,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(!result.notices.iter().any(|n| n.rule_id == "JPN_019"));
    }

    #[test]
    fn jpn_019_still_reports_missing_attributions_record_id() {
        // The fail-open contract applies only to tables whose identity CANNOT BE RESOLVED.
        // A missing record_id is still a finding when attributions.txt is loaded; otherwise a
        // "fix" that turns the whole branch into acceptance would also pass the tests.
        let (mut recs, _map) = empty();
        recs.attributions = vec![AttributionRecord {
            attribution_id: Some("A1".into()),
            organization_name: "Org".into(),
            is_producer: Some(1),
            is_operator: None,
            is_authority: None,
            agency_id: None,
            route_id: None,
            trip_id: None,
            attribution_url: None,
            attribution_email: None,
            row: Default::default(),
            line: 2,
        }];
        recs.translations = vec![TranslationRecord {
            table_name: "attributions".into(),
            field_name: "organization_name".into(),
            language: "ja-Hrkt".into(),
            translation: "おーぐ".into(),
            record_id: Some("A2".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 6,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(result
            .notices
            .iter()
            .any(|n| n.rule_id == "JPN_019" && n.line == Some(6)));
    }

    #[test]
    fn jpn_019_accepts_pathways_and_levels_record_ids() {
        let (mut recs, _map) = empty();
        recs.pathways = vec![PathwayRecord {
            pathway_id: "PW1".into(),
            from_stop_id: "S1".into(),
            to_stop_id: "S2".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(1),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        recs.levels = vec![LevelRecord {
            level_id: "L1".into(),
            level_index: Some(0.0),
            level_name: Some("1F".into()),
            row: Default::default(),
            line: 2,
        }];
        recs.translations = vec![
            TranslationRecord {
                table_name: "pathways".into(),
                field_name: "signposted_as".into(),
                language: "ja-Hrkt".into(),
                translation: "てすとつうろ".into(),
                record_id: Some("PW1".into()),
                record_sub_id: None,
                field_value: None,
                row: Default::default(),
                line: 6,
            },
            TranslationRecord {
                table_name: "levels".into(),
                field_name: "level_name".into(),
                language: "ja-Hrkt".into(),
                translation: "いっかい".into(),
                record_id: Some("L1".into()),
                record_sub_id: None,
                field_value: None,
                row: Default::default(),
                line: 7,
            },
        ];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(!result.notices.iter().any(|n| n.rule_id == "JPN_019"));
    }

    #[test]
    fn jpn_019_still_reports_missing_pathways_record_id() {
        let (mut recs, _map) = empty();
        recs.pathways = vec![PathwayRecord {
            pathway_id: "PW1".into(),
            from_stop_id: "S1".into(),
            to_stop_id: "S2".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(1),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        }];
        recs.translations = vec![TranslationRecord {
            table_name: "pathways".into(),
            field_name: "signposted_as".into(),
            language: "ja-Hrkt".into(),
            translation: "てすとつうろ".into(),
            record_id: Some("PW9".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 6,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(result
            .notices
            .iter()
            .any(|n| n.rule_id == "JPN_019" && n.line == Some(6)));
    }

    #[test]
    fn jpn_019_checks_stop_times_record_sub_id_against_source_rows() {
        let (mut recs, _map) = empty();
        let mut ti = TripInternTable::new();
        recs.trips = vec![trip(&mut ti, "T1", "R1", "S1")];
        recs.trip_interns = ti;
        recs.stop_times_index = StopTimesIndex::from_records(&[StopTimeRecord {
            trip_id: "T1".into(),
            stop_sequence: Some(5),
            ..Default::default()
        }]);
        let translation = |sub: &str| TranslationRecord {
            table_name: "stop_times".into(),
            field_name: "stop_headsign".into(),
            language: "ja-Hrkt".into(),
            translation: "とうきょう".into(),
            record_id: Some("T1".into()),
            record_sub_id: Some(sub.into()),
            field_value: None,
            row: Default::default(),
            line: 6,
        };

        recs.translations = vec![translation("5")];
        let valid = check(&recs, &EntityMap::default(), 20260824);
        assert!(!valid.notices.iter().any(|n| n.rule_id == "JPN_019"));

        recs.translations = vec![translation("6")];
        let dangling = check(&recs, &EntityMap::default(), 20260824);
        assert!(dangling
            .notices
            .iter()
            .any(|n| n.rule_id == "JPN_019" && n.line == Some(6)));
    }

    #[test]
    fn jpn_019_is_silent_for_unknown_translation_table() {
        let (mut recs, _map) = empty();
        recs.translations = vec![TranslationRecord {
            table_name: "unknown_table".into(),
            field_name: "unknown_field".into(),
            language: "ja-Hrkt".into(),
            translation: "とうきょう".into(),
            record_id: None,
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 7,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "JPN_019"),
            "TRN_001 kök bulgusuna JPN_019 türevi eklenmemeli: {:?}",
            result.notices
        );
    }

    #[test]
    fn jpn_019_accepts_gtfs_jp_none_record_sub_id() {
        let (mut recs, _map) = empty();
        recs.stops = vec![stop("S1")];
        recs.translations = vec![TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "とうきょう".into(),
            record_id: Some("S1".into()),
            record_sub_id: Some("NONE".into()),
            field_value: None,
            row: Default::default(),
            line: 7,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert!(
            !result.notices.iter().any(|n| n.rule_id == "JPN_019"),
            "GTFS-JP v3'te NONE gerçek alt kimlik sayılmamalı: {:?}",
            result.notices
        );
    }

    #[test]
    fn jpn_019_v4_accepts_blank_and_rejects_none_record_sub_id() {
        let (mut recs, _map) = empty();
        recs.gtfs_jp_profile = GtfsJpProfile::V4;
        recs.stops = vec![stop("S1")];
        let mut translation = TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: "とうきょう".into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line: 7,
        };
        recs.translations = vec![translation.clone()];
        let missing = check(&recs, &EntityMap::default(), 20260824);
        assert!(!missing.notices.iter().any(|n| n.rule_id == "JPN_019"));

        translation.record_sub_id = Some("NONE".into());
        recs.translations = vec![translation];
        let invalid = check(&recs, &EntityMap::default(), 20260824);
        assert!(invalid.notices.iter().any(|n| n.rule_id == "JPN_019"));
    }

    #[test]
    fn v4_reports_missing_core_required_fields_for_gtfs_jp() {
        let (mut recs, _map) = empty();
        recs.gtfs_jp_profile = GtfsJpProfile::V4;
        recs.feed_info = vec![FeedInfoRecord {
            feed_publisher_name: "Pub".into(),
            feed_publisher_url: "https://example.com".into(),
            feed_lang: "ja".into(),
            feed_start_date: None,
            feed_end_date: None,
            feed_version: None,
            feed_contact_email: None,
            feed_contact_url: None,
            row: Default::default(),
            line: 2,
        }];
        recs.agencies = vec![agency_tz("A1", "UTC")];
        recs.agencies[0].agency_lang = None;
        recs.stops = vec![stop("S1")];
        let result = check(&recs, &EntityMap::default(), 20260824);
        let findings = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "JPN_022")
            .collect::<Vec<_>>();
        assert_eq!(findings.len(), 5);
        assert!(findings.iter().all(|finding| {
            finding
                .details
                .as_ref()
                .and_then(|details| details.get("affected_records"))
                .map(String::as_str)
                == Some("1")
        }));
    }

    #[test]
    fn jpn_022_aggregates_repeated_missing_stop_fields() {
        let (mut recs, _map) = empty();
        recs.gtfs_jp_profile = GtfsJpProfile::V4;
        recs.has_gtfs_jp_file = true;
        recs.stops = vec![stop("S1"), stop("S2"), stop("S3")];

        let result = check(&recs, &EntityMap::default(), 20260824);
        let findings = result
            .notices
            .iter()
            .filter(|notice| {
                notice.rule_id == "JPN_022"
                    && notice.file.as_deref() == Some("stops.txt")
                    && notice.field.as_deref() == Some("location_type")
            })
            .collect::<Vec<_>>();

        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].entity_type, EntityType::Feed);
        assert_eq!(findings[0].line, None);
        assert_eq!(findings[0].observed_value.as_deref(), Some("3"));
        assert_eq!(findings[0].expected_value, None);
        assert_eq!(
            findings[0]
                .details
                .as_ref()
                .and_then(|details| details.get("affected_records"))
                .map(String::as_str),
            Some("3")
        );
    }

    #[test]
    fn jpn_020_reports_bad_office_url_and_phone() {
        let (mut recs, _map) = empty();
        let mut row = RowMap::default();
        row.insert("office_url".to_string(), "not-a-url".to_string());
        row.insert("office_phone".to_string(), "x".to_string());
        recs.office_jp = vec![OfficeJpRecord {
            office_id: "O1".into(),
            office_name: Some("Ofis".into()),
            row,
            line: 9,
        }];
        let result = check(&recs, &EntityMap::default(), 20260824);
        assert_eq!(
            result
                .notices
                .iter()
                .filter(|n| n.rule_id == "JPN_020")
                .count(),
            2
        );
    }

    #[test]
    fn jpn_021_reports_conflicting_kana_values() {
        let (mut recs, _map) = empty();
        recs.stops = vec![stop("S1")];
        let translation = |value: &str, line| TranslationRecord {
            table_name: "stops".into(),
            field_name: "stop_name".into(),
            language: "ja-Hrkt".into(),
            translation: value.into(),
            record_id: Some("S1".into()),
            record_sub_id: None,
            field_value: None,
            row: Default::default(),
            line,
        };
        recs.translations = vec![
            translation("とうきょう", 2),
            translation("トウキョウ", 3),
            translation("Tokyo", 4),
            translation("", 5),
        ];
        let result = check(&recs, &EntityMap::default(), 20260824);
        let conflict = result
            .notices
            .iter()
            .find(|n| n.rule_id == "JPN_021" && n.line == Some(3))
            .expect("JPN_021 çelişki bulgusu");
        assert!(
            conflict.message.contains("the first row 2"),
            "ilk görülen satır korunmalı: {}",
            conflict.message
        );
        // Planner context: the target and the other reading's line (details only).
        let d = conflict.details.as_ref().expect("JPN_021 details");
        assert_eq!(d.get("issue").map(String::as_str), Some("conflict"));
        assert_eq!(d.get("other_line").map(String::as_str), Some("2"));
        assert!(d.contains_key("table_name") && d.contains_key("field_name"));
        let empty = result
            .notices
            .iter()
            .find(|n| n.rule_id == "JPN_021" && n.line == Some(5))
            .and_then(|n| n.details.as_ref())
            .and_then(|d| d.get("issue").cloned());
        assert_eq!(empty.as_deref(), Some("empty"));
        assert!(result
            .notices
            .iter()
            .any(|n| n.rule_id == "JPN_021" && n.line == Some(4)));
        assert!(result
            .notices
            .iter()
            .any(|n| n.rule_id == "JPN_021" && n.line == Some(5)));
    }

    #[test]
    fn xfl_presence_checks_respect_file_headers() {
        let blank_group = || crate::k2::location_groups::LocationGroupRecord {
            location_group_id: String::new(),
            line: 2,
        };
        let blank_group_stop = || crate::k2::location_groups::LocationGroupStopRecord {
            location_group_id: String::new(),
            stop_id: String::new(),
            line: 2,
        };
        let xfl_rules = ["XFL_032", "XFL_033", "XFL_034"];

        let mut missing_headers = EntityRecords {
            location_groups: vec![blank_group()],
            location_group_stops: vec![blank_group_stop()],
            location_groups_has_location_group_id: Some(false),
            location_group_stops_has_location_group_id: Some(false),
            location_group_stops_has_stop_id: Some(false),
            ..EntityRecords::default()
        };
        let result = check(&missing_headers, &EntityMap::default(), 20260909);
        assert!(!result
            .notices
            .iter()
            .any(|notice| xfl_rules.contains(&notice.rule_id.as_str())));

        missing_headers.location_groups_has_location_group_id = Some(true);
        missing_headers.location_group_stops_has_location_group_id = Some(true);
        missing_headers.location_group_stops_has_stop_id = Some(true);
        let result = check(&missing_headers, &EntityMap::default(), 20260909);
        for rule in xfl_rules {
            assert!(
                result.notices.iter().any(|notice| notice.rule_id == rule),
                "blank value in a declared column must produce {rule}: {:?}",
                result.notices
            );
        }

        missing_headers.location_groups[0].location_group_id = "LG1".into();
        missing_headers.location_group_stops[0].location_group_id = "LG1".into();
        missing_headers.location_group_stops[0].stop_id = "S1".into();
        let result = check(&missing_headers, &EntityMap::default(), 20260909);
        assert!(!result
            .notices
            .iter()
            .any(|notice| xfl_rules.contains(&notice.rule_id.as_str())));
    }

    #[test]
    fn stm001_includes_stop_time_trip_evidence_without_changing_notice_fields() {
        let (mut recs, map) = empty();
        recs.stop_times = vec![
            StopTimeRecord {
                trip_id: "MISSING".into(),
                stop_id: "S1".into(),
                stop_sequence: Some(1),
                departure_time: Some((6, 15, 0)),
                line: 2,
                ..Default::default()
            },
            StopTimeRecord {
                trip_id: "MISSING".into(),
                stop_id: "S2".into(),
                stop_sequence: Some(2),
                arrival_time: Some((7, 2, 0)),
                line: 3,
                ..Default::default()
            },
        ];
        recs.stop_times_index = StopTimesIndex::from_records(&recs.stop_times);
        let result = check(&recs, &map, 20260515);
        let findings: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "STM_001")
            .collect();
        assert_eq!(findings.len(), 1);
        let details = findings[0].details.as_ref().expect("STM_001 trip evidence");
        assert_eq!(details.get("first_stop_id").map(String::as_str), Some("S1"));
        assert_eq!(details.get("last_stop_id").map(String::as_str), Some("S2"));
        assert_eq!(
            details.get("first_departure").map(String::as_str),
            Some("06:15:00")
        );
        assert_eq!(
            details.get("last_arrival").map(String::as_str),
            Some("07:02:00")
        );
        assert_eq!(details.get("stop_count").map(String::as_str), Some("2"));
        assert_eq!(findings[0].observed_value.as_deref(), Some("MISSING"));
        assert_eq!(findings[0].expected_value, None);
    }
}
