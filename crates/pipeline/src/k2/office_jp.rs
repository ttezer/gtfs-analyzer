use super::common::{build_row_map, get_raw_field, get_trimmed_field, shared_columns, RowMap};
use crate::k1_parse::RawFile;

/// GTFS-JP `office_jp.txt` — operator office definitions. `office_id` is the primary
/// key and is referenced by `trips.jp_office_id` (JPN_002).
#[derive(Debug, Clone)]
pub struct OfficeJpRecord {
    pub office_id: String,
    pub office_name: Option<String>,
    pub row: RowMap,
    pub line: u64,
}

pub fn parse_office_jp(file: &RawFile) -> Vec<OfficeJpRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            OfficeJpRecord {
                office_id: get_raw_field(&row_map, "office_id")
                    .unwrap_or("")
                    .to_string(),
                office_name: get_trimmed_field(&row_map, "office_name")
                    .filter(|v| !v.trim().is_empty())
                    .map(str::to_string),
                row: row_map,
                line: file.line_of(row_idx),
            }
        })
        .collect()
}
