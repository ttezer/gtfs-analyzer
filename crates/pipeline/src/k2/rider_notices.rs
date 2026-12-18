use super::common::{build_row_map, get_raw_field, shared_columns};
use crate::k1_parse::RawFile;

/// `notices.txt`: a rider-facing message. Named "rider notice" because `Notice` is already the
/// validator's own finding type.
#[derive(Debug, Clone)]
pub struct RiderNoticeRecord {
    pub notice_id: String,
}

pub fn parse_rider_notices(file: &RawFile) -> Vec<RiderNoticeRecord> {
    let columns = shared_columns(&file.headers);
    file.rows
        .iter()
        .map(|row| {
            let row_map = build_row_map(&columns, row);
            RiderNoticeRecord {
                notice_id: get_raw_field(&row_map, "notice_id")
                    .unwrap_or("")
                    .to_string(),
            }
        })
        .collect()
}
