use super::common::{build_row_map, get_raw_field, get_trimmed_field, shared_columns, RowMap};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct AreaRecord {
    pub area_id: String,
    pub area_name: Option<String>,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for area findings (K3/K4): the row as written.
pub const AREA_FIELDS: &[&str] = &["area_id", "area_name"];

pub fn parse_areas(file: &RawFile) -> Vec<AreaRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            AreaRecord {
                area_id: get_raw_field(&row_map, "area_id").unwrap_or("").to_string(),
                area_name: get_trimmed_field(&row_map, "area_name")
                    .filter(|v| !v.trim().is_empty())
                    .map(str::to_string),
                row: row_map,
                line: file.line_of(row_idx),
            }
        })
        .collect()
}
