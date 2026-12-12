use gtfs_core::EntityType;

use super::common::{
    build_row_map, get_raw_field, get_trimmed_field, make_k2_notice, parse_f64, parse_i32,
    parse_u32, validate_enum, RowMap, shared_columns,
};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct PathwayRecord {
    pub pathway_id: String,
    pub from_stop_id: String,
    pub to_stop_id: String,
    pub pathway_mode: Option<u32>,
    pub is_bidirectional: Option<u32>,
    pub length: Option<f64>,
    pub traversal_time: Option<u32>,
    pub stair_count: Option<i32>,
    pub max_slope: Option<f64>,
    pub min_width: Option<f64>,
    pub row: RowMap,
    pub line: u64,
}

/// The pathway row's own values on its row checks (PTH_004…PTH_028), so the planner card can
/// name the pathway by its kind and ends. The shared step in lib.rs adds the station later and
/// does not overwrite these. Only `details` keys are added.
fn add_pathway_row_context(findings: &mut [gtfs_core::Notice], row: &RowMap) {
    for finding in findings {
        let details = finding.details.get_or_insert_with(Default::default);
        for key in [
            "from_stop_id",
            "to_stop_id",
            "pathway_mode",
            "is_bidirectional",
            "length",
            "traversal_time",
            "stair_count",
            "max_slope",
            "min_width",
        ] {
            if let Some(value) = get_trimmed_field(row, key).filter(|v| !v.is_empty()) {
                details.insert(key.to_string(), value.to_string());
            }
        }
    }
}

/// Feed summaries (PTH_008/009/025/029): each example pathway's ends and kind, so the card can
/// name the examples instead of listing pathway codes. Only `details` keys are added.
fn add_pathway_examples(
    details: &mut std::collections::BTreeMap<String, String>,
    examples: &[String],
    records: &[PathwayRecord],
) {
    for (i, id) in examples.iter().enumerate() {
        let Some(rec) = records.iter().find(|r| &r.pathway_id == id) else {
            continue;
        };
        details.insert(
            format!("example_{i}_from_stop_id"),
            rec.from_stop_id.clone(),
        );
        details.insert(format!("example_{i}_to_stop_id"), rec.to_stop_id.clone());
        if let Some(mode) = rec.pathway_mode {
            details.insert(format!("example_{i}_pathway_mode"), mode.to_string());
        }
    }
}

