use gtfs_core::EntityType;

use super::common::{
    add_row_fields, build_row_map, get_raw_field, get_trimmed_field, make_k2_notice, parse_f64,
    RowMap, shared_columns,
};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct LevelRecord {
    pub level_id: String,
    pub level_index: Option<f64>,
    pub level_name: Option<String>,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for level findings: the row as written.
pub const LEVEL_FIELDS: &[&str] = &["level_id", "level_index", "level_name"];

pub fn validate_levels(file: &RawFile) -> (Vec<LevelRecord>, Vec<gtfs_core::Notice>) {
    let mut notices = Vec::new();
    let mut records = Vec::new();
    let mut counter = 0;

    let columns = shared_columns(&file.headers);
    for (row_idx, row) in file.rows.iter().enumerate() {
        let line = file.line_of(row_idx);
        let row_map = build_row_map(&columns, row);
        let first_notice = notices.len();
        let level_id = get_raw_field(&row_map, "level_id")
            .unwrap_or("")
            .to_string();
        // LVL_008: level_id required (if the column is absent, ARC_025 takes over → skip)
        if get_raw_field(&row_map, "level_id").map(str::trim) == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "LVL_008",
                EntityType::Level,
                None,
                Some(&row_map),
                &file.name,
                Some(line),
                Some("level_id"),
                Some(String::new()),
                None,
                "level_id is required.".to_string(),
                "Give every level a unique level_id.",
            ));
        }
        let entity_id = (!level_id.is_empty()).then_some(level_id.clone());

        let level_index = match parse_f64(&row_map, "level_index") {
            Ok(v) => {
                // LVL_007: level_index required (if the column is absent, ARC_025 takes over → skip)
                if v.is_none() && get_trimmed_field(&row_map, "level_index") == Some("") {
                    notices.push(make_k2_notice(
                        &mut counter,
                        "LVL_007",
                        EntityType::Level,
                        entity_id.clone(),
                        Some(&row_map),
                        &file.name,
                        Some(line),
                        Some("level_index"),
                        Some(String::new()),
                        None,
                        "level_index is required.".to_string(),
                        "Fill in the level_index field with a numeric value.",
                    ));
                }
                v
            }
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "LVL_002",
                    EntityType::Level,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("level_index"),
                    get_trimmed_field(&row_map, "level_index").map(str::to_string),
                    None,
                    err,
                    "Enter a valid numeric value for level_index.",
                ));
                None
            }
        };

        let level_name = get_trimmed_field(&row_map, "level_name")
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string);
        if level_name.is_none() {
            notices.push(make_k2_notice(
                &mut counter,
                "LVL_003",
                EntityType::Level,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                Some("level_name"),
                Some(String::new()),
                None,
                "level_name is recommended but missing.".to_string(),
                "Add a readable level_name.",
            ));
        }

        // LVL_005: level_name is too long (> 255 characters)
        if let Some(ref name) = level_name {
            if name.len() > 255 {
                notices.push(make_k2_notice(
                    &mut counter,
                    "LVL_005",
                    EntityType::Level,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("level_name"),
                    Some(name.len().to_string()),
                    Some("≤ 255 karakter".to_string()),
                    format!(
                        "Level '{}' has a level_name of {} characters — it exceeds the 255 limit.",
                        level_id,
                        name.len()
                    ),
                    "Keep level_name under 255 characters.",
                ));
            }
        }

        add_row_fields(&row_map, LEVEL_FIELDS, &mut notices[first_notice..]);
        records.push(LevelRecord {
            level_id,
            level_index,
            level_name,
            row: row_map,
            line,
        });
    }

    (records, notices)
}
