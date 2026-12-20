use super::common::{build_row_map, get_bare_id, get_trimmed_field, shared_columns, RowMap};
use crate::k1_parse::RawFile;

/// GTFS-JP `pattern_jp.txt` — optional stopping-pattern information.
/// If the file exists, jp_pattern_id is the required row identifier; the other fields
/// are optional text/date fields in the GTFS-JP guide.
#[derive(Debug, Clone)]
pub struct PatternJpRecord {
    pub jp_pattern_id: String,
    pub route_update_date: Option<String>,
    pub origin_stop: Option<String>,
    pub via_stop: Option<String>,
    pub destination_stop: Option<String>,
    pub row: RowMap,
    pub line: u64,
}

pub fn parse_pattern_jp(file: &RawFile) -> Vec<PatternJpRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            PatternJpRecord {
                jp_pattern_id: get_bare_id(&row_map, "jp_pattern_id")
                    .unwrap_or("")
                    .to_string(),
                route_update_date: get_trimmed_field(&row_map, "route_update_date")
                    .filter(|v| !v.is_empty())
                    .map(str::to_string),
                origin_stop: get_trimmed_field(&row_map, "origin_stop")
                    .filter(|v| !v.is_empty())
                    .map(str::to_string),
                via_stop: get_trimmed_field(&row_map, "via_stop")
                    .filter(|v| !v.is_empty())
                    .map(str::to_string),
                destination_stop: get_trimmed_field(&row_map, "destination_stop")
                    .filter(|v| !v.is_empty())
                    .map(str::to_string),
                row: row_map,
                line: file.line_of(row_idx),
            }
        })
        .collect()
}