pub fn validate_pathways(file: &RawFile) -> (Vec<PathwayRecord>, Vec<gtfs_core::Notice>) {
    let mut notices = Vec::new();
    let mut records = Vec::new();
    let mut counter = 0;
    // PTH_009 (#15 Mode A): per-pathway emission produced hundreds of thousands of notices in
    // large feeds (one kind of optional-field absence, with the same action for all). Reduce it
    // to ONE feed-level summary (STM_050 pattern): actual count + first examples in details;
    // one emit at the end of the loop.
    let mut pth009_count: u32 = 0;
    let mut pth009_examples: Vec<String> = Vec::new();
    // PTH_008 (#15): PTH_009's twin (stair_count missing on a stairway) — same feed aggregate.
    let mut pth008_count: u32 = 0;
    let mut pth008_examples: Vec<String> = Vec::new();
    let mut pth025_count: u32 = 0;
    let mut pth025_examples: Vec<String> = Vec::new();
    let mut pth029_count: u32 = 0;
    let mut pth029_examples: Vec<String> = Vec::new();

    let columns = shared_columns(&file.headers);
    for (row_idx, row) in file.rows.iter().enumerate() {
        let line = file.line_of(row_idx);
        let first_notice = notices.len();
        let row_map = build_row_map(&columns, row);
        let pathway_id = get_raw_field(&row_map, "pathway_id")
            .unwrap_or("")
            .to_string();
        let entity_id = (!pathway_id.is_empty()).then_some(pathway_id.clone());
        // PTH_020: pathway_id required (if the column is absent, ARC_025 takes over → skip)
        if get_raw_field(&row_map, "pathway_id").map(str::trim) == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "PTH_020",
                EntityType::Pathway,
                None,
                Some(&row_map),
                &file.name,
                Some(line),
                Some("pathway_id"),
                Some(String::new()),
                None,
                "pathway_id is required.".to_string(),
                "Give every pathway a unique pathway_id.",
            ));
        }

        let pathway_mode = parse_enum_u32(
            &row_map,
            &mut notices,
            &mut counter,
            "PTH_004",
            "pathway_mode",
            &["1", "2", "3", "4", "5", "6", "7"],
            &entity_id,
            line,
            &file.name,
        );
        let is_bidirectional = parse_enum_u32(
            &row_map,
            &mut notices,
            &mut counter,
            "PTH_005",
            "is_bidirectional",
            &["0", "1"],
            &entity_id,
            line,
            &file.name,
        );
        // Strict raw parsing above deliberately keeps lexical whitespace visible. For
        // cross-field semantics, a trim-valid value must still participate; otherwise a
        // whitespace-derived parse failure could hide an independent PTH_016/PTH_028/PTH_008
        // or PTH_009 finding.
        let pathway_mode_semantic =
            get_trimmed_field(&row_map, "pathway_mode").and_then(|value| value.parse::<u32>().ok());
        let is_bidirectional_semantic = get_trimmed_field(&row_map, "is_bidirectional")
            .and_then(|value| value.parse::<u32>().ok());
        if get_trimmed_field(&row_map, "pathway_mode") == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "PTH_023",
                EntityType::Pathway,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                Some("pathway_mode"),
                Some(String::new()),
                None,
                "pathway_mode is required.".to_string(),
                "Set pathway_mode to a value between 1 and 7.",
            ));
        }
        if get_trimmed_field(&row_map, "is_bidirectional") == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "PTH_024",
                EntityType::Pathway,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                Some("is_bidirectional"),
                Some(String::new()),
                None,
                "is_bidirectional is required.".to_string(),
                "Set is_bidirectional to 0 or 1.",
            ));
        }

        let length = parse_nonnegative_f64(
            &row_map,
            &mut notices,
            &mut counter,
            "PTH_006",
            "length",
            &entity_id,
            line,
            &file.name,
        );
        if matches!(pathway_mode_semantic, Some(1 | 6 | 7))
            && length.is_none()
            && get_trimmed_field(&row_map, "length").is_none_or(str::is_empty)
        {
            pth025_count += 1;
            if pth025_examples.len() < 5 {
                if let Some(id) = &entity_id {
                    pth025_examples.push(id.clone());
                }
            }
        }
        let traversal_time = parse_positive_u32(
            &row_map,
            &mut notices,
            &mut counter,
            "PTH_007",
            "traversal_time",
            &entity_id,
            line,
            &file.name,
        );
        // PTH_029: the spec RECOMMENDS traversal_time for moving walkway (3), escalator (4),
        // and elevator (5). PTH_007 above checks the value's validity; this rule checks absence.
        // The exact same pattern as PTH_025 (length) — only the pathway_mode set differs.
        if matches!(pathway_mode_semantic, Some(3..=5))
            && traversal_time.is_none()
            && get_trimmed_field(&row_map, "traversal_time").is_none_or(str::is_empty)
        {
            pth029_count += 1;
            if pth029_examples.len() < 5 {
                if let Some(id) = &entity_id {
                    pth029_examples.push(id.clone());
                }
            }
        }
        let min_width = parse_positive_f64(
            &row_map,
            &mut notices,
            &mut counter,
            "PTH_010",
            "min_width",
            &entity_id,
            line,
            &file.name,
        );

        let from_stop_id = get_raw_field(&row_map, "from_stop_id").unwrap_or("");
        let to_stop_id = get_raw_field(&row_map, "to_stop_id").unwrap_or("");
        if get_raw_field(&row_map, "from_stop_id").map(str::trim) == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "PTH_021",
                EntityType::Pathway,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                Some("from_stop_id"),
                Some(String::new()),
                None,
                "from_stop_id is required.".to_string(),
                "Enter the pathway start stop.",
            ));
        }
        if get_raw_field(&row_map, "to_stop_id").map(str::trim) == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "PTH_022",
                EntityType::Pathway,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                Some("to_stop_id"),
                Some(String::new()),
                None,
                "to_stop_id is required.".to_string(),
                "Enter the pathway end stop.",
            ));
        }
        if !from_stop_id.is_empty() && from_stop_id == to_stop_id {
            notices.push(make_k2_notice(
                &mut counter,
                "PTH_011",
                EntityType::Pathway,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                // The violation is that the two endpoints are the SAME.
                Some("from_stop_id|to_stop_id"),
                Some(from_stop_id.to_string()),
                None,
                "from_stop_id and to_stop_id are the same.".to_string(),
                "Specify two different stops in each pathway row.",
            ));
        }

        if matches!(pathway_mode_semantic, Some(7)) && matches!(is_bidirectional_semantic, Some(1))
        {
            notices.push(make_k2_notice(
                &mut counter,
                "PTH_016",
                EntityType::Pathway,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                // The violation is the COMBINATION of the two field values; `observed_value` already
                // recorded it, but `field` did not.
                Some("pathway_mode|is_bidirectional"),
                Some("pathway_mode=7, is_bidirectional=1".to_string()),
                Some("is_bidirectional=0".to_string()),
                "Exit gate pathways cannot be bidirectional.".to_string(),
                "Set is_bidirectional to 0 for pathway_mode=7.",
            ));
        }

        let max_slope = match parse_f64(&row_map, "max_slope") {
            Ok(v) => v,
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "PTH_017",
                    EntityType::Pathway,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("max_slope"),
                    get_trimmed_field(&row_map, "max_slope").map(str::to_string),
                    None,
                    err,
                    "Enter max_slope as a decimal number.",
                ));
                None
            }
        };
        // PTH_028 (split from PTH_017): the spec says "should" here and the Presence column is
        // plain `Optional` — a document that expresses real prohibitions in 14 fields using
        // `Conditionally Forbidden` deliberately does not do so here. Recommendation → Quality.
        if max_slope.is_some() && !matches!(pathway_mode_semantic, Some(1 | 3)) {
            notices.push(make_k2_notice(
                &mut counter,
                "PTH_028",
                EntityType::Pathway,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                Some("max_slope"),
                max_slope.map(|v| v.to_string()),
                Some("pathway_mode 1 or 3".to_string()),
                "max_slope is only valid for pathway_mode 1 or 3.".to_string(),
                "The specification recommends max_slope only for walkways (pathway_mode=1) and moving sidewalks (3).",
            ));
        }

        // PTH_027: spec type `Non-null integer`. Both violations are the same fact:
        //   (a) not an integer — previously silently dropped by `Err(_) => None`,
        //   (b) zero — the only value excluded by the type; it carries no direction information.
        let stair_count = match parse_i32(&row_map, "stair_count") {
            Ok(Some(0)) => {
                notices.push(make_k2_notice(
                    &mut counter, "PTH_027", EntityType::Pathway, entity_id.clone(),
                    Some(&row_map), &file.name, Some(line), Some("stair_count"),
                    Some("0".to_string()), Some("non-zero integer".to_string()),
                    "stair_count cannot be zero — a positive value means up, a negative value means down.".to_string(),
                    "Change stair_count to the real number of steps (positive going up, negative going down) or leave the field empty.",
                ));
                None
            }
            Ok(v) => v,
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter, "PTH_027", EntityType::Pathway, entity_id.clone(),
                    Some(&row_map), &file.name, Some(line), Some("stair_count"),
                    get_trimmed_field(&row_map, "stair_count").map(str::to_string),
                    Some("non-zero integer".to_string()), err,
                    "Enter stair_count as an integer (positive going up, negative going down).",
                ));
                None
            }
        };

        // PTH_008: stair_count missing on a stairway — summarize at feed level (one emit below)
        if matches!(pathway_mode_semantic, Some(2)) && stair_count.is_none() {
            pth008_count += 1;
            if pth008_examples.len() < 5 {
                if let Some(id) = &entity_id {
                    pth008_examples.push(id.clone());
                }
            }
        }

        // PTH_009: max_slope missing on a walkway — summarize at feed level (one emit below)
        if matches!(pathway_mode_semantic, Some(1)) && max_slope.is_none() {
            let raw = get_trimmed_field(&row_map, "max_slope");
            if raw.map(|s| s.is_empty()).unwrap_or(true) {
                pth009_count += 1;
                if pth009_examples.len() < 5 {
                    if let Some(id) = &entity_id {
                        pth009_examples.push(id.clone());
                    }
                }
            }
        }

        // PTH_018: signposted_as is too long (> 255 characters)
        if let Some(sign) = get_trimmed_field(&row_map, "signposted_as") {
            if sign.len() > 255 {
                notices.push(make_k2_notice(
                    &mut counter,
                    "PTH_018",
                    EntityType::Pathway,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("signposted_as"),
                    Some(sign.len().to_string()),
                    Some("≤ 255 karakter".to_string()),
                    format!(
                        "signposted_as is {} characters long; the recommended maximum is 255.",
                        sign.len()
                    ),
                    "Keep the signposted_as value under 255 characters.",
                ));
            }
        }

        add_pathway_row_context(&mut notices[first_notice..], &row_map);
        records.push(PathwayRecord {
            pathway_id,
            from_stop_id: from_stop_id.to_string(),
            to_stop_id: to_stop_id.to_string(),
            pathway_mode,
            is_bidirectional,
            length,
            traversal_time,
            stair_count,
            max_slope,
            min_width,
            row: row_map,
            line,
        });
    }

    // PTH_009: one feed-level summary. One notice → capped_totals is unaffected; the actual count
    // is in details.affected_pathways (the UI can say "1 shown, N affected"). EntityType::Feed
    // + scope None (registry Feed dedup). field=max_slope and file=pathways.txt are preserved.
    if pth009_count > 0 {
        let mut n = make_k2_notice(
            &mut counter,
            "PTH_009",
            EntityType::Feed,
            None,
            None,
            &file.name,
            None,
            Some("max_slope"),
            Some(pth009_count.to_string()),
            None,
            format!("max_slope is missing on {pth009_count} walkway pathways (pathway_mode=1)."),
            "Add max_slope to the affected pathways.txt records, or fix the data source.",
        );
        let mut d = std::collections::BTreeMap::new();
        d.insert("affected_pathways".to_string(), pth009_count.to_string());
        if !pth009_examples.is_empty() {
            d.insert("example_pathways".to_string(), pth009_examples.join(", "));
            add_pathway_examples(&mut d, &pth009_examples, &records);
        }
        n.details = Some(d.into());
        notices.push(n);
    }

    // PTH_008: one feed-level summary (same pattern as PTH_009).
    if pth008_count > 0 {
        let mut n = make_k2_notice(
            &mut counter,
            "PTH_008",
            EntityType::Feed,
            None,
            None,
            &file.name,
            None,
            Some("stair_count"),
            Some(pth008_count.to_string()),
            None,
            format!("stair_count is missing on {pth008_count} stairs pathways (pathway_mode=2)."),
            "Add stair_count to the affected pathways.txt records, or fix the data source.",
        );
        let mut d = std::collections::BTreeMap::new();
        d.insert("affected_pathways".to_string(), pth008_count.to_string());
        if !pth008_examples.is_empty() {
            d.insert("example_pathways".to_string(), pth008_examples.join(", "));
            add_pathway_examples(&mut d, &pth008_examples, &records);
        }
        n.details = Some(d.into());
        notices.push(n);
    }
    if pth029_count > 0 {
        let mut n = make_k2_notice(&mut counter, "PTH_029", EntityType::Feed, None, None,
            &file.name, None, Some("traversal_time"), Some(pth029_count.to_string()), None,
            format!("The recommended traversal_time is missing on {pth029_count} moving sidewalk/escalator/elevator records."),
            "Add traversal_time in seconds to records whose pathway_mode is 3, 4, or 5.");
        let mut d = std::collections::BTreeMap::new();
        d.insert("affected_pathways".to_string(), pth029_count.to_string());
        if !pth029_examples.is_empty() {
            d.insert("example_pathways".to_string(), pth029_examples.join(", "));
            add_pathway_examples(&mut d, &pth029_examples, &records);
        }
        n.details = Some(d.into());
        notices.push(n);
    }
    if pth025_count > 0 {
        let mut n = make_k2_notice(
            &mut counter,
            "PTH_025",
            EntityType::Feed,
            None,
            None,
            &file.name,
            None,
            Some("length"),
            Some(pth025_count.to_string()),
            None,
            format!("The recommended length is missing on {pth025_count} walkway/fare gate/exit gate records."),
            "Add length in metres to records whose pathway_mode is 1, 6, or 7.",
        );
        let mut d = std::collections::BTreeMap::new();
        d.insert("affected_pathways".to_string(), pth025_count.to_string());
        if !pth025_examples.is_empty() {
            d.insert("example_pathways".to_string(), pth025_examples.join(", "));
            add_pathway_examples(&mut d, &pth025_examples, &records);
        }
        n.details = Some(d.into());
        notices.push(n);
    }

    (records, notices)
}

