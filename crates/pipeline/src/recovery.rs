use crate::k2::EntityRecords;
use gtfs_core::Notice;
use std::collections::HashSet;

/// Rules whose finding is only true when the WHOLE file was read: something is undefined, unused
/// or missing, or a figure is out of line with the rest of the feed. When a streamed file breaks
/// off, the record that would refute the finding may be in the unread part.
///
/// Measured on 2026-12-24 by cutting the file at 60% in 353 real feed files and listing the
/// findings the sound feed does not have; reference and calendar checks no feed exercised were
/// added from the code. `calendar_dates.txt` decides on which days every service runs, so all
/// checks of activity on a day are listed for it.
/// Rules about ONE trip or shape do not belong here: `EntityRecords::mark_file_incomplete` leaves
/// out the trips and shapes that were not read in full, so the others are still judged.
const NEEDS_WHOLE_FILE: &[(&str, &str, &[&str])] = &[
    ("stop_times.txt", "K4", &[
        "JPN_019", "NTC_010", "SHP_019", "TRF_014", "TRN_010", "TRN_016", "TRP_017", "XFL_002",
        "XFL_012", "XFL_014", "XFL_021",
    ]),
    ("stop_times.txt", "K6", &[
        "DQ_005b", "OPR_001", "OPR_005", "SHP_014", "STP_020", "VAT_001", "VAT_002", "VAT_003",
        "VAT_005", "VAT_006", "VAT_007",
    ]),
    ("trips.txt", "K4", &[
        "ATR_012", "CAL_011", "FRQ_001", "JPN_019", "NTC_008", "RTS_012", "STM_001", "TRF_006",
        "TRF_007", "TRN_004", "TRN_016", "XFL_014", "XFL_015",
    ]),
    ("trips.txt", "K5", &["SHP_018"]),
    ("trips.txt", "K6", &[
        "GEO_006", "GEO_007", "OPR_001", "OPR_004", "OPR_005", "OPR_013", "SHP_014", "TRP_013",
        "VAT_001", "VAT_002", "VAT_003", "VAT_006", "VAT_007",
    ]),
    ("shapes.txt", "K4", &["TRP_004"]),
    ("shapes.txt", "K6", &["GEO_009", "SHP_024"]),
    ("calendar_dates.txt", "K4", &[
        "BKR_015", "CAL_018", "CLD_004", "JPN_034", "TFR_002", "TRP_003", "XFL_006", "XFL_014",
    ]),
    ("calendar_dates.txt", "K6", &[
        "CAL_007", "CAL_008", "CAL_010", "CAL_012", "CAL_013", "CAL_015", "CAL_017", "CAL_021",
        "CAL_024", "CAL_026", "CLD_007", "DQ_005", "OPR_001", "OPR_003", "OPR_004", "OPR_005",
        "OPR_011", "OPR_012", "OPR_016", "OPR_019", "OPR_020", "OPR_021", "OPR_022", "OPR_023",
        "RTS_016", "TRF_022", "TRF_023", "TRP_022", "TRP_023", "TRP_026", "TRP_036", "VAT_001",
    ]),
];

/// Removes the findings of `stage` that a file read only in part cannot support, and names the
/// rules in `skipped_checks`. One place for every caller: native, both WASM paths and re-runs.
pub(crate) fn drop_unprovable_findings(
    records: &EntityRecords,
    stage: &str,
    notices: &mut Vec<Notice>,
    skipped_checks: &mut Vec<String>,
) {
    let mut dropped: Vec<&str> = NEEDS_WHOLE_FILE
        .iter()
        .filter(|(file, s, _)| *s == stage && records.incomplete_files.iter().any(|f| f == file))
        .flat_map(|(_, _, rules)| rules.iter().copied())
        .collect();
    if dropped.is_empty() {
        return;
    }
    dropped.sort_unstable();
    dropped.dedup();
    notices.retain(|n| dropped.binary_search(&n.rule_id.as_str()).is_err());
    for rule in dropped {
        let name = format!("{stage}::{rule}");
        if !skipped_checks.contains(&name) {
            skipped_checks.push(name);
        }
    }
}

/// Safe recovery contract between K1 file discovery and later stages.
///
/// A missing optional file can safely be processed as empty data. The real pipeline carries
/// K1 files that are unreadable or required but missing as `unavailable`; only downstream
/// rules that truly depend on an unavailable file are stopped.
#[derive(Debug, Clone, Copy)]
pub struct FileAvailability<'a> {
    /// `None` is the compatibility mode used by direct K4/K5/K6 callers and tests:
    /// their in-memory records are the complete input inventory.
    present: Option<&'a HashSet<String>>,
    unavailable: &'a [String],
}

impl<'a> FileAvailability<'a> {
    pub fn complete() -> FileAvailability<'static> {
        FileAvailability {
            present: None,
            unavailable: &[],
        }
    }

    pub fn from_k1(present: &'a HashSet<String>, unavailable: &'a [String]) -> Self {
        Self {
            present: Some(present),
            unavailable,
        }
    }

    /// Is the file readable? A file being absent does not make this false because an optional
    /// file can be processed as empty data.
    pub fn available(&self, file: &str) -> bool {
        !self.unavailable.iter().any(|f| f == file)
    }

    /// Is the file present in the inventory? In `complete()` calls, all synthetic records
    /// are considered present; in the real K1 flow, it uses the files actually seen in the ZIP.
    pub fn present(&self, file: &str) -> bool {
        self.present.is_none_or(|files| files.contains(file))
    }

    /// Is the file both actually present and readable?
    pub fn present_and_available(&self, file: &str) -> bool {
        self.present(file) && self.available(file)
    }

    /// Was this object created from the real K1 file inventory?
    pub fn has_inventory(&self) -> bool {
        self.present.is_some()
    }

    pub fn any(&self, files: &[&str]) -> bool {
        files.iter().any(|file| self.available(file))
    }

    pub fn all(&self, files: &[&str]) -> bool {
        files.iter().all(|file| self.available(file))
    }

    pub fn any_present_and_available(&self, files: &[&str]) -> bool {
        files.iter().any(|file| self.present_and_available(file))
    }

    pub fn all_present_and_available(&self, files: &[&str]) -> bool {
        files.iter().all(|file| self.present_and_available(file))
    }
}

#[cfg(test)]
mod tests {
    use super::{FileAvailability, NEEDS_WHOLE_FILE};
    use std::collections::HashSet;

    #[test]
    fn rules_that_need_a_whole_file_exist_and_are_listed_once() {
        for (file, stage, rules) in NEEDS_WHOLE_FILE {
            assert!(rules.windows(2).all(|w| w[0] < w[1]), "{file} {stage}: sorted, no repeats");
            for rule in *rules {
                assert!(gtfs_rules::get_rule(rule).is_some(), "{file} {stage}: {rule}");
            }
        }
    }

    #[test]
    fn inventory_separates_missing_from_unreadable_files() {
        let present = HashSet::from(["calendar.txt".to_string()]);
        let unavailable = vec!["calendar.txt".to_string()];
        let availability = FileAvailability::from_k1(&present, &unavailable);

        assert!(availability.present("calendar.txt"));
        assert!(!availability.available("calendar.txt"));
        assert!(!availability.present_and_available("calendar.txt"));

        assert!(!availability.present("calendar_dates.txt"));
        assert!(availability.available("calendar_dates.txt"));
        assert!(!availability.present_and_available("calendar_dates.txt"));
        assert!(!availability.any_present_and_available(&["calendar.txt", "calendar_dates.txt"]));
    }
}
