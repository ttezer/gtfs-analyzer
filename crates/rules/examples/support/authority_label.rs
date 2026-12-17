//! The text a rule card writes in its `| Otorite kaynağı | … |` row: the serde name of the
//! rule's `AuthoritySource` (the same string `gtfs-analyzer rules` prints).
//!
//! Shared by `sync_cards` (writes the row) and the `card_consistency` test (checks it), so the
//! two cannot disagree. The match is exhaustive on purpose: a new variant fails to compile here
//! instead of leaving cards with a value nobody checks.

use gtfs_core::AuthoritySource;

pub fn authority_label(a: AuthoritySource) -> &'static str {
    match a {
        AuthoritySource::GtfsSpec => "GTFS_SPEC",
        AuthoritySource::GtfsBestPractice => "GTFS_BEST_PRACTICE",
        AuthoritySource::MobilitydataParity => "MOBILITYDATA_PARITY",
        AuthoritySource::GoogleTransitInterop => "GOOGLE_TRANSIT_INTEROP",
        AuthoritySource::RegionalProfile => "REGIONAL_PROFILE",
        AuthoritySource::ProjectQuality => "PROJECT_QUALITY",
        AuthoritySource::ProjectAnalytics => "PROJECT_ANALYTICS",
        AuthoritySource::Unknown => "UNKNOWN",
    }
}
