use super::common::{build_row_map, get_raw_field, get_trimmed_field, shared_columns, RowMap};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct NetworkRecord {
    pub network_id: String,
    pub network_name: Option<String>,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for network findings (K3/K4): the row as written.
pub const NETWORK_FIELDS: &[&str] = &["network_id", "network_name"];

pub fn parse_networks(file: &RawFile) -> Vec<NetworkRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            NetworkRecord {
                network_id: get_raw_field(&row_map, "network_id")
                    .unwrap_or("")
                    .to_string(),
                network_name: get_trimmed_field(&row_map, "network_name")
                    .filter(|v| !v.trim().is_empty())
                    .map(str::to_string),
                row: row_map,
                line: file.line_of(row_idx),
            }
        })
        .collect()
}
