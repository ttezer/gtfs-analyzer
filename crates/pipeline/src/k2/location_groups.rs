use super::common::{build_row_map, get_raw_field, shared_columns};
use crate::k1_parse::RawFile;

/// GTFS-Flex `location_groups.txt` — named stop-group definition.
#[derive(Debug, Clone)]
pub struct LocationGroupRecord {
    pub location_group_id: String,
    pub line: u64,
}

pub fn parse_location_groups(file: &RawFile) -> Vec<LocationGroupRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            LocationGroupRecord {
                location_group_id: get_raw_field(&row_map, "location_group_id")
                    .unwrap_or("")
                    .to_string(),
                line: file.line_of(row_idx),
            }
        })
        .collect()
}

/// GTFS-Flex `location_group_stops.txt` — group ↔ stop mapping (junction).
#[derive(Debug, Clone)]
pub struct LocationGroupStopRecord {
    pub location_group_id: String,
    pub stop_id: String,
    pub line: u64,
}

pub fn parse_location_group_stops(file: &RawFile) -> Vec<LocationGroupStopRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let row_map = build_row_map(&columns, row);
            LocationGroupStopRecord {
                location_group_id: get_raw_field(&row_map, "location_group_id")
                    .unwrap_or("")
                    .to_string(),
                stop_id: get_raw_field(&row_map, "stop_id").unwrap_or("").to_string(),
                line: file.line_of(row_idx),
            }
        })
        .collect()
}
