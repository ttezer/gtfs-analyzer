use super::common::{build_row_map, get_raw_field, shared_columns, RowMap};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct RouteNetworkRecord {
    pub network_id: String,
    pub route_id: String,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for route network findings (K3/K4): the row as written.
pub const ROUTE_NETWORK_FIELDS: &[&str] = &["network_id", "route_id"];

pub fn parse_route_networks(file: &RawFile) -> Vec<RouteNetworkRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            RouteNetworkRecord {
                network_id: get_raw_field(&row_map, "network_id")
                    .unwrap_or("")
                    .to_string(),
                route_id: get_raw_field(&row_map, "route_id")
                    .unwrap_or("")
                    .to_string(),
                row: row_map,
                line: file.line_of(row_idx),
            }
        })
        .collect()
}
