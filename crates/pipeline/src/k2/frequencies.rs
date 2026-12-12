use gtfs_core::EntityType;

use super::common::{
    build_row_map, get_raw_field, get_trimmed_field, make_k2_notice, parse_gtfs_time, parse_u32,
    validate_enum, RowMap, shared_columns,
};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct FrequencyRecord {
    pub trip_id: String,
    pub start_time: Option<(u32, u32, u32)>,
    pub end_time: Option<(u32, u32, u32)>,
    pub headway_secs: Option<u32>,
    pub exact_times: Option<u32>,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context on every frequency finding: the period and headway as written on its row
/// (the engine gave them only in its Turkish message, if at all). Only `details` keys are added.
pub(crate) fn add_frequency_row_context(findings: &mut [gtfs_core::Notice], row: &RowMap) {
    for finding in findings {
        let details = finding.details.get_or_insert_with(Default::default);
        for key in ["start_time", "end_time", "headway_secs", "exact_times"] {
            if let Some(value) = get_trimmed_field(row, key).filter(|v| !v.is_empty()) {
                details.insert(key.to_string(), value.to_string());
            }
        }
    }
}

/// Seconds since midnight as GTFS `HH:MM:SS` (hours may exceed 24).
pub(crate) fn hms(secs: u32) -> String {
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

pub fn validate_frequencies(file: &RawFile) -> (Vec<FrequencyRecord>, Vec<gtfs_core::Notice>) {
    let mut notices = Vec::new();
    let mut records = Vec::new();
    let mut counter = 0u32;

    let columns = shared_columns(&file.headers);
    for (row_idx, row) in file.rows.iter().enumerate() {
        let line = file.line_of(row_idx);
        let row_map = build_row_map(&columns, row);
        let first_notice = notices.len();

        let trip_id = get_raw_field(&row_map, "trip_id").unwrap_or("").to_string();
        let entity_id = (!trip_id.is_empty()).then_some(trip_id.clone());

        // FRQ_001: trip_id required (if the column is absent, ARC_025 takes over → skip)
        if get_raw_field(&row_map, "trip_id").map(str::trim) == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "FRQ_001",
                EntityType::Trip,
                None,
                Some(&row_map),
                &file.name,
                Some(line),
                Some("trip_id"),
                Some(String::new()),
                None,
                "trip_id is required.".to_string(),
                "Fill in trip_id.",
            ));
        }

        // FRQ_002: start_time required + valid HH:MM:SS
        let start_time = match parse_gtfs_time(&row_map, "start_time") {
            Ok(v) => {
                if get_trimmed_field(&row_map, "start_time") == Some("") {
                    notices.push(make_k2_notice(
                        &mut counter,
                        "FRQ_002",
                        EntityType::Trip,
                        entity_id.clone(),
                        Some(&row_map),
                        &file.name,
                        Some(line),
                        Some("start_time"),
                        Some(String::new()),
                        Some("HH:MM:SS".to_string()),
                        "start_time is required.".to_string(),
                        "Enter start_time in HH:MM:SS format.",
                    ));
                }
                v
            }
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FRQ_002",
                    EntityType::Trip,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("start_time"),
                    get_trimmed_field(&row_map, "start_time").map(str::to_string),
                    Some("HH:MM:SS".to_string()),
                    err,
                    "Enter start_time in HH:MM:SS format.",
                ));
                None
            }
        };

        // FRQ_003: end_time required + valid HH:MM:SS
        let end_time = match parse_gtfs_time(&row_map, "end_time") {
            Ok(v) => {
                if get_trimmed_field(&row_map, "end_time") == Some("") {
                    notices.push(make_k2_notice(
                        &mut counter,
                        "FRQ_003",
                        EntityType::Trip,
                        entity_id.clone(),
                        Some(&row_map),
                        &file.name,
                        Some(line),
                        Some("end_time"),
                        Some(String::new()),
                        Some("HH:MM:SS".to_string()),
                        "end_time is required.".to_string(),
                        "Enter end_time in HH:MM:SS format.",
                    ));
                }
                v
            }
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FRQ_003",
                    EntityType::Trip,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("end_time"),
                    get_trimmed_field(&row_map, "end_time").map(str::to_string),
                    Some("HH:MM:SS".to_string()),
                    err,
                    "Enter end_time in HH:MM:SS format.",
                ));
                None
            }
        };

        // FRQ_004: headway_secs required + positive
        let headway_secs = match parse_u32(&row_map, "headway_secs") {
            Ok(v) => {
                match v {
                    None => {
                        // if the column is absent, ARC_025 takes over → skip
                        if get_trimmed_field(&row_map, "headway_secs") == Some("") {
                            notices.push(make_k2_notice(
                                &mut counter,
                                "FRQ_004",
                                EntityType::Trip,
                                entity_id.clone(),
                                Some(&row_map),
                                &file.name,
                                Some(line),
                                Some("headway_secs"),
                                Some(String::new()),
                                Some("> 0".to_string()),
                                "headway_secs is required.".to_string(),
                                "Enter headway_secs as a positive integer.",
                            ));
                        }
                        None
                    }
                    Some(val) => {
                        // FRQ_008: headway_secs == 0
                        if val == 0 {
                            notices.push(make_k2_notice(
                                &mut counter,
                                "FRQ_008",
                                EntityType::Trip,
                                entity_id.clone(),
                                Some(&row_map),
                                &file.name,
                                Some(line),
                                Some("headway_secs"),
                                Some("0".to_string()),
                                Some("> 0".to_string()),
                                "headway_secs must be greater than zero.".to_string(),
                                "Set headway_secs to a positive number of seconds.",
                            ));
                        }
        // FRQ_009: headway_secs is too short (< 60s)
                        if val > 0 && val < 60 {
                            notices.push(make_k2_notice(
                                &mut counter, "FRQ_009", EntityType::Trip, entity_id.clone(),
                                Some(&row_map), &file.name, Some(line), Some("headway_secs"),
                                Some(format!("{val}s")), Some("≥ 60s".to_string()),
                                format!("headway_secs '{val}' seconds — a frequency under 1 minute is not realistic."),
                                "Set headway_secs to at least 60 seconds.",
                            ));
                        }
                        Some(val)
                    }
                }
            }
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FRQ_004",
                    EntityType::Trip,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("headway_secs"),
                    get_trimmed_field(&row_map, "headway_secs").map(str::to_string),
                    Some("> 0".to_string()),
                    err,
                    "Enter headway_secs as a positive integer.",
                ));
                None
            }
        };

        // FRQ_005: end_time must be after start_time
        if let (Some(s), Some(e)) = (start_time, end_time) {
            let s_secs = s.0 * 3600 + s.1 * 60 + s.2;
            let e_secs = e.0 * 3600 + e.1 * 60 + e.2;
            if e_secs <= s_secs {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FRQ_005",
                    EntityType::Trip,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("end_time"),
                    get_trimmed_field(&row_map, "end_time").map(str::to_string),
                    Some("after start_time".to_string()),
                    "end_time must be after start_time.".to_string(),
                    "Set end_time to be after start_time.",
                ));
            }
        }

        // FRQ_012: with exact_times=1, end_time must be AFTER the last departure but WITHIN
        // one headway → (end - start) cannot be an exact multiple of the headway.
        //
        // ⚠️ The same section of the spec says "New headways may start at the exact time the previous
        // headway ends" and GENERALLY permits adjacent periods. `exact_times=1`
        // constraint narrows this general permission: to avoid ambiguity about the last departure,
        // end_time cannot COINCIDE with the next departure. Producers modeling adjacent periods
        // violate this with `exact_times=1` — measured in 4 feeds / 452 rows.
        if let (Some(s), Some(e), Some(h)) = (start_time, end_time, headway_secs) {
            let s_secs = s.0 * 3600 + s.1 * 60 + s.2;
            let e_secs = e.0 * 3600 + e.1 * 60 + e.2;
            let exact = get_trimmed_field(&row_map, "exact_times") == Some("1");
            if exact && h > 0 && e_secs > s_secs && (e_secs - s_secs) % h == 0 {
                notices.push(make_k2_notice(
                    &mut counter, "FRQ_012", EntityType::Trip, entity_id.clone(),
                    Some(&row_map), &file.name, Some(line), Some("end_time"),
                    get_trimmed_field(&row_map, "end_time").map(str::to_string),
                    Some(format!("last departure + 1..{} s", h - 1)),
                    format!(
                        "With exact_times=1, end_time ({}) is exactly one headway ({h} s) after the last departure — the last trip is ambiguous.",
                        get_trimmed_field(&row_map, "end_time").unwrap_or("")
                    ),
                    "Set end_time after the last departure but BEFORE the next one.",
                ));
            }
        }

        // FRQ_007: exact_times must be 0 or 1 if provided
        let exact_times = match parse_u32(&row_map, "exact_times") {
            Ok(v) => {
                if let Some(val) = v {
                    if !validate_enum(&val.to_string(), &["0", "1"]) {
                        notices.push(make_k2_notice(
                            &mut counter, "FRQ_007", EntityType::Trip, entity_id.clone(),
                            Some(&row_map), &file.name, Some(line), Some("exact_times"),
                            Some(val.to_string()), Some("0 or 1".to_string()),
                            "exact_times must be 0 or 1.".to_string(),
                            "Set exact_times to 0 (frequency-based) or 1 (schedule-based).",
                        ));
                    }
                }
                v
            }
            Err(err) => {
                // A NON-NUMERIC value used to be silently dropped: an out-of-range number produced
                // FRQ_007, while "abc" produced no finding. Two branches of the same fact → one rule
                // (the PTH_027 precedent).
                notices.push(make_k2_notice(
                    &mut counter,
                    "FRQ_007",
                    EntityType::Trip,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("exact_times"),
                    get_trimmed_field(&row_map, "exact_times").map(str::to_string),
                    Some("0 or 1".to_string()),
                    err,
                    "Set exact_times to 0 (frequency-based) or 1 (schedule-based).",
                ));
                None
            }
        };

        add_frequency_row_context(&mut notices[first_notice..], &row_map);
        records.push(FrequencyRecord {
            trip_id,
            start_time,
            end_time,
            headway_secs,
            exact_times,
            row: row_map,
            line,
        });
    }

    // FRQ_011: frequency periods overlap in time for the same trip (MD overlapping_frequency).
    // Group valid [start, end) intervals per trip, sort by start, and track max-end to catch
    // non-adjacent overlaps too. Exclude invalid intervals (end ≤ start, FRQ_005).
    use std::collections::HashMap;
    let mut by_trip: HashMap<&str, Vec<(u32, u32, u64, &RowMap)>> = HashMap::new();
    for rec in &records {
        if rec.trip_id.is_empty() {
            continue;
        }
        if let (Some(s), Some(e)) = (rec.start_time, rec.end_time) {
            let s_secs = s.0 * 3600 + s.1 * 60 + s.2;
            let e_secs = e.0 * 3600 + e.1 * 60 + e.2;
            if e_secs > s_secs {
                by_trip
                    .entry(rec.trip_id.as_str())
                    .or_default()
                    .push((s_secs, e_secs, rec.line, &rec.row));
            }
        }
    }
    for (trip, mut periods) in by_trip {
        if periods.len() < 2 {
            continue;
        }
        periods.sort_by_key(|p| p.0);
        let mut max_end = periods[0].1;
        for &(cur_start, cur_end, cur_line, cur_row) in &periods[1..] {
            if cur_start < max_end {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FRQ_011",
                    EntityType::Trip,
                    Some(trip.to_string()),
                    Some(cur_row),
                    &file.name,
                    Some(cur_line),
                    Some("start_time"),
                    get_trimmed_field(cur_row, "start_time").map(str::to_string),
                    Some("must not overlap the previous period".to_string()),
                    format!("The frequencies periods of trip_id '{trip}' overlap in time."),
                    "Adjust the trip's frequencies periods so their time ranges do not overlap.",
                ));
                if let Some(finding) = notices.last_mut() {
                    add_frequency_row_context(std::slice::from_mut(finding), cur_row);
                    finding
                        .details
                        .get_or_insert_with(Default::default)
                        .insert("overlap_until".to_string(), hms(max_end));
                }
            }
            if cur_end > max_end {
                max_end = cur_end;
            }
        }
    }

    (records, notices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k1_parse::RawFile;

    fn make_file(headers: Vec<&str>, rows: Vec<Vec<&str>>) -> RawFile {
        RawFile {
            name: "frequencies.txt".to_string(),
            headers: headers.into_iter().map(str::to_string).collect(),
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(smol_str::SmolStr::from).collect())
                .collect(),
            bytes: 0,
            raw_text: None,
            zip_entry_name: None,
            skipped: Default::default(),
        }
    }

    #[test]
    fn valid_frequency_produces_no_notices() {
        let file = make_file(
            vec!["trip_id", "start_time", "end_time", "headway_secs"],
            vec![vec!["T1", "08:00:00", "12:00:00", "600"]],
        );
        let (records, notices) = validate_frequencies(&file);
        assert_eq!(records.len(), 1);
        assert!(
            notices.is_empty(),
            "Geçerli kayıt notice üretmemeli: {:?}",
            notices
        );
    }

    #[test]
    fn missing_trip_id_produces_frq_001() {
        let file = make_file(
            vec!["trip_id", "start_time", "end_time", "headway_secs"],
            vec![vec!["", "08:00:00", "12:00:00", "600"]],
        );
        let (_, notices) = validate_frequencies(&file);
        assert!(notices.iter().any(|n| n.rule_id == "FRQ_001"));
    }

    #[test]
    fn zero_headway_produces_frq_008() {
        let file = make_file(
            vec!["trip_id", "start_time", "end_time", "headway_secs"],
            vec![vec!["T1", "08:00:00", "12:00:00", "0"]],
        );
        let (_, notices) = validate_frequencies(&file);
        assert!(notices.iter().any(|n| n.rule_id == "FRQ_008"));
    }

    #[test]
    fn end_before_start_produces_frq_005() {
        let file = make_file(
            vec!["trip_id", "start_time", "end_time", "headway_secs"],
            vec![vec!["T1", "12:00:00", "08:00:00", "600"]],
        );
        let (_, notices) = validate_frequencies(&file);
        assert!(notices.iter().any(|n| n.rule_id == "FRQ_005"));
        // Planner context: the period and headway as written (details only).
        let d = notices
            .iter()
            .find(|n| n.rule_id == "FRQ_005")
            .and_then(|n| n.details.as_ref())
            .expect("FRQ_005 details");
        assert_eq!(d.get("start_time").map(String::as_str), Some("12:00:00"));
        assert_eq!(d.get("end_time").map(String::as_str), Some("08:00:00"));
        assert_eq!(d.get("headway_secs").map(String::as_str), Some("600"));
    }

    #[test]
    fn overlapping_periods_produce_frq_011() {
        let file = make_file(
            vec!["trip_id", "start_time", "end_time", "headway_secs"],
            vec![
                vec!["T1", "08:00:00", "12:00:00", "600"],
                vec!["T1", "11:00:00", "14:00:00", "900"], // 11:00 < 12:00 → overlap
            ],
        );
        let (_, notices) = validate_frequencies(&file);
        assert!(
            notices.iter().any(|n| n.rule_id == "FRQ_011"),
            "çakışan dönemler → FRQ_011: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
        let d = notices
            .iter()
            .find(|n| n.rule_id == "FRQ_011")
            .and_then(|n| n.details.as_ref())
            .expect("FRQ_011 details");
        assert_eq!(d.get("start_time").map(String::as_str), Some("11:00:00"));
        assert_eq!(d.get("overlap_until").map(String::as_str), Some("12:00:00"));
    }

    #[test]
    fn adjacent_periods_no_frq_011() {
        let file = make_file(
            vec!["trip_id", "start_time", "end_time", "headway_secs"],
            vec![
                vec!["T1", "08:00:00", "12:00:00", "600"],
                vec!["T1", "12:00:00", "14:00:00", "900"], // adjacent (12:00==12:00) → no overlap
            ],
        );
        let (_, notices) = validate_frequencies(&file);
        assert!(
            !notices.iter().any(|n| n.rule_id == "FRQ_011"),
            "bitişik dönemler FRQ_011 üretmemeli: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
    }
    #[test]
    fn frq_012_flags_end_time_on_headway_boundary() {
        // exact_times=1, 05:00→06:00, headway 3600 → (end-start) is an exact multiple → last departure ambiguous.
        let file = make_file(
            vec![
                "trip_id",
                "start_time",
                "end_time",
                "headway_secs",
                "exact_times",
            ],
            vec![
                vec!["T1", "05:00:00", "06:00:00", "3600", "1"],
                vec!["T2", "05:00:00", "05:59:00", "3600", "1"], // not at the boundary → silent
                vec!["T3", "05:00:00", "06:00:00", "3600", "0"], // exact_times=0 → out of scope
                vec!["T4", "05:00:00", "06:00:00", "3600", ""],  // empty → out of scope
            ],
        );
        let (_, notices) = validate_frequencies(&file);
        let hits: Vec<_> = notices.iter().filter(|n| n.rule_id == "FRQ_012").collect();
        assert_eq!(
            hits.len(),
            1,
            "yalnız exact_times=1 ve tam kat olan: {hits:?}"
        );
        assert_eq!(hits[0].entity_id.as_deref(), Some("T1"));
    }

    #[test]
    fn frq_012_silent_when_frq_005_owns_the_row() {
        // end <= start → FRQ_005's responsibility; FRQ_012 must not speak on the same row.
        let file = make_file(
            vec![
                "trip_id",
                "start_time",
                "end_time",
                "headway_secs",
                "exact_times",
            ],
            vec![vec!["T1", "06:00:00", "05:00:00", "3600", "1"]],
        );
        let (_, notices) = validate_frequencies(&file);
        assert!(notices.iter().any(|n| n.rule_id == "FRQ_005"));
        assert!(
            !notices.iter().any(|n| n.rule_id == "FRQ_012"),
            "{notices:?}"
        );
    }
}
