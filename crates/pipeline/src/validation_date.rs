//! Resolves the "today" that date-relative rules (CAL_*, FIN_*, DQ_005, …) are evaluated against.
//!
//! A caller-fixed date (`--today`, `validate_with_today`) is used verbatim. Otherwise "today" is
//! the current instant expressed in the feed's own `agency_timezone`, so the same feed gives the
//! same answer wherever the validator runs (previously the machine's local date was used, which
//! could be a day off for feeds far from the validating machine's zone).

use chrono::{DateTime, Datelike};
use crate::k2::EntityRecords;

/// How the validation date is chosen.
#[derive(Debug, Clone, Copy)]
pub enum ValidationClock {
    /// Caller-supplied YYYYMMDD; used as-is (deterministic output).
    Fixed(u32),
    /// Current instant (Unix seconds, UTC). `local_fallback` (YYYYMMDD, the machine's local date)
    /// is used when the feed has no valid `agency_timezone`. `zone_date` turns the instant into the
    /// YYYYMMDD date in a zone: [`chrono_zone_date`] natively; the WASM build passes one backed by
    /// the host's `Intl` so chrono-tz's transition tables (~0.9 MB per binary) are not linked in.
    Now { utc_epoch_secs: i64, local_fallback: u32, zone_date: ZoneDateFn },
}

/// Converts a Unix instant into the YYYYMMDD calendar date in the given IANA zone.
pub type ZoneDateFn = fn(&str, i64) -> Option<u32>;

/// [`ZoneDateFn`] backed by chrono-tz's bundled tz database (native builds).
pub fn chrono_zone_date(zone: &str, utc_epoch_secs: i64) -> Option<u32> {
    let tz = zone.parse::<chrono_tz::Tz>().ok()?;
    let d = DateTime::from_timestamp(utc_epoch_secs, 0)?.with_timezone(&tz).date_naive();
    Some(d.year() as u32 * 10_000 + d.month() * 100 + d.day())
}

impl From<u32> for ValidationClock {
    fn from(today: u32) -> Self {
        ValidationClock::Fixed(today)
    }
}

/// The resolved date and the zone it was derived in (`None` = fixed or fallback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedDate {
    pub date: u32,
    pub timezone: Option<String>,
}

/// The first `agency_timezone` (in file order) that parses as an IANA zone. With several
/// differing zones AGN_005 already reports the inconsistency; the first one is used.
fn first_valid_zone<'a>(zones: impl IntoIterator<Item = &'a str>) -> Option<chrono_tz::Tz> {
    zones
        .into_iter()
        .find_map(|z| z.trim().parse::<chrono_tz::Tz>().ok())
}

pub fn resolve_validation_date(records: &EntityRecords, clock: ValidationClock) -> ResolvedDate {
    resolve_from_zones(records.agencies.iter().map(|a| a.agency_timezone.as_str()), clock)
}

fn resolve_from_zones<'a>(
    zones: impl IntoIterator<Item = &'a str>,
    clock: ValidationClock,
) -> ResolvedDate {
    match clock {
        ValidationClock::Fixed(date) => ResolvedDate { date, timezone: None },
        ValidationClock::Now { utc_epoch_secs, local_fallback, zone_date } => {
            let resolved = first_valid_zone(zones).and_then(|tz| {
                Some(ResolvedDate {
                    date: zone_date(tz.name(), utc_epoch_secs)?,
                    timezone: Some(tz.name().to_string()),
                })
            });
            resolved.unwrap_or(ResolvedDate { date: local_fallback, timezone: None })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(zones: &[&str], clock: ValidationClock) -> ResolvedDate {
        resolve_from_zones(zones.iter().copied(), clock)
    }

    // 2026-11-30 20:00:00 UTC → Tokyo 2026-12-01 05:00, Los Angeles 2026-11-30 12:00.
    const NOW: i64 = 1_796_068_800;
    const FALLBACK: u32 = 19_990_101;

    fn now() -> ValidationClock {
        ValidationClock::Now { utc_epoch_secs: NOW, local_fallback: FALLBACK, zone_date: chrono_zone_date }
    }

    #[test]
    fn now_uses_feed_timezone_on_both_sides_of_utc() {
        let tokyo = resolve(&["Asia/Tokyo"], now());
        assert_eq!(tokyo, ResolvedDate { date: 20261201, timezone: Some("Asia/Tokyo".into()) });
        let la = resolve(&["America/Los_Angeles"], now());
        assert_eq!(la.date, 20261130);
    }

    #[test]
    fn fixed_date_is_never_rewritten() {
        let r = resolve(&["Asia/Tokyo"], ValidationClock::Fixed(20260716));
        assert_eq!(r, ResolvedDate { date: 20260716, timezone: None });
    }

    #[test]
    fn missing_or_invalid_zone_falls_back_to_machine_date() {
        for zones in [&[][..], &[""][..], &["Mars/Olympus"][..]] {
            let r = resolve(zones, now());
            assert_eq!(r, ResolvedDate { date: FALLBACK, timezone: None });
        }
    }

    #[test]
    fn first_valid_zone_wins() {
        let r = resolve(&["bad", " Asia/Tokyo ", "America/Los_Angeles"], now());
        assert_eq!(r.date, 20261201);
    }
}