// Pathway field parsing and notice context are deliberately separate parameters;
// a shared parameter struct would carry unnecessary state in these four small validators.
#[allow(clippy::too_many_arguments)]
fn parse_enum_u32(
    row_map: &RowMap,
    notices: &mut Vec<gtfs_core::Notice>,
    counter: &mut u32,
    rule_id: &str,
    field: &str,
    allowed: &[&str],
    entity_id: &Option<String>,
    line: u64,
    file_name: &str,
) -> Option<u32> {
    match parse_u32(row_map, field) {
        Ok(value) => {
            if let Some(v) = value {
                if !validate_enum(&v.to_string(), allowed) {
                    let allowed_str = allowed.join(", ");
                    let remediation =
                        format!("Use one of these values for {field}: {allowed_str}.");
                    notices.push(make_k2_notice(
                        counter,
                        rule_id,
                        EntityType::Pathway,
                        entity_id.clone(),
                        Some(row_map),
                        file_name,
                        Some(line),
                        Some(field),
                        Some(v.to_string()),
                        Some(allowed_str.clone()),
                        format!("{field} is not a valid value."),
                        &remediation,
                    ));
                }
            }
            value
        }
        Err(err) => {
            let allowed_str = allowed.join(", ");
            let remediation =
                format!("Use one of these values for {field}: {allowed_str}.");
            notices.push(make_k2_notice(
                counter,
                rule_id,
                EntityType::Pathway,
                entity_id.clone(),
                Some(row_map),
                file_name,
                Some(line),
                Some(field),
                get_trimmed_field(row_map, field).map(str::to_string),
                Some(allowed_str.clone()),
                err,
                &remediation,
            ));
            None
        }
    }
}

