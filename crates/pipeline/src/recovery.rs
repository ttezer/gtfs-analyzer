use crate::k2::EntityRecords;
use gtfs_core::Notice;
use std::collections::HashSet;

/// Rules whose finding is only true when the WHOLE file was read: something is undefined, unused
/// or missing, or a figure is out of line with the rest of the feed. When a streamed file breaks
/// off, or a file in the archive cannot be read at all (`ARC_002`), the record that would refute the
/// finding may be in the unread part. A file that is absent from the archive does not count: what it
/// would define is truly missing.
///
/// Measured on 2026-12-24 by cutting the file at 60% in 353 real feed files and listing the
/// findings the sound feed does not have; reference and calendar checks no feed exercised were
/// added from the code. `calendar_dates.txt` decides on which days every service runs, so all
/// checks of activity on a day are listed for it, and for `calendar.txt` in the same way.
/// The other files were measured on 2026-12-25 by putting one invalid byte into each file of 155
/// real feeds; the ID lookups are those of `whitespace_fk::reference_of`. `JPN_006` stays for an
/// unreadable `fare_attributes.txt`: it says that the file has no usable records (see its card).
/// Rules about ONE trip or shape do not belong here: `EntityRecords::mark_file_incomplete` leaves
/// out the trips and shapes that were not read in full, so the others are still judged.
const NEEDS_WHOLE_FILE: &[(&str, &str, &[&str])] = &[
    ("stop_times.txt", "K4", &[
        "NTC_010", "SHP_019", "TRF_014", "TRN_010", "TRN_016", "TRP_017", "XFL_002", "XFL_012",
        "XFL_021",
    ]),
    ("stop_times.txt", "K6", &[
        "DQ_005b", "OPR_001", "OPR_005", "SHP_014", "STP_020", "VAT_001", "VAT_002", "VAT_003",
        "VAT_005", "VAT_006", "VAT_007",
    ]),
    ("trips.txt", "K4", &[
        "ATR_012", "CAL_011", "FRQ_001", "NTC_008", "RTS_012", "STM_001", "TRF_006", "TRF_007",
        "TRN_016",
    ]),
    ("trips.txt", "K5", &["SHP_018"]),
    ("trips.txt", "K6", &[
        "GEO_006", "GEO_007", "OPR_001", "OPR_004", "OPR_005", "OPR_013", "SHP_014", "TRP_013",
        "VAT_001", "VAT_002", "VAT_003", "VAT_006", "VAT_007",
    ]),
    ("shapes.txt", "K4", &["TRP_004"]),
    ("shapes.txt", "K6", &["GEO_009", "SHP_024"]),
    ("calendar_dates.txt", "K4", &[
        "BKR_015", "CAL_018", "CLD_004", "JPN_034", "TFR_002", "TRP_003", "XFL_006",
    ]),
    ("calendar_dates.txt", "K6", &[
        "CAL_007", "CAL_008", "CAL_010", "CAL_012", "CAL_013", "CAL_015", "CAL_017", "CAL_021",
        "CAL_024", "CAL_026", "CLD_007", "DQ_005", "OPR_001", "OPR_003", "OPR_004", "OPR_005",
        "OPR_011", "OPR_012", "OPR_016", "OPR_019", "OPR_020", "OPR_021", "OPR_022", "OPR_023",
        "RTS_016", "TRF_022", "TRF_023", "TRP_022", "TRP_023", "TRP_026", "TRP_036", "VAT_001",
    ]),
    ("calendar.txt", "K4", &[
        "BKR_015", "CAL_018", "CLD_004", "JPN_034", "TFR_002", "TRP_003", "XFL_006",
    ]),
    ("calendar.txt", "K6", &[
        "CAL_007", "CAL_008", "CAL_010", "CAL_012", "CAL_013", "CAL_015", "CAL_017", "CAL_021",
        "CAL_024", "CAL_026", "CLD_007", "DQ_005", "OPR_001", "OPR_003", "OPR_004", "OPR_005",
        "OPR_011", "OPR_012", "OPR_016", "OPR_019", "OPR_020", "OPR_021", "OPR_022", "OPR_023",
        "RTS_016", "TRF_022", "TRF_023", "TRP_022", "TRP_023", "TRP_026", "TRP_036", "VAT_001",
    ]),
    ("agency.txt", "K4", &["ATR_010", "FAR_008", "JPN_003", "RTS_002"]),
    ("stops.txt", "K4", &[
        "FLJ_003", "FLJ_004", "FRL_003", "FRL_004", "FRL_005", "PTH_002", "PTH_003", "SAR_002",
        "STP_009", "TRF_003", "XFL_023",
    ]),
    ("routes.txt", "K4", &[
        "ATR_011", "FLG_002", "FLJ_001", "FLJ_002", "FRL_002", "JPN_015", "NET_003", "TRF_008",
        "TRF_009", "TRP_002",
    ]),
    ("routes.txt", "K6", &["DQ_010", "OPR_005", "OPR_015", "STM_017"]),
    ("feed_info.txt", "K4", &["JPN_007", "XFL_016"]),
    ("translations.txt", "K4", &["JPN_001", "JPN_004", "JPN_008", "JPN_009", "JPN_010"]),
    ("areas.txt", "K4", &["FLG_003", "FLG_004", "SAR_001"]),
    ("booking_rules.txt", "K4", &["BKR_017", "BKR_018"]),
    ("fare_attributes.txt", "K4", &["FRL_001"]),
    ("fare_rules.txt", "K4", &["JPN_006"]),
    ("fare_media.txt", "K4", &["FPD_004"]),
    ("fare_products.txt", "K4", &["FLG_001", "FTR_004"]),
    ("fare_leg_rules.txt", "K4", &["FTR_002", "FTR_003"]),
    ("levels.txt", "K4", &["STP_015"]),
    ("location_groups.txt", "K4", &["XFL_022", "XFL_024"]),
    ("networks.txt", "K4", &["FLG_002", "FLJ_001", "FLJ_002", "NET_002"]),
    ("route_networks.txt", "K4", &["FLG_002", "FLJ_001", "FLJ_002"]),
    ("office_jp.txt", "K4", &["JPN_002"]),
    ("pattern_jp.txt", "K4", &["JPN_018"]),
    ("rider_categories.txt", "K4", &["FPD_005"]),
    ("notices.txt", "K4", &["NTC_004"]),
    ("timeframes.txt", "K4", &["FLG_005", "FLG_006"]),
    ("frequencies.txt", "K6", &["OPR_001", "OPR_005"]),
    ("location_group_stops.txt", "K6", &["STP_020"]),
    ("transfers.txt", "K6", &["VAT_002", "VAT_007"]),
];

