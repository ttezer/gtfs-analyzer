use super::common::{build_row_map, get_bare_id, get_trimmed_field, shared_columns, RowMap};
use crate::k1_parse::RawFile;

/// GTFS-JP `routes_jp.txt` — Japan-specific route information linked to routes.txt.
/// `origin_stop`, `via_stop`, and `destination_stop` are reference text in GTFS-JP;
/// they are not interpreted as stop_id foreign keys.
#[derive(Debug, Clone)]
pub struct RoutesJpRecord {
    pub route_id: String,
    pub route_update_date: Option<String>,
    pub origin_stop: Option<String>,
    pub via_stop: Option<String>,
    pub destination_stop: Option<String>,
    pub row: RowMap,
    pub line: u64,
}

pub fn parse_routes_jp(file: &RawFile) -> Vec<RoutesJpRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            RoutesJpRecord {
                route_id: get_bare_id(&row_map, "route_id")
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