// Each numeric helper carries its own field/message rule explicitly; a parameter struct would
// hide the rule context instead of shortening the calls.
#[allow(clippy::too_many_arguments)]
fn parse_nonnegative_f64(
    row_map: &RowMap,
    notices: &mut Vec<gtfs_core::Notice>,
    counter: &mut u32,
    rule_id: &str,
    field: &str,
    entity_id: &Option<String>,
    line: u64,
    file_name: &str,
) -> Option<f64> {
    match parse_f64(row_map, field) {
        Ok(value) => {
            if let Some(v) = value {
                if v < 0.0 {
                    notices.push(make_k2_notice(
                        counter,
                        rule_id,
                        EntityType::Pathway,
                        entity_id.clone(),
                        Some(row_map),
                        file_name,
                        Some(line),
                        Some(field),
                        Some(v.to_string()),
                        Some(">= 0".to_string()),
                        format!("{field} cannot be negative."),
                        "Set the field to zero or a positive value.",
                    ));
                }
            }
            value
        }
        Err(err) => {
            notices.push(make_k2_notice(
                counter,
                rule_id,
                EntityType::Pathway,
                entity_id.clone(),
                Some(row_map),
                file_name,
                Some(line),
                Some(field),
                get_trimmed_field(row_map, field).map(str::to_string),
                None,
                err,
                "Set the field to a valid numeric value.",
            ));
            None
        }
    }
}

