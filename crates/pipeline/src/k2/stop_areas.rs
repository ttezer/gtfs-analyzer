use super::common::{build_row_map, get_raw_field, shared_columns, RowMap};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct StopAreaRecord {
    pub area_id: String,
    pub stop_id: String,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for stop area findings (K3/K4): the row as written.
pub const STOP_AREA_FIELDS: &[&str] = &["area_id", "stop_id"];

pub fn parse_stop_areas(file: &RawFile) -> Vec<StopAreaRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            StopAreaRecord {
                area_id: get_raw_field(&row_map, "area_id").unwrap_or("").to_string(),
                stop_id: get_raw_field(&row_map, "stop_id").unwrap_or("").to_string(),
                row: row_map,
                line: file.line_of(row_idx),
            }
        })
        .collect()
}
