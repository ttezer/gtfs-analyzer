//! "today" for date-relative rules is the current instant in the feed's `agency_timezone`
//! (not the validating machine's local date); a caller-fixed date is used verbatim.

use std::collections::BTreeSet;
use std::io::Write as _;

use gtfs_pipeline::{
    validate_bytes, validate_bytes_with_clock, ValidateResult, ValidationClock, ValidationResult,
    ValidatorConfig,
};
use zip::write::SimpleFileOptions;

// 2026-11-30 20:00:00 UTC → Tokyo 2026-12-01 05:00, Los Angeles 2026-11-30 12:00.
const NOW: i64 = 1_796_068_800;
const FALLBACK: u32 = 20_261_115;

fn feed(tz: &str) -> Vec<u8> {
    let files = [
        ("agency.txt", format!("agency_id,agency_name,agency_url,agency_timezone\nA,Agency,https://example.com,{tz}\n")),
        ("stops.txt", "stop_id,stop_name,stop_lat,stop_lon\nS1,One,35.0,139.0\nS2,Two,35.01,139.01\n".into()),
        ("routes.txt", "route_id,agency_id,route_short_name,route_type\nR,A,1,3\n".into()),
        // Service ends on 2026-11-30: still running in Los Angeles, already over in Tokyo.
        ("calendar.txt", "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nW,1,1,1,1,1,1,1,20261101,20261130\n".into()),
        ("trips.txt", "route_id,service_id,trip_id\nR,W,T1\n".into()),
        ("stop_times.txt", "trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n".into()),
    ];
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in files {
        writer.start_file(name, SimpleFileOptions::default()).unwrap();
        writer.write_all(body.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn ok(result: ValidateResult) -> ValidationResult {
    match result {
        ValidateResult::Ok(r) => r,
        ValidateResult::Fatal(e) => panic!("fatal: {e:?}"),
    }
}

fn now() -> ValidationClock {
    ValidationClock::Now {
        utc_epoch_secs: NOW,
        local_fallback: FALLBACK,
        zone_date: gtfs_pipeline::validation_date::chrono_zone_date,
    }
}

fn rules(r: &ValidationResult) -> BTreeSet<String> {
    r.notices.iter().map(|n| n.rule_id.clone()).collect()
}

#[test]
fn same_instant_gives_feed_local_today() {
    let tokyo = ok(validate_bytes_with_clock(&feed("Asia/Tokyo"), &ValidatorConfig::default(), now(), false));
    let la = ok(validate_bytes_with_clock(&feed("America/Los_Angeles"), &ValidatorConfig::default(), now(), false));
    assert_eq!((tokyo.validation_date, tokyo.validation_timezone.as_deref()), (20261201, Some("Asia/Tokyo")));
    assert_eq!((la.validation_date, la.validation_timezone.as_deref()), (20261130, Some("America/Los_Angeles")));

    // The date difference must reach the date rules, identically to a fixed --today run.
    let fixed = |tz, d| rules(&ok(validate_bytes(&feed(tz), &ValidatorConfig::default(), d)));
    assert_eq!(rules(&tokyo), fixed("Asia/Tokyo", 20261201));
    assert_eq!(rules(&la), fixed("America/Los_Angeles", 20261130));
    let diff: Vec<_> = rules(&tokyo).symmetric_difference(&rules(&la)).cloned().collect();
    eprintln!("tokyo-vs-la rule diff: {diff:?}");
    assert!(!diff.is_empty(), "service ending today vs yesterday must change a date rule");
}

#[test]
fn fixed_date_is_used_verbatim() {
    let r = ok(validate_bytes(&feed("Asia/Tokyo"), &ValidatorConfig::default(), 20260716));
    assert_eq!((r.validation_date, r.validation_timezone), (20260716, None));
}

#[test]
fn invalid_zone_falls_back_to_machine_date() {
    let r = ok(validate_bytes_with_clock(&feed("Not/AZone"), &ValidatorConfig::default(), now(), false));
    assert_eq!((r.validation_date, r.validation_timezone), (FALLBACK, None));
}