// Each numeric helper carries its own field/message rule explicitly; a parameter struct would
// hide the rule context instead of shortening the calls.
#[allow(clippy::too_many_arguments)]
fn parse_positive_f64(
    row_map: &RowMap,
    notices: &mut Vec<gtfs_core::Notice>,
    counter: &mut u32,
    rule_id: &str,
    field: &str,
    entity_id: &Option<String>,
    line: u64,
    file_name: &str,
) -> Option<f64> {
    match parse_f64(row_map, field) {
        Ok(value) => {
            if let Some(v) = value {
                if v <= 0.0 {
                    notices.push(make_k2_notice(
                        counter,
                        rule_id,
                        EntityType::Pathway,
                        entity_id.clone(),
                        Some(row_map),
                        file_name,
                        Some(line),
                        Some(field),
                        Some(v.to_string()),
                        Some("> 0".to_string()),
                        format!("{field} must be positive."),
                        "Set the field to a positive value.",
                    ));
                }
            }
            value
        }
        Err(err) => {
            notices.push(make_k2_notice(
                counter,
                rule_id,
                EntityType::Pathway,
                entity_id.clone(),
                Some(row_map),
                file_name,
                Some(line),
                Some(field),
                get_trimmed_field(row_map, field).map(str::to_string),
                None,
                err,
                "Set the field to a valid numeric value.",
            ));
            None
        }
    }
}

