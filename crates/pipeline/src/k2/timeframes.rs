use gtfs_core::EntityType;
use std::collections::HashMap;

use super::common::{
    add_row_fields, build_row_map, get_raw_field, get_trimmed_field, make_k2_notice,
    parse_gtfs_time, RowMap, shared_columns,
};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct TimeframeRecord {
    pub timeframe_group_id: String,
    pub start_time: Option<(u32, u32, u32)>,
    pub end_time: Option<(u32, u32, u32)>,
    pub service_id: String,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for timeframe findings (K2 and K4): the timeframe as written.
pub const TIMEFRAME_FIELDS: &[&str] =
    &["timeframe_group_id", "start_time", "end_time", "service_id"];

pub fn validate_timeframes(file: &RawFile) -> (Vec<TimeframeRecord>, Vec<gtfs_core::Notice>) {
    let mut notices = Vec::new();
    let mut records = Vec::new();
    let mut counter = 0;

    let columns = shared_columns(&file.headers);
    for (row_idx, row) in file.rows.iter().enumerate() {
        let line = file.line_of(row_idx);
        let row_map = build_row_map(&columns, row);
        let first_notice = notices.len();
        let group_id = get_raw_field(&row_map, "timeframe_group_id")
            .unwrap_or("")
            .to_string();
        let entity_id = (!group_id.is_empty()).then_some(group_id.clone());

        if get_raw_field(&row_map, "timeframe_group_id").map(str::trim) == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "TFR_001",
                EntityType::Row,
                None,
                Some(&row_map),
                &file.name,
                Some(line),
                Some("timeframe_group_id"),
                None,
                Some("non-empty".to_string()),
                "timeframe_group_id is required.".to_string(),
                "Enter a timeframe_group_id for each timeframe record.",
            ));
        }

        let service_id = get_raw_field(&row_map, "service_id")
            .unwrap_or("")
            .to_string();

        let start_time = match parse_gtfs_time(&row_map, "start_time") {
            Ok(v) => v,
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "TFR_003",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("start_time"),
                    get_trimmed_field(&row_map, "start_time").map(str::to_string),
                    Some("HH:MM:SS".to_string()),
                    err,
                    "Enter a valid start_time in HH:MM:SS format.",
                ));
                None
            }
        };

        let end_time = match parse_gtfs_time(&row_map, "end_time") {
            Ok(v) => v,
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "TFR_003",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("end_time"),
                    get_trimmed_field(&row_map, "end_time").map(str::to_string),
                    Some("HH:MM:SS".to_string()),
                    err,
                    "Enter a valid end_time in HH:MM:SS format.",
                ));
                None
            }
        };

        // TFR_007: the spec imposes symmetric conditional requirements on both fields —
        // "Required if timeframes.end_time is defined. - Forbidden otherwise" for start_time,
        // and the reverse for end_time. Both may be empty (00:00:00–24:00:00, all day,
        // according to the spec), or both may be populated; ONLY ONE may not be populated.
        // Check the raw field, NOT the parsed value: a format error returns None from parsing
        // and TFR_003 has already been emitted, so this path must not emit a second notice.
        let start_raw_empty = get_trimmed_field(&row_map, "start_time")
            .unwrap_or("")
            .is_empty();
        let end_raw_empty = get_trimmed_field(&row_map, "end_time")
            .unwrap_or("")
            .is_empty();
        if start_raw_empty != end_raw_empty {
            let (missing, present) = if start_raw_empty {
                ("start_time", "end_time")
            } else {
                ("end_time", "start_time")
            };
            notices.push(make_k2_notice(
                &mut counter, "TFR_007", EntityType::Row, entity_id.clone(), Some(&row_map),
                &file.name, Some(line), Some(missing), Some(String::new()),
                Some("non-empty".to_string()),
                format!("{missing} must also be set when {present} is set."),
                "Fill in start_time and end_time together in timeframes.txt, or leave both empty.",
            ));
        }

        // TFR_006: the spec says `timeframes.txt` start_time/end_time — "Values greater than 24:00:00
        // are forbidden". 24:00:00 itself is valid, but anything above it is not. parse_gtfs_time
        // imposes no upper bound on the hour component (25:10:05 is deliberately accepted), so
        // the bound is checked separately here. Compare without converting to seconds: `hour * 3600`
        // overflows u32 for very large hour values.
        for (field, parsed) in [("start_time", start_time), ("end_time", end_time)] {
            let Some((hour, minute, second)) = parsed else {
                continue;
            };
            if hour > 24 || (hour == 24 && (minute > 0 || second > 0)) {
                notices.push(make_k2_notice(
                    &mut counter,
                    "TFR_006",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some(field),
                    get_trimmed_field(&row_map, field).map(str::to_string),
                    Some("<= 24:00:00".to_string()),
                    format!("{field} cannot be greater than 24:00:00."),
                    "Lower the start_time/end_time values in timeframes.txt to 24:00:00 or below.",
                ));
            }
        }

        if let (Some(st), Some(et)) = (start_time, end_time) {
            // u64: parse_gtfs_time imposes no upper bound on the hour component; `hour * 3600` overflows u32.
            let st_secs = st.0 as u64 * 3600 + st.1 as u64 * 60 + st.2 as u64;
            let et_secs = et.0 as u64 * 3600 + et.1 as u64 * 60 + et.2 as u64;
            if et_secs <= st_secs {
                notices.push(make_k2_notice(
                    &mut counter,
                    "TFR_004",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("end_time"),
                    get_trimmed_field(&row_map, "end_time").map(str::to_string),
                    Some("> start_time".to_string()),
                    "end_time must be greater than start_time.".to_string(),
                    "Set end_time to be after start_time.",
                ));
            }
        }

        add_row_fields(&row_map, TIMEFRAME_FIELDS, &mut notices[first_notice..]);
        records.push(TimeframeRecord {
            timeframe_group_id: group_id,
            start_time,
            end_time,
            service_id,
            row: row_map,
            line,
        });
    }

    // TFR_005: overlapping time intervals in the same (timeframe_group_id, service_id) group.
    // Grouping: key → Vec<(start_secs, end_secs, line)>
    type TimeframeIntervals<'a> = HashMap<(&'a str, &'a str), Vec<(u64, u64, u64)>>;
    let mut groups: TimeframeIntervals<'_> = HashMap::new();
    for rec in &records {
        // Spec: an empty start_time is 00:00:00 and an empty end_time is 24:00:00. Only one of them
        // empty (TFR_007) or an unreadable time (TFR_003) leaves the range unknown.
        let is_empty = |field| get_trimmed_field(&rec.row, field).unwrap_or("").is_empty();
        let range = if is_empty("start_time") && is_empty("end_time") {
            Some(((0, 0, 0), (24, 0, 0)))
        } else {
            rec.start_time.zip(rec.end_time)
        };
        if let Some((st, et)) = range {
            let st_secs = st.0 as u64 * 3600 + st.1 as u64 * 60 + st.2 as u64;
            let et_secs = et.0 as u64 * 3600 + et.1 as u64 * 60 + et.2 as u64;
            groups
                .entry((rec.timeframe_group_id.as_str(), rec.service_id.as_str()))
                .or_default()
                .push((st_secs, et_secs, rec.line));
        }
    }
    for ((group_id, service_id), mut intervals) in groups {
        intervals.sort_by_key(|&(st, _, _)| st);
        // Compare with the earlier range that ends last: a long range can also cover later rows
        // that do not touch their direct predecessor.
        let mut longest = intervals[0];
        for &(cur_st, cur_et, cur_line) in &intervals[1..] {
            let (prev_st, prev_et, prev_line) = longest;
            if cur_et > prev_et {
                longest = (cur_st, cur_et, cur_line);
            }
            if cur_st < prev_et {
                notices.push(make_k2_notice(
                    &mut counter, "TFR_005", EntityType::Row,
                    Some(group_id.to_string()), None,
                    &file.name, Some(cur_line), Some("start_time"),
                    Some(format!("{cur_line} / {prev_line}")), None,
                    format!(
                        "timeframe_group_id '{}' service_id '{}': the ranges {prev_st}–{prev_et}s and {cur_st}s overlap.",
                        group_id, service_id
                    ),
                    "Ensure time intervals within the same group and service_id do not overlap.",
                ));
                // Planner context: the calendar and the two ranges that overlap.
                let hms = |s: u64| format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60);
                if let Some(last) = notices.last_mut() {
                    let d = last.details.get_or_insert_with(Default::default);
                    d.insert("service_id".to_string(), service_id.to_string());
                    d.insert("previous_start".to_string(), hms(prev_st));
                    d.insert("previous_end".to_string(), hms(prev_et));
                    d.insert("start_time".to_string(), hms(cur_st));
                }
            }
        }
    }

    (records, notices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k1_parse::RawFile;

    fn make_file(rows: Vec<Vec<&str>>) -> RawFile {
        use smol_str::SmolStr;
        RawFile {
            name: "timeframes.txt".to_string(),
            headers: ["timeframe_group_id", "start_time", "end_time", "service_id"]
                .iter()
                .map(|h| h.to_string())
                .collect(),
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(SmolStr::new).collect())
                .collect(),
            bytes: 0,
            raw_text: None,
            zip_entry_name: None,
            skipped: Default::default(),
        }
    }

    fn tfr_005_lines(rows: Vec<Vec<&str>>) -> Vec<u64> {
        let (_, notices) = validate_timeframes(&make_file(rows));
        let mut lines: Vec<u64> = notices
            .iter()
            .filter(|n| n.rule_id == "TFR_005")
            .filter_map(|n| n.line)
            .collect();
        lines.sort_unstable();
        lines
    }

    #[test]
    fn tfr_005_empty_bounds_are_the_whole_day() {
        // Spec: empty start_time is 00:00:00 and empty end_time is 24:00:00.
        let day = vec!["G", "", "", "H"];
        let morning = vec!["G", "08:00:00", "09:00:00", "H"];
        assert_eq!(tfr_005_lines(vec![day.clone(), morning.clone()]).len(), 1);
        assert_eq!(tfr_005_lines(vec![morning.clone(), day.clone()]).len(), 1);
        assert_eq!(tfr_005_lines(vec![day.clone(), day.clone()]).len(), 1);
        // Alone, or for another service or group, the whole day overlaps nothing.
        assert!(tfr_005_lines(vec![
            day,
            vec!["G", "08:00:00", "09:00:00", "H2"],
            vec!["G2", "08:00:00", "09:00:00", "H"],
        ])
        .is_empty());
    }

    #[test]
    fn tfr_005_half_empty_or_unreadable_ranges_stay_out() {
        // TFR_007 and TFR_003 already report these rows; their range is unknown.
        let morning = vec!["G", "08:00:00", "09:00:00", "H"];
        assert!(tfr_005_lines(vec![morning.clone(), vec!["G", "", "10:00:00", "H"]]).is_empty());
        assert!(tfr_005_lines(vec![morning, vec!["G", "x", "y", "H"]]).is_empty());
    }

    #[test]
    fn tfr_005_compares_with_the_longest_earlier_range() {
        // The third range does not touch the second one but lies inside the first.
        let lines = tfr_005_lines(vec![
            vec!["G", "06:00:00", "20:00:00", "H"],
            vec!["G", "07:00:00", "08:00:00", "H"],
            vec!["G", "12:00:00", "13:00:00", "H"],
            vec!["G", "20:00:00", "21:00:00", "H"],
        ]);
        assert_eq!(lines.len(), 2, "{lines:?}");
    }

    fn tfr_006_count(rows: Vec<Vec<&str>>) -> usize {
        let (_, notices) = validate_timeframes(&make_file(rows));
        notices.iter().filter(|n| n.rule_id == "TFR_006").count()
    }

    #[test]
    fn tfr_006_allows_exactly_twenty_four_hours() {
        // Spec: "Values greater than 24:00:00 are forbidden" — 24:00:00 ITSELF is valid.
        assert_eq!(
            tfr_006_count(vec![vec!["TG1", "08:00:00", "24:00:00", "SVC1"]]),
            0
        );
    }

    #[test]
    fn tfr_006_flags_one_second_past_twenty_four_hours() {
        assert_eq!(
            tfr_006_count(vec![vec!["TG1", "08:00:00", "24:00:01", "SVC1"]]),
            1
        );
    }

    #[test]
    fn tfr_006_flags_start_and_end_separately() {
        assert_eq!(
            tfr_006_count(vec![vec!["TG1", "25:00:00", "26:00:00", "SVC1"]]),
            2
        );
    }

    #[test]
    fn tfr_006_ignores_normal_and_empty_times() {
        assert_eq!(
            tfr_006_count(vec![vec!["TG1", "08:00:00", "12:00:00", "SVC1"]]),
            0
        );
        // An empty value counts as 00:00:00 in the spec; parsing returns None, so it is not a rule violation.
        assert_eq!(tfr_006_count(vec![vec!["TG1", "", "", "SVC1"]]), 0);
    }

    fn tfr_007_count(rows: Vec<Vec<&str>>) -> usize {
        let (_, notices) = validate_timeframes(&make_file(rows));
        notices.iter().filter(|n| n.rule_id == "TFR_007").count()
    }

    #[test]
    fn tfr_007_flags_only_one_side_specified() {
        assert_eq!(tfr_007_count(vec![vec!["TG1", "08:00:00", "", "SVC1"]]), 1);
        assert_eq!(tfr_007_count(vec![vec!["TG1", "", "12:00:00", "SVC1"]]), 1);
    }

    #[test]
    fn tfr_007_allows_both_present_or_both_empty() {
        assert_eq!(
            tfr_007_count(vec![vec!["TG1", "08:00:00", "12:00:00", "SVC1"]]),
            0
        );
        // Spec: empty start_time = 00:00:00, empty end_time = 24:00:00 → both empty means all day.
        assert_eq!(tfr_007_count(vec![vec!["TG1", "", "", "SVC1"]]), 0);
    }

    #[test]
    fn tfr_007_does_not_double_report_a_format_error() {
        // For a format error, parsing returns None but the field IS populated; TFR_003 is emitted, not TFR_007.
        let (_, notices) = validate_timeframes(&make_file(vec![vec![
            "TG1", "notatime", "12:00:00", "SVC1",
        ]]));
        assert_eq!(notices.iter().filter(|n| n.rule_id == "TFR_003").count(), 1);
        assert_eq!(notices.iter().filter(|n| n.rule_id == "TFR_007").count(), 0);
    }

    #[test]
    fn tfr_006_does_not_overflow_on_huge_hour() {
        // hour * 3600 would overflow u32; comparison is performed without converting to seconds.
        assert_eq!(
            tfr_006_count(vec![vec!["TG1", "9999999:00:00", "08:00:00", "SVC1"]]),
            1
        );
    }
}
