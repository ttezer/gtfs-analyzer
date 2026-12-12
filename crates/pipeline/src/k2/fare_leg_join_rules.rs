use super::common::{build_row_map, get_trimmed_field, shared_columns, RowMap};
use crate::k1_parse::RawFile;

/// GTFS Fares v2 `fare_leg_join_rules.txt` — matching rules that treat two legs joined by
/// a transfer as one effective fare leg.
///
/// All four fields are part of the composite primary key, so all are stored as raw
/// strings (an empty value is a meaningful part of the key — the spec defines an empty field as
/// "ignored in matching", not as "absent").
#[derive(Debug, Clone)]
pub struct FareLegJoinRuleRecord {
    pub from_network_id: String,
    pub to_network_id: String,
    pub from_stop_id: String,
    pub to_stop_id: String,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for fare leg join rule findings (K3/K4): the row as written.
pub const FARE_LEG_JOIN_FIELDS: &[&str] = &[
    "from_network_id",
    "to_network_id",
    "from_stop_id",
    "to_stop_id",
];

pub fn parse_fare_leg_join_rules(file: &RawFile) -> Vec<FareLegJoinRuleRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            let f = |name: &str| get_trimmed_field(&row_map, name).unwrap_or("").to_string();
            FareLegJoinRuleRecord {
                from_network_id: f("from_network_id"),
                to_network_id: f("to_network_id"),
                from_stop_id: f("from_stop_id"),
                to_stop_id: f("to_stop_id"),
                row: row_map,
                line: file.line_of(row_idx),
            }
        })
        .collect()
}