// Each numeric helper carries its own field/message rule explicitly; a parameter struct would
// hide the rule context instead of shortening the calls.
#[allow(clippy::too_many_arguments)]
fn parse_positive_u32(
    row_map: &RowMap,
    notices: &mut Vec<gtfs_core::Notice>,
    counter: &mut u32,
    rule_id: &str,
    field: &str,
    entity_id: &Option<String>,
    line: u64,
    file_name: &str,
) -> Option<u32> {
    match parse_u32(row_map, field) {
        Ok(value) => {
            if let Some(v) = value {
                if v == 0 {
                    notices.push(make_k2_notice(
                        counter,
                        rule_id,
                        EntityType::Pathway,
                        entity_id.clone(),
                        Some(row_map),
                        file_name,
                        Some(line),
                        Some(field),
                        Some(v.to_string()),
                        Some("> 0".to_string()),
                        format!("{field} must be positive."),
                        "Set the field to a positive integer.",
                    ));
                }
            }
            value
        }
        Err(err) => {
            notices.push(make_k2_notice(
                counter,
                rule_id,
                EntityType::Pathway,
                entity_id.clone(),
                Some(row_map),
                file_name,
                Some(line),
                Some(field),
                get_trimmed_field(row_map, field).map(str::to_string),
                None,
                err,
                "Set the field to a valid integer.",
            ));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smol_str::SmolStr;

    fn pathways_file(rows: Vec<Vec<&str>>) -> RawFile {
        let headers = [
            "pathway_id",
            "from_stop_id",
            "to_stop_id",
            "pathway_mode",
            "is_bidirectional",
            "max_slope",
        ];
        RawFile {
            name: "pathways.txt".to_string(),
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(SmolStr::from).collect())
                .collect(),
            bytes: 0,
            raw_text: None,
            zip_entry_name: None,
            skipped: Default::default(),
        }
    }

    #[test]
    fn pth_009_aggregates_to_single_feed_notice_with_count() {
        // #15: 3 walkways (mode=1) have empty max_slope → ONE PTH_009 (feed level),
        // affected_pathways=3. A mode=2 pathway does not count.
        let file = pathways_file(vec![
            vec!["P1", "S1", "S2", "1", "0", ""],
            vec!["P2", "S2", "S3", "1", "0", ""],
            vec!["P3", "S3", "S4", "1", "0", ""],
            vec!["P4", "S4", "S5", "2", "0", ""], // stairs → does not count as PTH_009
        ]);
        let (_, notices) = validate_pathways(&file);
        let pth009: Vec<_> = notices.iter().filter(|n| n.rule_id == "PTH_009").collect();
        assert_eq!(pth009.len(), 1, "PTH_009 feed-seviyesi tek notice olmalı");
        let n = pth009[0];
        assert_eq!(n.entity_type, EntityType::Feed);
        // Planner context: each example's ends and kind (details only).
        let d = n.details.as_ref().expect("PTH_009 details");
        assert_eq!(
            d.get("example_0_from_stop_id").map(String::as_str),
            Some("S1")
        );
        assert_eq!(
            d.get("example_0_to_stop_id").map(String::as_str),
            Some("S2")
        );
        assert_eq!(
            d.get("example_0_pathway_mode").map(String::as_str),
            Some("1")
        );
        assert_eq!(n.field.as_deref(), Some("max_slope"));
        assert_eq!(
            n.details
                .as_ref()
                .and_then(|d| d.get("affected_pathways"))
                .map(String::as_str),
            Some("3"),
        );
    }

    #[test]
    fn pth_008_aggregates_to_single_feed_notice_with_count() {
        // #15: 2 stairs (mode=2) have empty stair_count → ONE PTH_008 (feed level), affected=2.
        let file = pathways_file(vec![
            vec!["P1", "S1", "S2", "2", "0", ""],
            vec!["P2", "S2", "S3", "2", "0", ""],
            vec!["P3", "S3", "S4", "1", "0", ""], // walkway → does not count as PTH_008
        ]);
        let (_, notices) = validate_pathways(&file);
        let pth008: Vec<_> = notices.iter().filter(|n| n.rule_id == "PTH_008").collect();
        assert_eq!(pth008.len(), 1, "PTH_008 feed-seviyesi tek notice olmalı");
        let n = pth008[0];
        assert_eq!(n.entity_type, EntityType::Feed);
        assert_eq!(
            n.details
                .as_ref()
                .and_then(|d| d.get("affected_pathways"))
                .map(String::as_str),
            Some("2"),
        );
    }
    #[test]
    fn pth_025_counts_recommended_modes_without_length() {
        let headers = [
            "pathway_id",
            "from_stop_id",
            "to_stop_id",
            "pathway_mode",
            "is_bidirectional",
            "length",
        ];
        let file = RawFile {
            name: "pathways.txt".into(),
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: [
                ["P1", "S1", "S2", "1", "0", ""],
                ["P2", "S1", "S2", "6", "0", ""],
                ["P3", "S1", "S2", "7", "0", "12"],
                ["P4", "S1", "S2", "2", "0", ""],
            ]
            .into_iter()
            .map(|r| r.into_iter().map(SmolStr::from).collect())
            .collect(),
            bytes: 0,
            raw_text: None,
            zip_entry_name: None,
            skipped: Default::default(),
        };
        let (_, notices) = validate_pathways(&file);
        let n = notices.iter().find(|n| n.rule_id == "PTH_025").unwrap();
        assert_eq!(
            n.details
                .as_ref()
                .unwrap()
                .get("affected_pathways")
                .map(String::as_str),
            Some("2")
        );
    }
    #[test]
    fn pth_029_flags_missing_traversal_time_for_moving_modes() {
        let headers = [
            "pathway_id",
            "from_stop_id",
            "to_stop_id",
            "pathway_mode",
            "is_bidirectional",
            "traversal_time",
        ];
        let file = RawFile {
            name: "pathways.txt".into(),
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: [
                ["P1", "S1", "S2", "3", "0", ""], // moving walkway → counts
                ["P2", "S2", "S3", "4", "0", ""], // escalator → counts
                ["P3", "S3", "S4", "5", "0", ""], // elevator → counts
                ["P4", "S4", "S5", "1", "0", ""], // walkway → NOT PTH_029 (PTH_025's domain)
                ["P5", "S5", "S6", "4", "0", "30"],
            ] // populated → does not count
            .into_iter()
            .map(|r| r.into_iter().map(SmolStr::from).collect())
            .collect(),
            bytes: 0,
            raw_text: None,
            zip_entry_name: None,
            skipped: Default::default(),
        };
        let (_, notices) = validate_pathways(&file);
        let hits: Vec<_> = notices.iter().filter(|n| n.rule_id == "PTH_029").collect();
        assert_eq!(hits.len(), 1, "feed başına tek özet bekleniyor: {hits:?}");
        assert_eq!(
            hits[0].observed_value.as_deref(),
            Some("3"),
            "üç kayıt sayılmalı"
        );
        assert_eq!(hits[0].field.as_deref(), Some("traversal_time"));
    }

    #[test]
    fn pth_029_silent_when_all_moving_modes_have_traversal_time() {
        let headers = [
            "pathway_id",
            "from_stop_id",
            "to_stop_id",
            "pathway_mode",
            "is_bidirectional",
            "traversal_time",
        ];
        let file = RawFile {
            name: "pathways.txt".into(),
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: [
                ["P1", "S1", "S2", "3", "0", "20"],
                ["P2", "S2", "S3", "5", "0", "45"],
            ]
            .into_iter()
            .map(|r| r.into_iter().map(SmolStr::from).collect())
            .collect(),
            bytes: 0,
            raw_text: None,
            zip_entry_name: None,
            skipped: Default::default(),
        };
        let (_, notices) = validate_pathways(&file);
        assert!(
            !notices.iter().any(|n| n.rule_id == "PTH_029"),
            "{notices:?}"
        );
    }
}