/// K4 rules that look IDs up in several files. They ask `fully_read` / `table_fully_read` for every
/// ID and stay silent only about files that were not read, so they are not dropped as a whole. They
/// are still named in `skipped_checks`, because a part of their work was not done.
const JUDGED_PER_FILE: &[(&str, &[&str])] = &[
    ("JPN_019", &[
        "agency.txt", "attributions.txt", "levels.txt", "pathways.txt", "routes.txt",
        "stop_times.txt", "stops.txt", "trips.txt",
    ]),
    ("NTC_006", &["routes.txt", "trip_segments.txt", "trips.txt"]),
    ("TRN_004", TRANSLATED_FILES),
    ("XFL_014", TRANSLATED_FILES),
    ("XFL_015", &["agency.txt", "routes.txt", "trips.txt"]),
];

/// Files whose records a translation can name by `record_id`.
const TRANSLATED_FILES: &[&str] = &[
    "agency.txt", "areas.txt", "attributions.txt", "booking_rules.txt", "calendar.txt",
    "calendar_dates.txt", "fare_attributes.txt", "fare_media.txt", "levels.txt",
    "location_groups.txt", "networks.txt", "notices.txt", "pathways.txt", "rider_categories.txt",
    "routes.txt", "stops.txt", "trips.txt",
];

/// Was the whole file read? A file that is absent from the archive counts as read: it has no records.
pub(crate) fn fully_read(
    records: &EntityRecords,
    availability: &FileAvailability<'_>,
    file: &str,
) -> bool {
    !records.incomplete_files.iter().any(|f| f == file) && !availability.unreadable(file)
}

/// `fully_read` for a `table_name` value. Services are defined by two files together.
pub(crate) fn table_fully_read(
    records: &EntityRecords,
    availability: &FileAvailability<'_>,
    table: &str,
) -> bool {
    if records.incomplete_files.is_empty() && availability.unavailable.is_empty() {
        return true;
    }
    if matches!(table, "calendar" | "calendar_dates") {
        return fully_read(records, availability, "calendar.txt")
            && fully_read(records, availability, "calendar_dates.txt");
    }
    fully_read(records, availability, &format!("{table}.txt"))
}

/// Removes the findings of `stage` that a file read only in part or not at all cannot support, and
/// names the rules in `skipped_checks`. One place for every caller: native, both WASM paths and
/// re-runs.
pub(crate) fn drop_unprovable_findings(
    records: &EntityRecords,
    availability: &FileAvailability<'_>,
    stage: &str,
    notices: &mut Vec<Notice>,
    skipped_checks: &mut Vec<String>,
) {
    let mut dropped: Vec<&str> = NEEDS_WHOLE_FILE
        .iter()
        .filter(|(file, s, _)| *s == stage && !fully_read(records, availability, file))
        .flat_map(|(_, _, rules)| rules.iter().copied())
        .collect();
    dropped.sort_unstable();
    dropped.dedup();
    if !dropped.is_empty() {
        notices.retain(|n| dropped.binary_search(&n.rule_id.as_str()).is_err());
    }
    let judged_in_part = JUDGED_PER_FILE
        .iter()
        .filter(|(_, files)| {
            stage == "K4" && files.iter().any(|file| !fully_read(records, availability, file))
        })
        .map(|(rule, _)| *rule);
    for rule in dropped.into_iter().chain(judged_in_part) {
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

    /// Is the file in the archive although it cannot be read?
    pub fn unreadable(&self, file: &str) -> bool {
        self.present(file) && !self.available(file)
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
    use super::{FileAvailability, JUDGED_PER_FILE, NEEDS_WHOLE_FILE};
    use std::collections::HashSet;

    #[test]
    fn rules_that_need_a_whole_file_exist_and_are_listed_once() {
        for (file, stage, rules) in NEEDS_WHOLE_FILE {
            assert!(rules.windows(2).all(|w| w[0] < w[1]), "{file} {stage}: sorted, no repeats");
            for rule in *rules {
                assert!(gtfs_rules::get_rule(rule).is_some(), "{file} {stage}: {rule}");
                assert!(JUDGED_PER_FILE.iter().all(|(r, _)| r != rule), "{rule}: in one table only");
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
        assert!(availability.unreadable("calendar.txt"));
        assert!(!availability.unreadable("calendar_dates.txt"));

        assert!(!availability.present("calendar_dates.txt"));
        assert!(availability.available("calendar_dates.txt"));
        assert!(!availability.present_and_available("calendar_dates.txt"));
        assert!(!availability.any_present_and_available(&["calendar.txt", "calendar_dates.txt"]));
    }
}
