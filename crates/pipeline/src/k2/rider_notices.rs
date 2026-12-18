use super::common::{build_row_map, shared_columns, RowMap};
use crate::k1_parse::RawFile;

pub const NOTICE_FIELDS: &[&str] = &["notice_id", "display_text"];
pub const NOTICE_ASSIGNMENT_FIELDS: &[&str] = &["notice_id", "table_name", "record_id"];
pub const TRIP_SEGMENT_FIELDS: &[&str] = &[
    "trip_segment_id",
    "trip_id",
    "from_stop_sequence",
    "to_stop_sequence",
];

/// One row of `notices.txt`, `notice_assignments.txt` or `trip_segments.txt`. Named "rider
/// notice" because `Notice` is already the validator's own finding type. K4 checks the values
/// (NTC_*); a column absent from the header reads as `None` and belongs to ARC_025.
#[derive(Debug, Clone)]
pub struct RiderNoticeRow {
    pub row: RowMap,
    pub line: u64,
}

impl RiderNoticeRow {
    /// Raw identity value (issue #85: never trimmed); empty when blank or the column is absent.
    pub fn id(&self, field: &str) -> &str {
        self.row
            .get(field)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or("")
    }
}

pub fn parse_rider_notice_rows(file: &RawFile) -> Vec<RiderNoticeRow> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| RiderNoticeRow {
            row: build_row_map(&columns, row),
            line: file.line_of(row_idx),
        })
        .collect()
}
