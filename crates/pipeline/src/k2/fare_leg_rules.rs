use gtfs_core::EntityType;

use super::common::{
    add_row_fields, build_row_map, get_raw_field, get_trimmed_field, make_k2_notice, parse_u32,
    RowMap, shared_columns,
};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct FareLegRuleRecord {
    pub leg_group_id: Option<String>,
    pub network_id: Option<String>,
    pub from_area_id: Option<String>,
    pub to_area_id: Option<String>,
    pub from_timeframe_group_id: Option<String>,
    pub to_timeframe_group_id: Option<String>,
    pub fare_product_id: String,
    pub rule_priority: Option<u32>,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for fare leg rule findings: the row as written.
pub const FARE_LEG_RULE_FIELDS: &[&str] = &[
    "leg_group_id",
    "network_id",
    "from_area_id",
    "to_area_id",
    "from_timeframe_group_id",
    "to_timeframe_group_id",
    "fare_product_id",
    "rule_priority",
];

pub fn validate_fare_leg_rules(file: &RawFile) -> (Vec<FareLegRuleRecord>, Vec<gtfs_core::Notice>) {
    let mut notices = Vec::new();
    let mut records = Vec::new();
    let mut counter = 0;

    let columns = shared_columns(&file.headers);
    for (row_idx, row) in file.rows.iter().enumerate() {
        let line = file.line_of(row_idx);
        let row_map = build_row_map(&columns, row);
        let first_notice = notices.len();
        let leg_group_id = get_raw_field(&row_map, "leg_group_id")
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string);
        let entity_id = leg_group_id.clone();

        let rule_priority = match parse_u32(&row_map, "rule_priority") {
            Ok(v) => v,
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FLG_007",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("rule_priority"),
                    get_trimmed_field(&row_map, "rule_priority").map(str::to_string),
                    Some(">= 0".to_string()),
                    err,
                    "Enter a non-negative integer for rule_priority.",
                ));
                None
            }
        };

        add_row_fields(&row_map, FARE_LEG_RULE_FIELDS, &mut notices[first_notice..]);
        records.push(FareLegRuleRecord {
            leg_group_id,
            network_id: get_raw_field(&row_map, "network_id")
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            from_area_id: get_raw_field(&row_map, "from_area_id")
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            to_area_id: get_raw_field(&row_map, "to_area_id")
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            from_timeframe_group_id: get_raw_field(&row_map, "from_timeframe_group_id")
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            to_timeframe_group_id: get_raw_field(&row_map, "to_timeframe_group_id")
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            fare_product_id: get_raw_field(&row_map, "fare_product_id")
                .unwrap_or("")
                .to_string(),
            rule_priority,
            row: row_map,
            line,
        });
    }

    (records, notices)
}
