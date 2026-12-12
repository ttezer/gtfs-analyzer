use super::common::{build_row_map, get_raw_field, shared_columns, RowMap};
use crate::k1_parse::RawFile;

/// GTFS-JP `agency_jp.txt` — the operator's official/legal information. `agency_id`
/// is a foreign key referencing `agency.txt` (JPN_003).
#[derive(Debug, Clone)]
pub struct AgencyJpRecord {
    pub agency_id: Option<String>,
    pub row: RowMap,
    pub line: u64,
}

pub fn parse_agency_jp(file: &RawFile) -> Vec<AgencyJpRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            AgencyJpRecord {
                agency_id: get_raw_field(&row_map, "agency_id")
                    .filter(|v| !v.trim().is_empty())
                    .map(str::to_string),
                row: row_map,
                line: file.line_of(row_idx),
            }
        })
        .collect()
}
