use std::io::Write as _;
use zip::write::SimpleFileOptions;

use gtfs_pipeline::{
    k1_parse::parse, validate_bytes, FatalCode, GtfsJpProfile, ValidateResult, ValidatorConfig,
};

// Fixed date for all tests — deterministic analytics output.
const TODAY: u32 = 20_260_515;

// ── Helpers ───────────────────────────────────────────────────────────────────

fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let cur = std::io::Cursor::new(Vec::new());
    let mut zw = zip::ZipWriter::new(cur);
    let opts = SimpleFileOptions::default();
    for (name, data) in files {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(data).unwrap();
    }
    zw.finish().unwrap().into_inner()
}

// The date range (20250101–20271231) contains the test day (20260515, Friday).
// Monday–Friday=1 → SVC1 is active → no service-gap warning is emitted.
static AGENCY: &[u8] =
    b"agency_id,agency_name,agency_url,agency_timezone\n1,Test,http://test.example,UTC\n";
static STOPS: &[u8] =
    b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\n";
static ROUTES: &[u8] = b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\n";
static TRIPS: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\n";
static TRIPS_DANGLING_ROUTE: &[u8] = b"route_id,service_id,trip_id\nR9,SVC1,T1\n";
static STOP_TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
      T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n";
static CALENDAR: &[u8] =
    b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
      SVC1,1,1,1,1,1,0,0,20250101,20271231\n";

fn base_files() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", ROUTES),
        ("trips.txt", TRIPS),
        ("stop_times.txt", STOP_TIMES),
        ("calendar.txt", CALENDAR),
    ]
}

fn run(files: &[(&str, &[u8])]) -> ValidateResult {
    validate_bytes(&make_zip(files), &ValidatorConfig::default(), TODAY)
}

fn run_with_profile(files: &[(&str, &[u8])], profile: GtfsJpProfile) -> ValidateResult {
    let config = ValidatorConfig {
        gtfs_jp_profile: profile,
        ..ValidatorConfig::default()
    };
    validate_bytes(&make_zip(files), &config, TODAY)
}

/// The GTFS-JP list applies ONLY to a detected JP feed: checks made meaningless
/// by Japanese publishing practice must remain visible in feeds from elsewhere.
#[test]
fn gtfs_jp_scoped_disabled_rules_apply_only_to_detected_jp_feeds() {
    let config = ValidatorConfig {
        disabled_rule_ids_gtfs_jp: vec!["DQ_004".to_string()],
        ..ValidatorConfig::default()
    };
    let check = |files: &[(&str, &[u8])], expect_hidden: bool, label: &str| {
        match validate_bytes(&make_zip(files), &config, TODAY) {
            ValidateResult::Ok(vr) => assert_eq!(
                !has(&vr, "DQ_004"), expect_hidden,
                "{label}: DQ_004 gizlenme beklentisi {expect_hidden}"
            ),
            other => panic!("{label}: ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    };

    // Non-JP feed: the rule remains visible.
    check(&base_files(), false, "global feed");

    // `office_jp.txt` activates GTFS-JP detection: the rule is hidden.
    let mut jp = base_files();
    jp.push(("office_jp.txt", b"office_id,office_name\nO1,Test\n"));
    check(&jp, true, "GTFS-JP feed");

    // The general list applies to both feeds (proof of the scope distinction).
    let global = ValidatorConfig {
        disabled_rule_ids: vec!["DQ_004".to_string()],
        ..ValidatorConfig::default()
    };
    match validate_bytes(&make_zip(&base_files()), &global, TODAY) {
        ValidateResult::Ok(vr) => assert!(!has(&vr, "DQ_004"), "genel liste JP dışında da uygulanmalı"),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn disabled_rule_ids_reject_unknown_and_spec_rules() {
    // An unknown/retired ID must not silently disable anything; a Spec rule is
    // evidence for the publication decision and must not be hidden.
    for (rule, variant, jp_scope) in [
        ("DQ_04", "disabled_rule_unknown", false),
        ("BKR_002", "disabled_rule_unknown", false),
        ("BKR_001", "disabled_rule_spec", false),
        // The same gate also applies to the GTFS-JP list.
        ("DQ_04", "disabled_rule_unknown", true),
        ("BKR_001", "disabled_rule_spec", true),
    ] {
        let config = if jp_scope {
            ValidatorConfig { disabled_rule_ids_gtfs_jp: vec![rule.to_string()], ..ValidatorConfig::default() }
        } else {
            ValidatorConfig { disabled_rule_ids: vec![rule.to_string()], ..ValidatorConfig::default() }
        };
        match validate_bytes(&make_zip(&base_files()), &config, TODAY) {
            ValidateResult::Fatal(e) => {
                assert_eq!(e.params.get("variant").map(String::as_str), Some(variant), "{rule}: {e:?}");
            }
            other => panic!("{rule} için Fatal beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn disabled_rule_ids_remove_selected_findings_from_reports() {
    let baseline = run(&base_files());
    let baseline = match baseline {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    for rule in ["DQ_003", "DQ_004", "TRP_021"] {
        assert!(has(&baseline, rule), "varsayılan feed {rule} üretmeli");
    }

    let config = ValidatorConfig {
        disabled_rule_ids: ["DQ_003", "DQ_004", "TRP_021"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        ..ValidatorConfig::default()
    };
    let filtered = validate_bytes(&make_zip(&base_files()), &config, TODAY);
    let filtered = match filtered {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    for rule in ["DQ_003", "DQ_004", "TRP_021"] {
        assert!(!has(&filtered, rule), "devre dışı {rule} raporlanmamalı");
    }
}

#[test]
fn empty_gtfs_jp_file_still_activates_profile_detection() {
    for file in [
        "agency_jp.txt",
        "office_jp.txt",
        "routes_jp.txt",
        "pattern_jp.txt",
    ] {
        let mut files = base_files();
        files.push((file, b"header_only\n"));
        match run(&files) {
            ValidateResult::Ok(vr) => {
                assert!(vr.metrics.is_gtfs_jp, "{file} GTFS-JP rozeti açmalı");
                assert_eq!(
                    vr.metrics.gtfs_jp_profile.as_deref(),
                    Some("auto"),
                    "varsayılan profil kullanıcıya taşınmalı"
                );
                assert!(
                    has(&vr, "JPN_007"),
                    "{file} GTFS-JP profil kurallarını açmalı"
                );
            }
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn selected_gtfs_jp_profile_is_exposed_without_version_inference() {
    let mut files = base_files();
    files.push((
        "pattern_jp.txt",
        b"jp_pattern_id,route_update_date\nP1,20260825\n",
    ));

    match run_with_profile(&files, GtfsJpProfile::V3) {
        ValidateResult::Ok(vr) => {
            assert!(vr.metrics.is_gtfs_jp);
            assert_eq!(vr.metrics.gtfs_jp_profile.as_deref(), Some("v3"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }

    match run(&base_files()) {
        ValidateResult::Ok(vr) => {
            assert!(!vr.metrics.is_gtfs_jp);
            assert_eq!(vr.metrics.gtfs_jp_profile, None);
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }

    for profile in [GtfsJpProfile::V3, GtfsJpProfile::V4] {
        match run_with_profile(&base_files(), profile) {
            ValidateResult::Ok(vr) => {
                assert!(
                    !vr.metrics.is_gtfs_jp,
                    "açık profil tespit rozetini değiştirmemeli"
                );
                assert_eq!(
                    vr.metrics.gtfs_jp_profile.as_deref(),
                    Some(profile.as_str())
                );
                assert!(
                    !vr.notices
                        .iter()
                        .any(|notice| notice.rule_id.starts_with("JPN_")),
                    "JP sinyali olmayan feed açık profil seçilse de JPN bulgusu üretmemeli: {:?}",
                    vr.notices
                        .iter()
                        .filter(|notice| notice.rule_id.starts_with("JPN_"))
                        .collect::<Vec<_>>()
                );
            }
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn agency_language_and_tokyo_timezone_detect_jp_without_optional_jp_files() {
    let mut files = base_files();
    files[0] = (
        "agency.txt",
        b"agency_id,agency_name,agency_url,agency_timezone,agency_lang\n1,Test,http://test.example,Asia/Tokyo,ja\n",
    );

    for profile in [GtfsJpProfile::Auto, GtfsJpProfile::V3, GtfsJpProfile::V4] {
        match run_with_profile(&files, profile) {
            ValidateResult::Ok(vr) => {
                assert!(vr.metrics.is_gtfs_jp, "{profile:?} JP olarak algılanmalı");
                assert!(has(&vr, "JPN_004"), "translations eksikliği raporlanmalı");
                assert!(has(&vr, "JPN_007"), "feed_info eksikliği raporlanmalı");
            }
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn agency_language_alone_does_not_detect_jp() {
    let mut files = base_files();
    files[0] = (
        "agency.txt",
        b"agency_id,agency_name,agency_url,agency_timezone,agency_lang\n1,Test,http://test.example,UTC,ja\n2,Other,http://other.example,Asia/Tokyo,en\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(!vr.metrics.is_gtfs_jp);
            assert!(!vr
                .notices
                .iter()
                .any(|notice| notice.rule_id.starts_with("JPN_")));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn non_japanese_primary_language_prefix_does_not_detect_jp() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,jaa\n",
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(!vr.metrics.is_gtfs_jp);
            assert!(!vr
                .notices
                .iter()
                .any(|notice| notice.rule_id.starts_with("JPN_")));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn v4_location_type_distinguishes_missing_column_blank_and_invalid_value() {
    let agency = b"agency_id,agency_name,agency_url,agency_timezone,agency_lang\n1,Test,http://test.example,Asia/Tokyo,ja\n";
    let feed_info = b"feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date,feed_version\nTest,http://test.example,ja,20250101,20271231,v1\n";
    let cases: [(&[u8], bool, bool, bool); 3] = [
        (b"stop_id,stop_name,stop_lat,stop_lon\nS1,\xE6\x9D\xB1\xE4\xBA\xAC,41.0,29.0\nS2,Stop2,41.1,29.1\n", true, false, true),
        (b"stop_id,stop_name,stop_lat,stop_lon,location_type\nS1,\xE6\x9D\xB1\xE4\xBA\xAC,41.0,29.0,\nS2,Stop2,41.1,29.1,0\n", false, false, true),
        (b"stop_id,stop_name,stop_lat,stop_lon,location_type\nS1,\xE6\x9D\xB1\xE4\xBA\xAC,41.0,29.0,x\nS2,Stop2,41.1,29.1,0\n", false, true, false),
    ];
    for (stops, expect_jpn022, expect_stp008, expect_jpn001) in cases {
        let mut files = base_files();
        files[0] = ("agency.txt", agency);
        files[1] = ("stops.txt", stops);
        files.push(("feed_info.txt", feed_info));
        match run_with_profile(&files, GtfsJpProfile::V4) {
            ValidateResult::Ok(vr) => {
                let location_missing = vr.notices.iter().any(|notice| {
                    notice.rule_id == "JPN_022" && notice.field.as_deref() == Some("location_type")
                });
                assert_eq!(location_missing, expect_jpn022);
                assert_eq!(has(&vr, "STP_008"), expect_stp008);
                assert_eq!(has(&vr, "JPN_001"), expect_jpn001);
            }
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn jp_kana_scope_covers_stations_and_both_route_names_but_skips_latin_sources() {
    let mut files = base_files();
    files[0] = (
        "agency.txt",
        b"agency_id,agency_name,agency_url,agency_timezone,agency_lang\n1,Test,http://test.example,Asia/Tokyo,ja\n",
    );
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon,location_type\nS1,Stop1,41.0,29.0,0\nS2,Stop2,41.1,29.1,0\nST,\xE6\x9D\xB1\xE4\xBA\xAC\xE9\xA7\x85,41.2,29.2,1\n",
    );
    files[2] = (
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_long_name,route_type\nR1,1,\xE6\xB8\x8B\xE8\xB0\xB7,\xE6\xB8\x8B\xE8\xB0\xB7\xE7\xB7\x9A,3\n",
    );
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id,trip_headsign\nR1,SVC1,T1,Airport\n",
    );
    files.push((
        "translations.txt",
        b"table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,\xE3\x83\x86\xE3\x82\xB9\xE3\x83\x88,S1\n",
    ));
    match run_with_profile(&files, GtfsJpProfile::V4) {
        ValidateResult::Ok(vr) => {
            assert!(vr.notices.iter().any(|notice| {
                notice.rule_id == "JPN_001" && notice.entity_id.as_deref() == Some("ST")
            }));
            let route_fields: std::collections::BTreeSet<_> = vr
                .notices
                .iter()
                .filter(|notice| notice.rule_id == "JPN_008")
                .filter_map(|notice| notice.field.as_deref())
                .collect();
            assert_eq!(route_fields, ["route_long_name", "route_short_name"].into());
            assert!(!has(&vr, "JPN_009"));
            assert!(!has(&vr, "JPN_010"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn jpn_021_requires_a_reading_and_accepts_half_width_katakana() {
    for (translations, expected) in [
        (
            b"table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,\xE6\x9D\xB1\xE4\xBA\xAC,S1\n".as_slice(),
            true,
        ),
        (
            b"table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,\xEF\xBE\x84\xEF\xBD\xB3\xEF\xBD\xB7\xEF\xBD\xAE\xEF\xBD\xB3,S1\n".as_slice(),
            false,
        ),
        (
            b"table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,\xE3\x81\xA8\xE3\x81\x86\xE3\x81\x8D\xE3\x82\x87\xE3\x81\x861,S1\n".as_slice(),
            false,
        ),
    ] {
        let mut files = base_files();
        files.push(("translations.txt", translations));
        match run(&files) {
            ValidateResult::Ok(vr) => assert_eq!(has(&vr, "JPN_021"), expected),
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn v3_requires_bus_route_type_and_routes_agency_id() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,ja\n",
    ));
    // Explicit V3 now applies the numeric route_type=3 constant directly; in the
    // two-bus-plus-one-rail fixture, the route_type=2 violation must be reported
    // regardless of the distribution.
    files[2] = (
        "routes.txt",
        b"route_id,route_short_name,route_type\nR1,101,3\nR2,102,3\nR3,103,2\n",
    );
    match run_with_profile(&files, GtfsJpProfile::V3) {
        ValidateResult::Ok(vr) => {
            assert!(vr.notices.iter().any(|notice| notice.rule_id == "JPN_011"
                && notice.file.as_deref() == Some("routes.txt")));
            assert!(
                vr.notices.iter().any(|notice| notice.rule_id == "JPN_027"),
                "açık V3 otobüs profili, otobüs kapsamı içindeki route_type=2 değerini reddetmeli"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn explicit_jp_constants_require_jp_detection() {
    let mut files = base_files();
    files[0] = (
        "agency.txt",
        b"agency_id,agency_name,agency_url,agency_timezone,agency_lang\n1,Test,http://test.example,UTC,en\n",
    );
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,en\n",
    ));
    files.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers\nF1,1.00,USD,0,0\n",
    ));
    match run_with_profile(&files, GtfsJpProfile::V4) {
        ValidateResult::Ok(vr) => {
            for rule in ["JPN_023", "JPN_024", "JPN_025", "JPN_026"] {
                assert!(!has(&vr, rule), "{rule} JP sinyali yokken çalışmamalı");
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
    match run(&files) {
        ValidateResult::Ok(vr) => {
            for rule in ["JPN_023", "JPN_024", "JPN_025", "JPN_026"] {
                assert!(!has(&vr, rule), "{rule} Auto'da sürüm sabiti dayatmamalı");
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn explicit_non_jp_profile_suppresses_jpn_fare_scope_notice() {
    let mut files = base_files();
    files[0] = (
        "agency.txt",
        b"agency_id,agency_name,agency_url,agency_timezone,agency_lang\n1,Test,http://test.example,UTC,en\n",
    );
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,en\n",
    ));
    files.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers,agency_id\nF1,1.00,USD,0,0,1\n",
    ));
    files.push(("fare_rules.txt", b"fare_id,route_id,origin_id\nF1,R1,Z\n"));
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,Stop1,41.0,29.0,0,Z\nS2,Stop2,41.1,29.1,0,\n",
    );

    for profile in [GtfsJpProfile::V3, GtfsJpProfile::V4] {
        match run_with_profile(&files, profile) {
            ValidateResult::Ok(vr) => assert!(
                !vr.notices
                    .iter()
                    .any(|notice| notice.rule_id.starts_with("JPN_")),
                "{profile:?} JP sinyali yokken JPN bulgusu üretmemeli"
            ),
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn v4_free_and_route_specific_fixed_fares_do_not_trigger_jpn_006() {
    let cases: [Vec<(&'static str, &'static [u8])>; 2] = [
        vec![(
            "fare_attributes.txt",
            b"fare_id,price,currency_type,payment_method,transfers\nFREE,0,JPY,0,0\n",
        )],
        vec![
            (
                "routes.txt",
                b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR2,1,102,3\n",
            ),
            (
                "fare_attributes.txt",
                b"fare_id,price,currency_type,payment_method,transfers\nF1,200,JPY,0,0\nF2,300,JPY,0,0\n",
            ),
            (
                "fare_rules.txt",
                b"fare_id,route_id\nF1,R1\nF2,R2\n",
            ),
        ],
    ];

    for additions in cases {
        let mut files = base_files();
        for (name, data) in additions {
            if let Some(existing) = files.iter_mut().find(|(file, _)| *file == name) {
                existing.1 = data;
            } else {
                files.push((name, data));
            }
        }
        match run_with_profile(&files, GtfsJpProfile::V4) {
            ValidateResult::Ok(vr) => assert!(
                !has(&vr, "JPN_006"),
                "ücretsiz veya hatlara eşlenmiş sabit ücret JPN_006 üretmemeli"
            ),
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn fare_origin_destination_coverage_checks_zone_pairs_but_accepts_route_uniform_fares() {
    let mut files = base_files();
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon,zone_id\nS1,Stop1,41.0,29.0,A\nS2,Stop2,41.1,29.1,B\n",
    );
    files.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers\nF1,200,JPY,0,0\n",
    ));
    // Trips run S1(A)→S2(B); A→B is missing when only the reverse direction is priced.
    files.push((
        "fare_rules.txt",
        b"fare_id,route_id,origin_id,destination_id\nF1,R1,B,A\n",
    ));

    let incomplete = run(&files);
    let incomplete = match incomplete {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    assert!(has(&incomplete, "FRL_009"));
    let missing = incomplete
        .notices
        .iter()
        .find(|notice| notice.rule_id == "FRL_009")
        .and_then(|notice| notice.details.as_ref())
        .expect("FRL_009 ayrıntıları olmalı");
    assert_eq!(missing["missing_pairs"], "1");
    assert!(missing["example_pairs"].contains("origin_id=A, destination_id=B"));

    // There is no finding when the only connected pair is priced: the reverse (B→A)
    // and same-zone (A→A, B→B) pairs are not required because no trip can make them.
    let mut served_only = files.clone();
    served_only.pop();
    served_only.push((
        "fare_rules.txt",
        b"fare_id,route_id,origin_id,destination_id\nF1,R1,A,B\n",
    ));
    match run(&served_only) {
        ValidateResult::Ok(vr) => assert!(!has(&vr, "FRL_009"), "yapılamayan çiftler istenmemeli"),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }

    // If alighting at S2 is forbidden (drop_off_type=1), A→B is not passenger-accessible;
    // there is no missing pair even if only B→A is priced.
    let mut no_drop_off = files.clone();
    assert_eq!(no_drop_off[4].0, "stop_times.txt");
    no_drop_off[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,pickup_type,drop_off_type\n\
          T1,08:00:00,08:00:00,S1,1,0,0\nT1,08:10:00,08:10:00,S2,2,0,1\n",
    );
    match run(&no_drop_off) {
        ValidateResult::Ok(vr) => assert!(!has(&vr, "FRL_009"), "inilemeyen durağa çift istenmemeli"),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }

    let mut uniform = files;
    uniform.pop();
    uniform.push((
        "fare_rules.txt",
        b"fare_id,route_id,origin_id,destination_id\nF1,R1,,\n",
    ));
    let uniform = run(&uniform);
    let uniform = match uniform {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    assert!(!has(&uniform, "FRL_009"));
}

/// One fare for every journey is a flat fare. A rule without conditions is doubtful only where
/// another fare or a rule with a condition stands beside it.
#[test]
fn frl_007_accepts_a_single_flat_fare() {
    let reported = |rules: &str| -> Vec<Option<u64>> {
        let rules = format!("fare_id,route_id,origin_id,destination_id,contains_id\n{rules}");
        let mut files = base_files();
        files.push(("fare_attributes.txt", b"fare_id,price,currency_type,payment_method,transfers\nF1,2,EUR,0,0\nF2,3,EUR,0,0\n"));
        files.push(("fare_rules.txt", rules.as_bytes()));
        let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
        result.notices.iter().filter(|n| n.rule_id == "FRL_007").map(|n| n.line).collect()
    };
    assert!(reported("F1,,,,\n").is_empty(), "flat fare");
    assert!(reported("F1,,,,\nF1,,,,\n").is_empty(), "the same flat fare twice");
    assert_eq!(reported("F1,,,,\nF2,,,,\n"), [Some(2), Some(3)], "two fares for every journey");
    assert_eq!(reported("F2,R1,,,\nF1,,,,\n"), [Some(3)], "beside a route fare");
    assert_eq!(reported("F1,,,,\nF1,,,,Z\n"), [Some(2)], "beside a zone rule of the same fare");
}

/// A loop where every stop is a zone of its own: the way round to the first stop is no journey.
#[test]
fn frl_009_does_not_ask_a_fare_back_to_the_same_stop() {
    let missing = |zones: [&str; 3]| -> Option<String> {
        let stops = format!("stop_id,stop_name,stop_lat,stop_lon,zone_id\nS1,A,41.0,29.0,{}\nS2,B,41.1,29.1,{}\nS3,C,41.2,29.2,{}\n", zones[0], zones[1], zones[2]);
        let mut files = base_files();
        files[1] = ("stops.txt", stops.as_bytes());
        files[4] = ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT1,08:20:00,08:20:00,S3,3\nT1,08:30:00,08:30:00,S1,4\n");
        files.push(("fare_attributes.txt", b"fare_id,price,currency_type,payment_method,transfers\nF1,2,EUR,0,0\n"));
        files.push(("fare_rules.txt", b"fare_id,route_id,origin_id,destination_id\nF1,R1,A,B\nF1,R1,A,C\nF1,R1,B,C\nF1,R1,B,A\nF1,R1,C,A\n"));
        let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
        let finding = result.notices.iter().find(|n| n.rule_id == "FRL_009");
        finding.map(|n| n.details.as_ref().unwrap()["example_pairs"].to_string())
    };
    assert_eq!(missing(["A", "B", "C"]), None);
    // S1 and S2 share zone A: a real journey inside the zone.
    assert_eq!(missing(["A", "A", "C"]).as_deref(), Some("route_id=R1, origin_id=A, destination_id=A"));
}

/// A pickup window under a misspelt header is not read, so the time is missing: the finding names the
/// column. The right header needs no time, and no window at all keeps the usual text.
#[test]
fn a_misspelt_pickup_window_column_is_named() {
    let found = |header: &str, first: &str, last: &str| -> Vec<(String, String, bool)> {
        let times = format!("trip_id,arrival_time,departure_time,stop_id,stop_sequence,pickup_booking_rule_id,start_{header},end_{header}\nT1,,,S1,1,B1,{first}\nT1,,,S2,2,B1,{last}\n");
        let mut files = base_files();
        files[4] = ("stop_times.txt", times.as_bytes());
        let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
        let mut found: Vec<_> = result
            .notices
            .iter()
            .filter(|n| n.rule_id == "STM_015" || n.rule_id == "STM_016")
            .map(|n| {
                let variant = n.details.as_ref().unwrap().get("message_variant").map(|v| v.to_string());
                assert_eq!(variant.is_some(), n.remediation.starts_with("Rename the columns"));
                (n.rule_id.to_string(), variant.unwrap_or_default(), n.message.contains("misspelt"))
            })
            .collect();
        found.sort();
        found
    };
    let named = |rule: &str| (rule.to_string(), "misspelt_window".to_string(), true);
    let plain = |rule: &str| (rule.to_string(), String::new(), false);
    let (misspelt, window) = ("pickup_dropoff_window", "08:00:00,09:00:00");
    assert_eq!(found(misspelt, window, window), [named("STM_015"), named("STM_016")]);
    assert_eq!(found(misspelt, "08:00:00,", ",09:00:00"), [named("STM_015"), named("STM_016")]);
    assert_eq!(found(misspelt, window, ","), [named("STM_015"), plain("STM_016")]);
    assert_eq!(found("pickup_drop_off_window", window, window), []);
}

/// Near a pole is 89 to 90 degrees; beyond 90 there is no place, which STP_003 reports alone.
#[test]
fn geo_022_leaves_impossible_latitudes_to_stp_003() {
    let found = |lat: &str| -> (bool, bool) {
        let stops = format!("stop_id,stop_name,stop_lat,stop_lon\nS1,A,{lat},29.0\nS2,B,41.1,29.1\n");
        let mut files = base_files();
        files[1] = ("stops.txt", stops.as_bytes());
        let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
        (has(&result, "GEO_022"), has(&result, "STP_003"))
    };
    assert_eq!(found("89.0"), (false, false));
    assert_eq!(found("-89.5"), (true, false));
    assert_eq!(found("90.0"), (true, false));
    assert_eq!(found("90.5"), (false, true));
    assert_eq!(found("-19403"), (false, true));
}

/// FRL_008 names routes without a fare rule; a rule without a route is for every route. STP_033 asks
/// for a zone only where a rule uses zones.
#[test]
fn fare_scope_rules_follow_the_columns_the_rules_use() {
    let found = |rules: &str| -> (Option<String>, bool) {
        let rules = format!("fare_id,route_id,origin_id,destination_id,contains_id\n{rules}");
        let mut files = base_files();
        files[2] = ("routes.txt", b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR2,1,102,3\n");
        files[3] = ("trips.txt", b"route_id,service_id,trip_id\nR1,SVC1,T1\nR2,SVC1,T2\n");
        files.push(("fare_attributes.txt", b"fare_id,price,currency_type,payment_method,transfers\nF1,2,EUR,0,0\n"));
        files.push(("fare_rules.txt", rules.as_bytes()));
        let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
        let routes = result.notices.iter().find(|n| n.rule_id == "FRL_008").map(|n| n.message.to_string());
        (routes, has(&result, "STP_033"))
    };
    let r2 = Some("fare_rules.txt has no fare rule for these routes: R2.".to_string());
    assert_eq!(found("F1,R1,,,\n"), (r2.clone(), false), "route fares, no zones");
    assert_eq!(found("F1,R1,A,,\n"), (r2.clone(), true));
    assert_eq!(found("F1,R1,,A,\n"), (r2.clone(), true));
    assert_eq!(found("F1,R1,,,A\n"), (r2, true));
    assert_eq!(found("F1,R1,,,\nF1,,A,B,\n"), (None, true), "a zone fare for every route");
    assert_eq!(found("F1,,A,B,\n"), (None, true));
}

/// Every platform is a zone of its own: a loop connects the two platforms of one stop, which is no
/// journey. Another name, a longer way or a zone with a second place keeps the pair.
#[test]
fn frl_009_does_not_ask_a_fare_between_two_platforms_of_one_stop() {
    let missing = |names: [&str; 2], lat: &str, more: &str| -> Option<String> {
        let stops = format!("stop_id,stop_name,stop_lat,stop_lon,zone_id\nS1,{},41.0,29.0,A1\nS2,B,41.1,29.1,B\nS3,{},{lat},29.0,A2\n{more}", names[0], names[1]);
        let mut files = base_files();
        files[1] = ("stops.txt", stops.as_bytes());
        files[4] = ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT1,08:20:00,08:20:00,S3,3\n");
        files.push(("fare_attributes.txt", b"fare_id,price,currency_type,payment_method,transfers\nF1,2,EUR,0,0\n"));
        files.push(("fare_rules.txt", b"fare_id,route_id,origin_id,destination_id\nF1,R1,A1,B\nF1,R1,B,A2\n"));
        let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
        let finding = result.notices.iter().find(|n| n.rule_id == "FRL_009");
        finding.map(|n| n.details.as_ref().unwrap()["example_pairs"].to_string())
    };
    let pair = Some("route_id=R1, origin_id=A1, destination_id=A2".to_string());
    assert_eq!(missing(["A", "A"], "41.0026", ""), None, "289 m");
    assert_eq!(missing(["A", "A"], "41.0028", ""), pair, "311 m");
    assert_eq!(missing(["A", "C"], "41.0001", ""), pair, "another name");
    assert_eq!(missing(["", ""], "41.0001", ""), pair, "no name");
    assert_eq!(missing(["A", "A"], "41.0001", "S4,D,41.0,29.0,A2\n"), pair, "a second place in the zone");
}

/// FRL_009 works out zones and pairs once per stop sequence. The pairs must be those of walking
/// every trip stop by stop: repeated zones, trips of different lengths, closed boardings and a stop
/// without a zone, which leaves its whole route out. Coming back to the same stop is no journey.
#[test]
fn missing_fare_pairs_are_those_of_walking_every_trip() {
    let mut seed = 7u64;
    let mut random = |below: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % below
    };
    let stops = "stop_id,stop_name,stop_lat,stop_lon,zone_id\nS0,P0,41.0,29.0,A\nS1,P1,41.1,29.0,B\n\
                 S2,P2,41.2,29.0,C\nS3,P3,41.3,29.0,A\nS4,P4,41.4,29.0,\n";
    let zones = ["A", "B", "C", "A", ""];
    let (mut left_out, mut found) = (0, 0);
    for round in 0..60 {
        let mut trips = "route_id,service_id,trip_id\n".to_string();
        let mut times =
            "trip_id,arrival_time,departure_time,stop_id,stop_sequence,pickup_type,drop_off_type\n".to_string();
        // Only an unserved pair is priced, so every served pair is missing.
        let mut expected = std::collections::BTreeSet::new();
        let mut has_unzoned_stop = false;
        for trip in 0..1 + random(4) {
            trips += &format!("R1,SVC1,X{trip}\n");
            let mut boarded: Vec<usize> = Vec::new();
            for position in 0..2 + random(5) {
                let stop = if random(40) == 0 { 4 } else { random(4) as usize };
                let (no_pickup, no_drop_off) = (random(5) == 0, random(5) == 0);
                has_unzoned_stop |= stop == 4;
                times += &format!(
                    "X{trip},{h:02}:{position}0:00,{h:02}:{position}0:00,S{stop},{position},{},{}\n",
                    no_pickup as u8,
                    no_drop_off as u8,
                    h = 8 + trip
                );
                if !no_drop_off {
                    let origins = boarded.iter().filter(|&&origin| origin != stop);
                    expected.extend(origins.map(|&origin| (zones[origin], zones[stop])));
                }
                if !no_pickup {
                    boarded.push(stop);
                }
            }
        }
        if has_unzoned_stop {
            expected.clear();
            left_out += 1;
        }
        let mut files: Vec<(&str, &[u8])> = base_files();
        for (name, text) in [("stops.txt", stops), ("trips.txt", &trips), ("stop_times.txt", &times)] {
            files.iter_mut().find(|(file, _)| *file == name).unwrap().1 = text.as_bytes();
        }
        files.push(("fare_attributes.txt", b"fare_id,price,currency_type,payment_method,transfers\nF1,2,EUR,0,0\n"));
        files.push(("fare_rules.txt", b"fare_id,route_id,origin_id,destination_id\nF1,R1,Z,Z\n"));
        let ValidateResult::Ok(result) = run(&files) else { panic!("round {round} was not validated") };
        let finding = result.notices.iter().find(|n| n.rule_id == "FRL_009");
        let missing = finding.and_then(|n| n.observed_value.as_deref()).map_or(0, |v| v.parse().unwrap());
        assert_eq!(missing, expected.len(), "round {round}: {expected:?}\n{times}");
        found += usize::from(missing > 0);
    }
    assert!(left_out > 3 && found > 20, "{left_out} {found}");
}

/// One finding per undefined zone, with its first row and its number of rows.
#[test]
fn undefined_fare_zones_are_reported_once_with_their_rows() {
    let mut files = base_files();
    files.push(("fare_attributes.txt", b"fare_id,price,currency_type,payment_method,transfers\nF1,2,EUR,0,0\n"));
    files.push((
        "fare_rules.txt",
        b"fare_id,route_id,origin_id,destination_id\nF1,R1,Z9,Z5\nF1,R1,Z1,Z9\nF1,R1,Z5,Z1\nF1,R1,Z9,Z7\nF1,R1,Z3,Z9\nF1,R1,Z9,Z3\n",
    ));
    let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
    let mut found: Vec<(u32, String, Option<u64>, String)> = result
        .notices
        .iter()
        .filter(|n| n.rule_id == "FRL_003")
        .map(|n| {
            let number = n.id.rsplit('#').next().unwrap().parse().unwrap();
            let rows = n.details.as_ref().unwrap()["affected_rows"].to_string();
            (number, n.observed_value.clone().unwrap(), n.line, rows)
        })
        .collect();
    found.sort();
    let found: Vec<_> = found.iter().map(|(_, zone, line, rows)| (zone.as_str(), *line, rows.as_str())).collect();
    assert_eq!(found, [("Z9", Some(2), "3"), ("Z1", Some(3), "1"), ("Z5", Some(4), "1"), ("Z3", Some(6), "1")]);
}

#[test]
fn stp_033_is_suppressed_only_for_proven_uniform_fares() {
    // No fare_rules → zone_id has no consumer → no STP_033.
    let no_fares = match run(&base_files()) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    assert!(!has(&no_fares, "STP_033"));

    let mut uniform = base_files();
    uniform.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers\nF1,200,JPY,0,0\n",
    ));
    uniform.push((
        "fare_rules.txt",
        b"fare_id,route_id,origin_id,destination_id\nF1,R1,,\n",
    ));
    let uniform = run(&uniform);
    let uniform = match uniform {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    assert!(!has(&uniform, "STP_033"));

    let mut zone_based = base_files();
    zone_based.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers\nF1,200,JPY,0,0\n",
    ));
    zone_based.push((
        "fare_rules.txt",
        b"fare_id,route_id,origin_id,destination_id\nF1,R1,A,B\n",
    ));
    let zone_based = run(&zone_based);
    let zone_based = match zone_based {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    assert!(has(&zone_based, "STP_033"));
}

#[test]
fn v3_remaining_translation_fields_require_kana_and_japanese_rows() {
    let mut files = base_files();
    files[2] = (
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_type,route_desc\nR1,1,101,3,\xE6\xB8\x8B\xE8\xB0\xB7\xE6\x96\xB9\xE9\x9D\xA2\n",
    );
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id,jp_trip_desc\nR1,SVC1,T1,\xE6\x80\xA5\xE8\xA1\x8C\n",
    );
    files.push((
        "translations.txt",
        b"table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,\xE3\x83\x86\xE3\x82\xB9\xE3\x83\x88,S1\n",
    ));
    match run_with_profile(&files, GtfsJpProfile::V3) {
        ValidateResult::Ok(vr) => {
            for field in ["route_desc", "jp_trip_desc"] {
                let notice = vr
                    .notices
                    .iter()
                    .find(|notice| {
                        notice.rule_id == "JPN_028" && notice.field.as_deref() == Some(field)
                    })
                    .expect("aggregate_both JPN_028 bekleniyordu");
                assert_eq!(
                    notice.details.as_ref().unwrap()["message_variant"],
                    "aggregate_both"
                );
                assert!(!vr.notices.iter().any(|notice| {
                    notice.rule_id == "JPN_030" && notice.field.as_deref() == Some(field)
                }));
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn gtfs_jp_translation_fields_are_not_rejected_by_general_translation_validation() {
    let mut files = base_files();
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id,jp_trip_desc\nR1,SVC1,T1,\xE6\x80\xA5\xE8\xA1\x8C\n",
    );
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\n\xE4\xBA\x8B\xE6\xA5\xAD\xE8\x80\x85,http://test.example,ja\n",
    ));
    files.push((
        "translations.txt",
        b"table_name,field_name,language,translation,record_id\ntrips,jp_trip_desc,ja-Hrkt,\xE3\x81\x8D\xE3\x82\x85\xE3\x81\x86\xE3\x81\x93\xE3\x81\x86,T1\nfeed_info,feed_publisher_url,ja,http://ja.example,\n",
    ));

    match run_with_profile(&files, GtfsJpProfile::V3) {
        ValidateResult::Ok(vr) => assert!(
            !has(&vr, "TRN_002"),
            "GTFS-JP jp_trip_desc ve feed_publisher_url çeviri hedefleri geçerli olmalı"
        ),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn v4_stop_times_kana_matching_uses_trip_and_stop_sequence() {
    let mut files = base_files();
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\nT1,08:00:00,08:00:00,S1,1,\xE6\x9D\xB1\xE4\xBA\xAC\nT2,09:00:00,09:00:00,S1,1,\xE6\x9D\xB1\xE4\xBA\xAC\n",
    );
    files.push((
        "translations.txt",
        b"table_name,field_name,language,translation,record_id,record_sub_id\nstop_times,stop_headsign,ja-Hrkt,\xE3\x81\xA8\xE3\x81\x86\xE3\x81\x8D\xE3\x82\x87\xE3\x81\x86,T1,1\n",
    ));
    match run_with_profile(&files, GtfsJpProfile::V4) {
        ValidateResult::Ok(vr) => {
            let findings: Vec<_> = vr
                .notices
                .iter()
                .filter(|notice| notice.rule_id == "JPN_029")
                .collect();
            assert_eq!(findings.len(), 1);
            let details = findings[0].details.as_ref().unwrap();
            assert_eq!(details["affected_records"], "1");
            assert!(details["example_record_ids"].contains("trip_id=T2,stop_sequence=1"));
            assert!(!details["example_record_ids"].contains("trip_id=T1,"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn v4_required_field_findings_survive_feed_pipeline_dedup() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,ja\n",
    ));

    match run_with_profile(&files, GtfsJpProfile::V4) {
        ValidateResult::Ok(vr) => {
            let fields: std::collections::BTreeSet<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "JPN_022")
                .filter_map(|n| n.field.as_deref())
                .collect();
            assert_eq!(
                fields.len(),
                5,
                "JPN_022 alan bazında beş bulguya ayrılmalı: {fields:?}"
            );
            assert!(fields.contains("agency_lang"));
            assert!(fields.contains("location_type"));
            assert!(fields.contains("feed_start_date"));
            assert!(fields.contains("feed_end_date"));
            assert!(fields.contains("feed_version"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn v4_rejects_none_record_sub_id_in_general_and_jp_rules() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,ja\n",
    ));
    files.push((
        "translations.txt",
        b"table_name,field_name,language,translation,record_id,record_sub_id\n\
          stops,stop_name,ja-Hrkt,\xE3\x81\xA8\xE3\x81\x86\xE3\x81\x8D\xE3\x82\x87\xE3\x81\x86,S1,NONE\n",
    ));

    match run_with_profile(&files, GtfsJpProfile::V4) {
        ValidateResult::Ok(vr) => {
            assert!(vr.notices.iter().any(|n| n.rule_id == "TRN_014"));
            assert!(vr.notices.iter().any(|n| n.rule_id == "JPN_019"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }

    match run_with_profile(&files, GtfsJpProfile::Auto) {
        ValidateResult::Ok(vr) => {
            assert!(!vr.notices.iter().any(|n| n.rule_id == "TRN_014"));
            assert!(!vr.notices.iter().any(|n| n.rule_id == "JPN_019"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

const LEGACY_TRANSLATIONS: &[u8] =
    b"trans_id,lang,translation\n1,EN,Example\n2,HE,\xD7\x93\xD7\x95\xD7\x92\xD7\x9E\xD7\x94\n";

const MODERN_TRANSLATIONS: &[u8] = b"table_name,field_name,language,translation,record_id\n\
      stops,stop_name,tr,Durak,S1\n\
      stops,stop_name,tr,\xC4\xB0stasyon,S1\n";

#[test]
fn legacy_translation_headers_keep_structural_findings_without_row_cascade() {
    let mut files = base_files();
    files.push(("translations.txt", LEGACY_TRANSLATIONS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            for field in ["table_name", "field_name", "language"] {
                assert!(
                    vr.notices.iter().any(|n| {
                        n.rule_id == "ARC_025"
                            && n.file.as_deref() == Some("translations.txt")
                            && n.field.as_deref() == Some(field)
                    }),
                    "ARC_025/{field} korunmalı"
                );
            }
            for field in ["trans_id", "lang"] {
                assert!(
                    vr.notices.iter().any(|n| {
                        n.rule_id == "ARC_017"
                            && n.file.as_deref() == Some("translations.txt")
                            && n.field.as_deref() == Some(field)
                    }),
                    "ARC_017/{field} korunmalı"
                );
            }
            for rule in ["TRN_001", "TRN_002", "TRN_003", "TRN_006", "TRN_011"] {
                assert!(
                    !vr.notices.iter().any(|n| n.rule_id == rule),
                    "legacy header nedeniyle {rule} cascade üretmemeli"
                );
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn modern_translation_headers_keep_translation_conflict_validation() {
    let mut files = base_files();
    files.push(("translations.txt", MODERN_TRANSLATIONS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| {
                    n.rule_id == "ARC_025" && n.file.as_deref() == Some("translations.txt")
                }),
                "modern translations schema should not have missing-header findings"
            );
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "TRN_006"),
                "modern translations should retain TRN_006 conflict validation"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn location_groups_translation_uses_catalogue_table_and_field() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,ja\n",
    ));
    files.push((
        "location_groups.txt",
        b"location_group_id,location_group_name\nC1,Mokutekichi\nC2,Teiryujo\n",
    ));
    files.push((
        "translations.txt",
        b"table_name,field_name,language,translation,record_id\n\
          location_groups,location_group_name,en,Mokutekichi,C1\n\
          location_groups,location_group_name,en,Teiryujo,C2\n",
    ));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            for rule in ["TRN_001", "TRN_002", "TRN_011"] {
                assert!(
                    !has(&vr, rule),
                    "location_groups/location_group_name çevirisi {rule} üretmemeli"
                );
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn location_groups_translation_record_id_must_exist() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,ja\n",
    ));
    files.push((
        "location_groups.txt",
        b"location_group_id,location_group_name\nC1,Mokutekichi\n",
    ));
    files.push((
        "translations.txt",
        b"table_name,field_name,language,translation,record_id\n\
          location_groups,location_group_name,en,Destination,C1\n\
          location_groups,location_group_name,en,Ghost,C9\n",
    ));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let trn004: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "TRN_004")
                .map(|n| n.entity_id.as_deref())
                .collect();
            assert_eq!(trn004, [Some("C9")], "yalnız var olmayan C9 raporlanmalı");
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// Rider notices (MobilityData/gtfs pull request 638): the three files are official, and
/// `notices` is a translatable table whose `record_id` is `notices.notice_id`.
fn rider_notice_files(translations: &'static [u8]) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,en\n",
    ));
    files.push((
        "notices.txt",
        b"notice_id,display_text\nN1,Bike reservation recommended\n",
    ));
    files.push((
        "notice_assignments.txt",
        b"notice_id,table_name,record_id\nN1,trip_segments,G1\n",
    ));
    files.push((
        "trip_segments.txt",
        b"trip_segment_id,trip_id,from_stop_sequence,to_stop_sequence\nG1,T1,1,2\n",
    ));
    files.push(("translations.txt", translations));
    files
}

#[test]
fn rider_notices_are_known_files_and_a_translatable_table() {
    let files = rider_notice_files(
        b"table_name,field_name,language,translation,record_id\n\
          notices,display_text,de,Fahrradreservierung empfohlen,N1\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => {
            for rule in ["ARC_007", "ARC_017", "ARC_025", "TRN_001", "TRN_002", "TRN_004", "TRN_011"] {
                assert!(!has(&vr, rule), "geçerli notices feed'i {rule} üretmemeli");
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn rider_notice_translation_errors_are_still_reported() {
    let files = rider_notice_files(
        b"table_name,field_name,language,translation,record_id\n\
          notices,display_text,de,Text,N1\n\
          notices,display_text,de,Ghost,N9\n\
          notice,display_text,de,Text,N1\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(has(&vr, "TRN_001"), "bilinmeyen 'notice' tablosu raporlanmalı");
            let trn004: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "TRN_004")
                .map(|n| n.entity_id.as_deref())
                .collect();
            assert_eq!(trn004, [Some("N9")], "yalnız var olmayan N9 raporlanmalı");
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn rider_notice_files_report_missing_required_columns() {
    for (name, body, missing) in [
        ("notices.txt", &b"notice_id\nN1\n"[..], "display_text"),
        ("notice_assignments.txt", &b"notice_id,table_name\nN1,trips\n"[..], "record_id"),
        (
            "trip_segments.txt",
            &b"trip_segment_id,trip_id,from_stop_sequence\nG1,T1,1\n"[..],
            "to_stop_sequence",
        ),
    ] {
        let mut files = base_files();
        files.push((name, body));
        match run(&files) {
            ValidateResult::Ok(vr) => assert!(
                vr.notices.iter().any(|n| n.rule_id == "ARC_025"
                    && n.file.as_deref() == Some(name)
                    && n.field.as_deref() == Some(missing)),
                "{name}: eksik {missing} sütunu ARC_025 üretmeli"
            ),
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

/// The base feed (trip T1 with stop_sequence 1 and 2) with the three rider-notice files; returns
/// the NTC_* and DQ_021 findings on them as (rule, line, field).
fn rider_notice_findings(
    notices: &[u8],
    assignments: &[u8],
    segments: &[u8],
) -> Vec<(String, u64, String)> {
    let mut files = base_files();
    files.push(("notices.txt", notices));
    files.push(("notice_assignments.txt", assignments));
    files.push(("trip_segments.txt", segments));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let mut found: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| {
                    n.rule_id.starts_with("NTC_")
                        || (n.rule_id == "DQ_021" && n.file.as_deref() == Some("notice_assignments.txt"))
                })
                .map(|n| (n.rule_id.clone(), n.line.unwrap_or(0), n.field.clone().unwrap_or_default()))
                .collect();
            found.sort();
            found
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

const NOTICES_OK: &[u8] = b"notice_id,display_text\nN1,Bikes allowed\n";
const ASSIGNMENTS_OK: &[u8] =
    b"notice_id,table_name,record_id\nN1,routes,R1\nN1,trips,T1\nN1,trip_segments,G1\n";
const SEGMENTS_OK: &[u8] = b"trip_segment_id,trip_id,from_stop_sequence,to_stop_sequence\n\
    G1,T1,1,2\nG2,T1,2,2\n";

fn expect_findings(found: Vec<(String, u64, String)>, want: &[(&str, u64, &str)]) {
    let found: Vec<_> = found.iter().map(|(r, l, f)| (r.as_str(), *l, f.as_str())).collect();
    assert_eq!(found, want);
}

#[test]
fn rider_notices_valid_feed_has_no_findings() {
    expect_findings(rider_notice_findings(NOTICES_OK, ASSIGNMENTS_OK, SEGMENTS_OK), &[]);
}

#[test]
fn rider_notices_rows_are_checked() {
    let at_limit = "é".repeat(250);
    let below = "é".repeat(249);
    let notices = format!(
        "notice_id,display_text\nN1,A\nN1,B\n,C\nN4,\nN5,{at_limit}\nN6,{below}\n"
    );
    expect_findings(
        rider_notice_findings(notices.as_bytes(), ASSIGNMENTS_OK, SEGMENTS_OK),
        &[
            ("NTC_001", 3, "notice_id"),
            ("NTC_001", 4, "notice_id"),
            ("NTC_002", 5, "display_text"),
            ("NTC_012", 6, "display_text"),
        ],
    );
}

#[test]
fn notice_assignments_rows_are_checked() {
    let found = rider_notice_findings(
        NOTICES_OK,
        b"notice_id,table_name,record_id\nNOPE,trips,T1\n,trips,T1\nN1,stops,S1\nN1,,T1\n\
          N1,routes,NOPE\nN1,trips,NOPE\nN1,trip_segments,NOPE\nN1,trips,\nN1,trips,T1\nN1,trips,T1\n",
        SEGMENTS_OK,
    );
    expect_findings(
        found,
        &[
            ("DQ_021", 0, ""),
            ("NTC_004", 2, "notice_id"),
            ("NTC_004", 3, "notice_id"),
            ("NTC_005", 4, "table_name"),
            ("NTC_005", 5, "table_name"),
            ("NTC_006", 6, "record_id"),
            ("NTC_006", 7, "record_id"),
            ("NTC_006", 8, "record_id"),
            ("NTC_006", 9, "record_id"),
        ],
    );
}

#[test]
fn trip_segments_rows_are_checked() {
    let found = rider_notice_findings(
        NOTICES_OK,
        b"notice_id,table_name,record_id\nN1,trips,T1\n",
        b"trip_segment_id,trip_id,from_stop_sequence,to_stop_sequence\n\
          G1,T1,1,2\nG1,T1,1,1\n,T1,1,2\nG4,NOPE,1,9\nG5,,1,2\nG6,T1,,-1\nG7,T1,1,9\nG8,T1,2,1\nG9,T1,8,9\n",
    );
    let both = "from_stop_sequence|to_stop_sequence";
    expect_findings(
        found,
        &[
            ("NTC_007", 3, "trip_segment_id"),
            ("NTC_007", 4, "trip_segment_id"),
            ("NTC_008", 5, "trip_id"),
            ("NTC_008", 6, "trip_id"),
            ("NTC_009", 7, "from_stop_sequence"),
            ("NTC_009", 7, "to_stop_sequence"),
            ("NTC_010", 8, "to_stop_sequence"),
            ("NTC_010", 10, "from_stop_sequence"),
            ("NTC_010", 10, "to_stop_sequence"),
            ("NTC_011", 9, both),
        ],
    );
}

/// Sequences need not be consecutive and 0 is valid; a sequence is looked up in its own trip only.
#[test]
fn trip_segments_use_the_sequences_of_their_own_trip() {
    let found = |segments: &[u8], assignments: &[u8]| {
        let mut files = base_files();
        files[3] = ("trips.txt", b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\n");
        files[4] = (
            "stop_times.txt",
            b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
              T1,08:00:00,08:00:00,S1,0\nT1,08:10:00,08:10:00,S2,10\n\
              T2,09:00:00,09:00:00,S1,7\nT2,09:10:00,09:10:00,S2,20\n",
        );
        files.push(("notices.txt", NOTICES_OK));
        files.push(("notice_assignments.txt", assignments));
        files.push(("trip_segments.txt", segments));
        match run(&files) {
            ValidateResult::Ok(vr) => vr
                .notices
                .iter()
                .filter(|n| n.rule_id.starts_with("NTC_"))
                .map(|n| (n.rule_id.clone(), n.line.unwrap_or(0), n.field.clone().unwrap_or_default()))
                .collect::<Vec<_>>(),
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    };
    let trip: &[u8] = b"notice_id,table_name,record_id\nN1,trips,T1\n";
    expect_findings(
        found(
            b"trip_segment_id,trip_id,from_stop_sequence,to_stop_sequence\n\
              G1,T1,0,0\nG2,T1,0,10\nG3,T2,7,20\nG4,T1,0,20\n",
            trip,
        ),
        &[("NTC_010", 5, "to_stop_sequence")],
    );
    expect_findings(
        found(SEGMENTS_HEADER, b"notice_id,table_name,record_id\nN1,routes.txt,R1\n"),
        &[("NTC_005", 2, "table_name")],
    );
}

const SEGMENTS_HEADER: &[u8] = b"trip_segment_id,trip_id,from_stop_sequence,to_stop_sequence\n";

/// A column absent from the header is ARC_025's finding alone, also for rows that refer to it.
#[test]
fn rider_notice_rules_leave_missing_columns_to_arc025() {
    let found = rider_notice_findings(
        b"display_text\nBikes allowed\n",
        b"notice_id,table_name,record_id\nN1,trip_segments,G1\n",
        b"trip_id,from_stop_sequence\nT1,1\n",
    );
    expect_findings(found, &[]);
}

#[test]
fn ntc003_depends_on_file_presence_not_rows() {
    let header: &[u8] = b"notice_id,display_text\n";
    for (notices, assignments, want) in [
        (Some(NOTICES_OK), None, true),
        (Some(header), None, true),
        (Some(header), Some(&b"notice_id,table_name,record_id\n"[..]), false),
        (None, None, false),
    ] {
        let mut files = base_files();
        files.extend(notices.map(|body| ("notices.txt", body)));
        files.extend(assignments.map(|body| ("notice_assignments.txt", body)));
        match run(&files) {
            ValidateResult::Ok(vr) => assert_eq!(has(&vr, "NTC_003"), want),
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn gtfs_jp_kana_profile_keeps_profile_and_general_translation_findings_distinct() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,ja\n",
    ));
    files.push((
        "translations.txt",
        b"table_name,field_name,language,translation,record_id\n\
          stops,stop_name,ja-Hrkt,\xE3\x81\xA8\xE3\x81\x86\xE3\x81\x8D\xE3\x82\x87\xE3\x81\x86,S1\n\
          stops,stop_name,ja-Hrkt,Tokyo,S1\n\
          stops,stop_name,ja-Hrkt,,S2\n",
    ));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            // The contradiction plus Latin content at S1 can trigger two JPN_021 predicates;
            // because JPN_021 is Entity-scoped, K7 keeps one representative per record_id.
            assert_eq!(
                vr.notices.iter().filter(|n| n.rule_id == "JPN_021").count(),
                2,
                "JPN_021 S1 ve S2 için birer final bulgu üretmeli"
            );
            // The profile rule does not replace the general GTFS translations rules:
            // TRN_006 (contradiction) and TRN_008 (empty translation) remain in the same feed.
            assert!(vr.notices.iter().any(|n| n.rule_id == "TRN_006"));
            assert!(vr.notices.iter().any(|n| n.rule_id == "TRN_008"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

// ── issue #108: RTS_022 must not miss a one-character exact match ─────────────

fn rts022_route_name_feed(routes: &'static [u8]) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    files[2] = ("routes.txt", routes);
    files
}

#[test]
fn rts022_flags_one_character_equality_once() {
    static ROUTES: &[u8] = b"route_id,agency_id,route_short_name,route_long_name,route_type\n\
          R1,1,A,A,3\n";

    match run(&rts022_route_name_feed(ROUTES)) {
        ValidateResult::Ok(vr) => assert_eq!(
            vr.notices.iter().filter(|n| n.rule_id == "RTS_022").count(),
            1,
            "short=long tek karakter olsa da tam eşitlikte tek RTS_022 olmalı"
        ),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn rts022_preserves_one_character_containment_guard() {
    static ROUTES: &[u8] = b"route_id,agency_id,route_short_name,route_long_name,route_type\n\
          R1,1,5,Route 5A,3\n";

    match run(&rts022_route_name_feed(ROUTES)) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| n.rule_id == "RTS_022"),
            "eşit olmayan tek karakterli substring RTS_022 üretmemeli"
        ),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn rts022_flags_one_character_prefix_like_mobilitydata() {
    // A one-character short name that opens the long name, followed by a space, '-', '(' or
    // ')', is a repetition (mdb-1039 "1 - Benidorm Intermodal", mdb-2149 "P - Pink Route").
    // The same letter inside the name, or glued to the next word, is not.
    for (routes, expected, label) in [
        (&b"route_id,agency_id,route_short_name,route_long_name,route_type\nR1,1,1,1 - Benidorm Intermodal,3\n"[..], true, "1 - "),
        (&b"route_id,agency_id,route_short_name,route_long_name,route_type\nR1,1,P,P (Pink Route),3\n"[..], true, "P ("),
        (&b"route_id,agency_id,route_short_name,route_long_name,route_type\nR1,1,4,4-Wilsonville Rd,3\n"[..], true, "4-"),
        (&b"route_id,agency_id,route_short_name,route_long_name,route_type\nR1,1,A,Bus to a park,3\n"[..], false, "inside"),
        (&b"route_id,agency_id,route_short_name,route_long_name,route_type\nR1,1,A,Airport Express,3\n"[..], false, "glued"),
    ] {
        let routes: &'static [u8] = Box::leak(routes.to_vec().into_boxed_slice());
        match run(&rts022_route_name_feed(routes)) {
            ValidateResult::Ok(vr) => assert_eq!(
                vr.notices.iter().any(|n| n.rule_id == "RTS_022"),
                expected,
                "{label}"
            ),
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    }
}

#[test]
fn rts022_keeps_multicharacter_containment() {
    static ROUTES: &[u8] = b"route_id,agency_id,route_short_name,route_long_name,route_type\n\
          R1,1,5A,5A Hatt\xC4\xB1,3\n";

    match run(&rts022_route_name_feed(ROUTES)) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices.iter().any(|n| n.rule_id == "RTS_022"),
            "çok karakterli containment RTS_022 üretmeye devam etmeli"
        ),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

// ── Test 1: Bozuk bayt → Fatal(ZipUnreadable) ─────────────────────────────────
// ARC_001 path: the pipeline stops at the first step; no rule runs.

#[test]
fn arc001_corrupt_zip_returns_fatal_zip_unreadable() {
    let result = validate_bytes(b"not a zip", &ValidatorConfig::default(), TODAY);
    match result {
        ValidateResult::Fatal(e) => assert_eq!(
            e.code,
            FatalCode::ZipUnreadable,
            "Beklenen ZipUnreadable, alınan: {:?}",
            e.code,
        ),
        _ => panic!("Fatal(ZipUnreadable) beklendi"),
    }
}

/// A wrong checksum ends validation and the message names the file. K1 finds it here; in a streamed
/// file longer than K1's sample K2 finds it, see
/// `stop_times_unreadable_in_k2_does_not_look_like_trips_without_times`.
#[test]
fn arc001_a_damaged_entry_is_fatal_in_every_file() {
    for name in ["trips.txt", "stop_times.txt"] {
        let mut zip = make_zip(&base_files());
        assert!(matches!(
            validate_bytes(&zip, &ValidatorConfig::default(), TODAY),
            ValidateResult::Ok(_)
        ));
        // The checksum is in the local header (14 bytes in) and in the central directory (16).
        for (signature, crc, name_at) in [(b"PK\x03\x04", 14, 30), (b"PK\x01\x02", 16, 46)] {
            let at = (0..zip.len() - 4)
                .find(|&i| &zip[i..i + 4] == signature && zip[i + name_at..].starts_with(name.as_bytes()))
                .unwrap();
            zip[at + crc] ^= 1;
        }
        match validate_bytes(&zip, &ValidatorConfig::default(), TODAY) {
            ValidateResult::Fatal(e) => {
                assert_eq!(e.code, FatalCode::ZipUnreadable);
                assert_eq!(
                    e.message,
                    format!(
                        "'{name}' could not be read because the ZIP file is damaged. Create the ZIP \
                         again or download it again. Detail: invalid ZIP entry: entry CRC32 mismatch"
                    )
                );
            }
            _ => panic!("{name}: a damaged entry must be fatal"),
        }
    }
}

// ── Test 1b: Required file missing → PARTIAL + ARC_004 ───────────────────────
// The ZIP remains readable, so independent findings are preserved; only rules
// genuinely dependent on the missing file do not run.

#[test]
fn arc004_missing_required_file_returns_partial_report() {
    let files: Vec<(&str, &[u8])> = base_files()
        .into_iter()
        .filter(|(name, _)| *name != "routes.txt")
        .collect();
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert_eq!(vr.status, gtfs_core::ValidationStatus::Partial);
            let partial = vr.partial.expect("partial kapsamı raporlanmalı");
            assert!(partial
                .unavailable_files
                .contains(&"routes.txt".to_string()));
            assert!(!partial.skipped_stages.contains(&"K4-cross-ref".to_string()));
            assert!(partial.skipped_checks.contains(&"K4::routes".to_string()));
            assert!(partial
                .skipped_checks
                .contains(&"K6::route_headway".to_string()));
            assert!(vr.notices.iter().any(
                |n| n.rule_id == "ARC_004" && n.observed_value.as_deref() == Some("routes.txt")
            ));
        }
        other => panic!("Partial Ok bekleniyor, gelen: {other:?}"),
    }
}

#[test]
fn malformed_optional_file_is_skipped_with_partial_report() {
    // feed_info.txt is optional; malformed UTF-8 must not become a typed record,
    // but the readable feed's independent K1/K2 scope must be preserved.
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_lang\nTest,\xFF\n",
    ));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert_eq!(vr.status, gtfs_core::ValidationStatus::Partial);
            let partial = vr.partial.expect("partial kapsamı raporlanmalı");
            assert!(partial
                .unavailable_files
                .contains(&"feed_info.txt".to_string()));
            assert!(!partial.skipped_stages.contains(&"K4-cross-ref".to_string()));
            assert!(partial
                .skipped_checks
                .contains(&"K4::translations".to_string()));
            assert!(partial.skipped_checks.contains(&"K6::FIN_019".to_string()));
            assert!(vr
                .notices
                .iter()
                .any(|n| n.rule_id == "ARC_002" && n.file.as_deref() == Some("feed_info.txt")));
            assert!(vr
                .notices
                .iter()
                .any(|n| n.rule_id == "ARC_003" && n.file.as_deref() == Some("feed_info.txt")));
            assert!(vr.notices.iter().all(|notice| {
                !matches!(
                    notice.rule_id.as_str(),
                    "FIN_010"
                        | "FIN_016"
                        | "FIN_017"
                        | "FIN_018"
                        | "FIN_019"
                        | "FIN_020"
                        | "CAL_020"
                )
            }));
        }
        other => panic!("Partial Ok bekleniyor, gelen: {other:?}"),
    }
}

#[test]
fn malformed_calendar_does_not_produce_dq_005() {
    let mut files = base_files();
    files[5] = ("calendar.txt", b"service_id,monday,\xFF\n");

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert_eq!(vr.status, gtfs_core::ValidationStatus::Partial);
            assert!(vr.notices.iter().all(|notice| notice.rule_id != "DQ_005"));
            let partial = vr.partial.expect("bozuk calendar PARTIAL üretmeli");
            assert!(partial
                .unavailable_files
                .contains(&"calendar.txt".to_string()));
            assert!(partial.skipped_checks.contains(&"K6::DQ_005".to_string()));
        }
        other => panic!("Partial Ok bekleniyor, gelen: {other:?}"),
    }
}

#[test]
fn malformed_stop_times_does_not_produce_empty_stop_time_findings() {
    let mut files = base_files();
    files[4] = ("stop_times.txt", b"trip_id,arrival_time,\xFF\n");

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert_eq!(vr.status, gtfs_core::ValidationStatus::Partial);
            assert!(vr
                .notices
                .iter()
                .all(|notice| !matches!(notice.rule_id.as_str(), "DQ_009" | "DQ_005b")));
            let partial = vr.partial.expect("bozuk stop_times PARTIAL üretmeli");
            assert!(partial
                .unavailable_files
                .contains(&"stop_times.txt".to_string()));
            assert!(partial.skipped_checks.contains(&"K6::DQ_009".to_string()));
            assert!(partial
                .skipped_checks
                .contains(&"K6::remaining_analytics".to_string()));
            // Its two shape tasks have the same condition and are not listed on their own.
            assert!(!partial.skipped_checks.iter().any(|name| name.starts_with("K6::shape_")));
        }
        other => panic!("Partial Ok bekleniyor, gelen: {other:?}"),
    }
}

/// K1 reads only the start of a large streamed file, so damage can surface first in K2. A small
/// feed reproduces that: K1 reads the sound archive, K2 a copy whose stop_times data is damaged.
#[test]
fn stop_times_unreadable_in_k2_does_not_look_like_trips_without_times() {
    use gtfs_pipeline::{
        analyze_k6_with_files, build_derived_with_files, build_entity_map,
        check_cross_ref_with_files, validate_k2_with_stream_limit, FileAvailability,
    };
    const FALSE_CLAIMS: [&str; 5] = ["XFL_002", "XFL_012", "STP_020", "DQ_005b", "DQ_009"];
    const SKIPPED: [&str; 6] = [
        "K4::XFL_002", "K4::XFL_012", "K6::STP_020", "K6::DQ_005b", "K6::DQ_009", "K6::TRP_036",
    ];
    let config = ValidatorConfig::default();
    let check_as = |sound: &[u8], read_by_k2: &[u8], budget: Option<usize>, cut: bool| {
        let k1 = parse(sound, &config).expect("K1");
        let mut k2 = validate_k2_with_stream_limit(k1.files, Some(read_by_k2.into()), &config, budget);
        if cut {
            k2.records.mark_file_incomplete("stop_times.txt");
        }
        let unavailable = k1.partial.unavailable_files.clone();
        let files = FileAvailability::from_k1(&k1.present_files, &unavailable);
        let map = build_entity_map(&k2.records).entity_map;
        let k4 = check_cross_ref_with_files(&k2.records, &map, TODAY, &files);
        let derived = build_derived_with_files(&k2.records, &map, &files).derived;
        let k6 = analyze_k6_with_files(&k2.records, &derived, &config, TODAY, &files);
        let found: Vec<&str> = FALSE_CLAIMS
            .into_iter()
            .filter(|id| k4.notices.iter().chain(&k6.notices).any(|n| n.rule_id == *id))
            .collect();
        let skipped: Vec<&str> = SKIPPED
            .into_iter()
            .filter(|id| k4.skipped_checks.iter().chain(&k6.skipped_checks).any(|s| s == id))
            .collect();
        (k2.incomplete_streams, found, skipped)
    };
    let check = |sound: &[u8], read_by_k2: &[u8], budget| check_as(sound, read_by_k2, budget, false);

    let sound = make_zip(&base_files());
    assert_eq!(check(&sound, &sound, None), (vec![], vec![], vec![]), "sound file");

    // Block type 3 does not exist, so decompression fails at the first byte.
    let mut damaged = sound.clone();
    let name = b"stop_times.txt";
    let at = damaged.windows(name.len()).position(|w| w == name).unwrap();
    let extra = usize::from(u16::from_le_bytes([damaged[at - 2], damaged[at - 1]]));
    damaged[at + name.len() + extra] = 0x07;
    assert_eq!(
        check(&sound, &damaged, None),
        (vec!["stop_times.txt".to_string()], vec![], SKIPPED.to_vec()),
        "unreadable file"
    );
    // Such a feed used to be judged on rows that decompression made up; one damaged byte gave
    // millions of findings and no word about the ZIP.
    let outcome = |read_by_k2: &[u8], cut: bool| {
        let mut k1 = parse(&sound, &config).expect("K1");
        let mut k2 = validate_k2_with_stream_limit(k1.files, Some(read_by_k2.into()), &config, None);
        if cut {
            k2.incomplete_streams.push("stop_times.txt".to_string());
        }
        let result = gtfs_pipeline::apply_k2_stream_outcome(&mut k1.partial, &k1.notices, &mut k2);
        (result.err().map(|e| (e.code, e.message)), k1.partial.incomplete_files)
    };
    let (fatal, _) = outcome(&damaged, false);
    let (code, message) = fatal.expect("a damaged entry is fatal");
    assert_eq!(code, FatalCode::ZipUnreadable);
    assert!(message.starts_with("'stop_times.txt' could not be read because the ZIP file is damaged."));
    assert_eq!(outcome(&sound, false), (None, vec![]));
    // A decompression limit is no damage: the validation stays partial.
    assert_eq!(outcome(&sound, true), (None, vec!["stop_times.txt".to_string()]));

    // Read to its end and really without rows: every claim is true and nothing is skipped.
    let mut files = base_files();
    files[4] = ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    let empty = make_zip(&files);
    assert_eq!(check(&empty, &empty, None), (vec![], FALSE_CLAIMS.to_vec(), vec![]), "empty file");

    // A row budget is the caller's choice, not a read error.
    let (incomplete, _, skipped) = check(&sound, &sound, Some(0));
    assert_eq!((incomplete, skipped), (vec![], vec![]), "row budget");

    // Cut after some rows: a route, trip or stop missing from them may be in the unread part.
    // How many rows survive depends on the build (serial or parallel), so the cut is set here.
    let mut files = base_files();
    let routes = [ROUTES, b"R9,1,9,Nine,3\n"].concat();
    let trips = [TRIPS, b"R9,SVC1,T9\n"].concat();
    let stops = [STOPS, b"S9,Nine,41.5,29.5\n"].concat();
    files[1] = ("stops.txt", &stops);
    files[2] = ("routes.txt", &routes);
    files[3] = ("trips.txt", &trips);
    let unused = make_zip(&files);
    let of_unread = ["XFL_002", "XFL_012", "STP_020"];
    assert_eq!(check(&unused, &unused, None), (vec![], of_unread.to_vec(), vec![]), "read to its end");
    assert_eq!(
        check_as(&unused, &unused, None, true),
        (vec![], vec![], SKIPPED[..4].to_vec()),
        "cut after some rows"
    );
}

/// The same for every streamed file: what looks undefined or unused may be in the unread part.
/// Findings that do not need the rest of the file stay.
#[test]
fn a_file_read_in_part_supports_no_claim_about_what_is_missing_from_it() {
    use gtfs_pipeline::{
        analyze_k6_with_files, build_derived_with_files, build_entity_map,
        check_cross_ref_with_files, validate_k2_with_stream_limit, FileAvailability,
    };
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR8,1,108,3\nR9,NOPE,109,3\n"),
        ("trips.txt", b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\nR1,GONE,T2,SH9\nR9,SVC1,T3,SH1\n"),
        ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT7,08:00:00,08:00:00,S1,1\nT7,08:10:00,08:10:00,S2,2\n"),
        ("calendar.txt", CALENDAR),
        ("calendar_dates.txt", b"service_id,date,exception_type\nX2,20260515,2\n"),
        ("shapes.txt", b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nSH1,41.0,29.0,1\nSH1,41.1,29.1,2\nSH5,41.0,29.0,1\nSH5,41.1,29.1,2\n"),
        ("frequencies.txt", b"trip_id,start_time,end_time,headway_secs\nT3,10:00:00,11:00:00,600\nT6,10:00:00,11:00:00,600\n"),
    ];
    let zip = make_zip(&files);
    let config = ValidatorConfig::default();
    let run = |cut: Option<&str>| {
        let k1 = parse(&zip, &config).expect("K1");
        let mut k2 = validate_k2_with_stream_limit(k1.files, Some(zip.as_slice().into()), &config, None);
        if let Some(file) = cut {
            k2.records.mark_file_incomplete(file);
        }
        let files = FileAvailability::from_k1(&k1.present_files, &k1.partial.unavailable_files);
        let map = build_entity_map(&k2.records).entity_map;
        let k4 = check_cross_ref_with_files(&k2.records, &map, TODAY, &files);
        let k5 = build_derived_with_files(&k2.records, &map, &files);
        let k6 = analyze_k6_with_files(&k2.records, &k5.derived, &config, TODAY, &files);
        let ids: std::collections::BTreeSet<String> = [k4.notices, k5.notices, k6.notices]
            .concat()
            .into_iter()
            .map(|n| n.rule_id.to_string())
            .collect();
        (ids, [k4.skipped_checks, k5.skipped_checks, k6.skipped_checks].concat())
    };
    let (whole, whole_skipped) = run(None);
    for (file, claims) in [
        ("stop_times.txt", &["K4::TRP_017", "K4::XFL_002"][..]),
        ("trips.txt", &["K4::FRQ_001", "K4::RTS_012", "K4::STM_001", "K5::SHP_018"][..]),
        ("shapes.txt", &["K4::TRP_004"][..]),
        ("calendar_dates.txt", &["K4::TRP_003", "K4::XFL_006"][..]),
    ] {
        let (part, skipped) = run(Some(file));
        for claim in claims {
            let rule = &claim[4..];
            assert!(whole.contains(rule), "{file}: {rule} is true when the file was read");
            assert!(!whole_skipped.iter().any(|s| s == claim), "{file}: {claim}");
            assert!(!part.contains(rule), "{file}: {rule} cannot be known");
            assert!(skipped.iter().any(|s| s == claim), "{file}: {claim} must be named");
        }
        assert!(part.contains("RTS_002"), "{file}: an undefined agency is still reported");
    }
}

/// What was read in full is still judged: only the trips missing from a cut `trips.txt`, and the
/// trip or shape in which reading broke off, are left out.
#[test]
fn a_file_read_in_part_keeps_the_findings_of_complete_trips_and_shapes() {
    use gtfs_pipeline::{
        analyze_k6_with_files, build_derived_with_files, build_entity_map,
        validate_k2_with_stream_limit, FileAvailability,
    };
    // 111 km in one minute on T1, T2 and T7; T7 is not in trips.txt. SH1 and SH2 end far away.
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\nS1,One,41.0,29.0\nS2,Two,42.0,29.0\n"),
        ("routes.txt", ROUTES),
        ("trips.txt", b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\nR1,SVC1,T2,SH2\n"),
        ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT7,08:00:00,08:00:00,S1,1\nT7,08:01:00,08:01:00,S2,2\nT1,08:00:00,08:00:00,S1,1\nT1,08:01:00,08:01:00,S2,2\nT2,09:00:00,09:00:00,S2,1\nT2,09:01:00,09:01:00,S1,2\n"),
        ("calendar.txt", CALENDAR),
        ("shapes.txt", b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nSH1,41.0,29.0,1\nSH1,41.1,29.0,2\nSH2,41.0,29.0,1\nSH2,41.1,29.0,2\n"),
    ];
    let zip = make_zip(&files);
    let config = ValidatorConfig::default();
    let found = |cut: Option<&str>, rule: &str| {
        let k1 = parse(&zip, &config).expect("K1");
        let mut k2 = validate_k2_with_stream_limit(k1.files, Some(zip.as_slice().into()), &config, None);
        if let Some(file) = cut {
            k2.records.mark_file_incomplete(file);
        }
        let files = FileAvailability::from_k1(&k1.present_files, &k1.partial.unavailable_files);
        let map = build_entity_map(&k2.records).entity_map;
        let k5 = build_derived_with_files(&k2.records, &map, &files);
        let k6 = analyze_k6_with_files(&k2.records, &k5.derived, &config, TODAY, &files);
        let mut ids: Vec<String> = k6
            .notices
            .iter()
            .filter(|n| n.rule_id == rule)
            .filter_map(|n| n.entity_id.as_deref())
            .map(|id| id.split(':').next().unwrap().to_string())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    };
    assert_eq!(found(None, "STM_012"), ["T1", "T2", "T7"]);
    assert_eq!(found(Some("trips.txt"), "STM_012"), ["T1", "T2"], "the trip that was read stays");
    assert_eq!(found(Some("stop_times.txt"), "STM_012"), ["T1", "T7"], "T2 may go on");
    // A trip in the unread part may have continuous pickup, which makes shapes.txt required.
    let without_shapes: Vec<_> = files.iter().filter(|f| f.0 != "shapes.txt").copied().collect();
    let zip = make_zip(&without_shapes);
    let recommended = |cut: bool| {
        let k1 = parse(&zip, &config).expect("K1");
        let mut k2 = validate_k2_with_stream_limit(k1.files, Some(zip.as_slice().into()), &config, None);
        if cut {
            k2.records.mark_file_incomplete("stop_times.txt");
        }
        let files = FileAvailability::from_k1(&k1.present_files, &k1.partial.unavailable_files);
        let map = build_entity_map(&k2.records).entity_map;
        let k5 = build_derived_with_files(&k2.records, &map, &files);
        let k6 = analyze_k6_with_files(&k2.records, &k5.derived, &config, TODAY, &files);
        let file = k6.notices.iter().find(|n| n.rule_id == "ARC_020").and_then(|n| n.file.clone());
        (file, k6.skipped_checks.iter().any(|c| c == "K6::ARC_020"))
    };
    assert_eq!(recommended(false), (Some("shapes.txt/feed_info.txt".into()), false));
    assert_eq!(recommended(true), (Some("feed_info.txt".into()), true));
    assert_eq!(found(None, "SHP_014"), ["SH1", "SH2"]);
    assert_eq!(found(Some("shapes.txt"), "SHP_014"), ["SH1"], "SH2 may go on");
}

/// One byte that is not UTF-8 makes a whole file unreadable. The file is there, so no other finding
/// may claim that its records, or the file itself, do not exist. A file that is absent still counts.
#[test]
fn an_unreadable_file_is_not_reported_as_missing_records() {
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\nA1,Test,https://example.com,Asia/Tokyo\n"),
        ("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\nS1,One,35.0,135.0\nS2,Two,35.1,135.0\n"),
        ("routes.txt", b"route_id,agency_id,route_short_name,route_type\nR1,A1,101,3\n"),
        ("trips.txt", b"route_id,service_id,trip_id\nR1,SVC1,T1\n"),
        ("stop_times.txt", STOP_TIMES),
        ("calendar.txt", CALENDAR),
        ("calendar_dates.txt", b"service_id,date,exception_type\nSVC1,20260515,2\n"),
        ("feed_info.txt", b"feed_publisher_name,feed_publisher_url,feed_lang\nP,https://example.com,ja\n"),
        ("fare_attributes.txt", b"fare_id,price,currency_type,payment_method,transfers,agency_id\nF1,200,JPY,0,0,A1\n"),
        ("fare_rules.txt", b"fare_id,route_id\nF1,R1\n"),
        ("translations.txt", b"table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,X,S1\nroutes,route_short_name,en,X,R1\nagency,agency_name,en,X,A1\nfeed_info,feed_publisher_name,en,X,\n"),
        ("office_jp.txt", b"office_id,office_name\nO1,Office\n"),
    ];
    let run_with = |file: &str, unreadable: bool| {
        let bytes = files.iter().find(|f| f.0 == file).unwrap().1;
        let broken = [bytes, b"\xFE\n"].concat();
        let mut changed: Vec<(&str, &[u8])> =
            files.iter().filter(|f| f.0 != file).copied().collect();
        if unreadable {
            changed.push((file, &broken));
        }
        match run(&changed) {
            ValidateResult::Ok(vr) => vr,
            other => panic!("{file}: {other:?}"),
        }
    };
    for (file, claims) in [
        ("agency.txt", &["K4::FAR_008", "K4::RTS_002", "K4::TRN_004", "K4::XFL_014"][..]),
        ("stops.txt", &["K4::JPN_019", "K4::TRN_004", "K4::XFL_014"][..]),
        ("routes.txt", &["K4::FRL_002", "K4::TRN_004"][..]),
        ("calendar.txt", &["K4::CLD_004", "K4::TRP_003", "K6::OPR_011"][..]),
        ("fare_attributes.txt", &["K4::FRL_001"][..]),
        ("feed_info.txt", &["K4::JPN_007", "K4::XFL_016"][..]),
        ("translations.txt", &["K4::JPN_004"][..]),
    ] {
        let vr = run_with(file, true);
        assert!(has(&vr, "ARC_002"), "{file}: the real problem is reported");
        let partial = vr.partial.as_ref().expect("PARTIAL");
        for claim in claims {
            assert!(!has(&vr, &claim[4..]), "{file}: {claim} cannot be known");
            assert!(partial.skipped_checks.iter().any(|s| s == claim), "{file}: {claim} is named");
        }
    }
    for (file, rule) in [
        ("feed_info.txt", "JPN_007"),
        ("feed_info.txt", "XFL_016"),
        ("translations.txt", "JPN_004"),
        ("fare_attributes.txt", "FRL_001"),
    ] {
        assert!(has(&run_with(file, false), rule), "{file} is absent: {rule}");
    }
}

/// A rule that looks IDs up in several files is silent only about the file it could not read: what
/// refers to a file that was read is still judged.
#[test]
fn an_unreadable_file_keeps_the_findings_about_the_other_files() {
    const TABLES: &[u8] = b"table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,X,S1\nroutes,route_short_name,ja-Hrkt,X,NOPE\nlevels,level_name,ja-Hrkt,X,L1\nfare_attributes,fare_id,en,X,F1\n";
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\nA1,Test,https://example.com,Asia/Tokyo\n"),
        ("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\nS1,One,35.0,135.0\nS2,Two,35.1,135.0\n"),
        ("routes.txt", b"route_id,agency_id,route_short_name,route_type\nR1,A1,101,3\n"),
        ("trips.txt", b"route_id,service_id,trip_id\nR1,SVC1,T1\n"),
        ("stop_times.txt", STOP_TIMES),
        ("calendar.txt", CALENDAR),
        ("feed_info.txt", b"feed_publisher_name,feed_publisher_url,feed_lang\nP,https://example.com,ja\n"),
        ("levels.txt", b"level_id,level_index\nL1,0\n"),
        ("fare_attributes.txt", b"fare_id,price,currency_type,payment_method,transfers\nF1,200,JPY,0,0\n"),
        ("attributions.txt", b"attribution_id,organization_name,is_producer,agency_id,route_id\nX1,Org,1,A1,\nX2,Org,1,,NOPE\n"),
        ("notices.txt", b"notice_id,display_text\nN1,Text\n"),
        ("trip_segments.txt", b"trip_segment_id,trip_id,from_stop_sequence,to_stop_sequence\nG1,T1,1,2\n"),
        ("notice_assignments.txt", b"notice_id,table_name,record_id\nN1,trip_segments,G1\nN1,routes,NOPE\n"),
        ("translations.txt", TABLES),
    ];
    // Rows of the finding (summaries have none), and the IDs the summaries name.
    let found = |file: &str, rule: &str| -> Vec<String> {
        let bytes = files.iter().find(|f| f.0 == file).unwrap().1;
        let broken = [bytes, b"\xFE\n"].concat();
        let mut changed: Vec<(&str, &[u8])> = files.iter().filter(|f| f.0 != file).copied().collect();
        changed.push((file, &broken));
        let ValidateResult::Ok(vr) = run(&changed) else { panic!("{file}") };
        let name = format!("K4::{rule}");
        assert!(
            vr.partial.as_ref().unwrap().skipped_checks.contains(&name),
            "{file}: {rule} was not judged for this file"
        );
        vr.notices
            .iter()
            .filter(|n| n.rule_id == rule)
            .map(|n| n.observed_value.clone().unwrap_or_default().to_string())
            .collect()
    };
    for file in ["stops.txt", "levels.txt", "fare_attributes.txt"] {
        assert_eq!(found(file, "TRN_004"), ["NOPE"], "{file}");
        assert_eq!(found(file, "XFL_014"), ["routes:NOPE"], "{file}");
    }
    for file in ["stops.txt", "levels.txt"] {
        assert_eq!(found(file, "JPN_019"), ["NOPE"], "{file}");
    }
    assert_eq!(found("agency.txt", "XFL_015"), ["route_id:NOPE"]);
    assert_eq!(found("trip_segments.txt", "NTC_006"), ["NOPE"]);
    assert!(found("notices.txt", "NTC_004").is_empty());
}

/// Without `routes.txt` nobody knows whether a shape belongs to a railway. The wider railway limits
/// apply then: what exceeds them is wrong for every vehicle.
#[test]
fn an_unreadable_routes_file_does_not_measure_railways_as_buses() {
    let shapes = b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nSH1,41.0,29.0,1\nSH1,41.2,29.0,2\nSH1,41.4,29.0,3\nSH2,41.0,29.0,1\nSH2,49.0,29.0,2\nSH2,49.1,29.0,3\n";
    let found = |routes: &[u8]| {
        let mut files = base_files();
        files.retain(|f| f.0 != "routes.txt" && f.0 != "trips.txt" && f.0 != "shapes.txt");
        files.push(("routes.txt", routes));
        files.push(("trips.txt", b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\nR1,SVC1,T2,SH2\n"));
        files.push(("shapes.txt", shapes));
        let ValidateResult::Ok(vr) = run(&files) else { panic!("result") };
        let mut ids: Vec<String> = vr
            .notices
            .iter()
            .filter(|n| n.rule_id == "GEO_006" || n.rule_id == "GEO_007")
            .filter_map(|n| n.entity_id.as_deref().map(|id| id.split(':').next().unwrap().to_string()))
            .collect();
        ids.sort();
        ids.dedup();
        ids
    };
    assert_eq!(found(b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\n"), ["SH1", "SH2"]);
    assert_eq!(found(b"route_id,agency_id,route_short_name,route_type\nR1,1,101,2\n"), ["SH2"]);
    assert_eq!(found(b"route_id,agency_id,route_short_name,route_type\nR1,1,101,2\n\xFE\n"), ["SH2"]);
}

/// A ferry or an aircraft goes straight from stop to stop: GEO_006/007 accept a straight run as long
/// as the farthest two consecutive stops of the shape's trips, but no longer one.
#[test]
fn straight_runs_over_open_water_are_no_shape_jumps() {
    // S1–S2 22 km, S2–S3 89 km, S1–S3 111 km. The shape is one straight run between two latitudes.
    let found = |route_type: u32, trips: &[&[&str]], (from, to): (f64, f64)| -> Vec<String> {
        let routes = format!("route_id,agency_id,route_short_name,route_type\nR1,1,1,{route_type}\nR2,1,2,3\n");
        let shapes = format!(
            "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nSH1,{from},29.0,1\nSH1,{to},29.0,2\nBUS,{from},29.0,1\nBUS,{to},29.0,2\nNONE,{from},29.0,1\nNONE,{to},29.0,2\n"
        );
        let mut trip_rows = "route_id,service_id,trip_id,shape_id\nR2,SVC1,B,BUS\n".to_string();
        let mut times = "trip_id,arrival_time,departure_time,stop_id,stop_sequence\nB,08:00:00,08:00:00,S1,1\nB,18:00:00,18:00:00,S3,2\n".to_string();
        for (t, stops) in trips.iter().enumerate() {
            trip_rows += &format!("R1,SVC1,T{t},SH1\n");
            for (i, stop) in stops.iter().enumerate() {
                times += &format!("T{t},{h:02}:00:00,{h:02}:00:00,{stop},{i}\n", h = 6 + 6 * i);
            }
        }
        let mut files = base_files();
        files.retain(|f| !["stops.txt", "routes.txt", "trips.txt", "stop_times.txt"].contains(&f.0));
        files.push(("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\nS1,A,41.0,29.0\nS2,B,41.2,29.0\nS3,C,42.0,29.0\n"));
        files.push(("routes.txt", routes.as_bytes()));
        files.push(("trips.txt", trip_rows.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        files.push(("shapes.txt", shapes.as_bytes()));
        let ValidateResult::Ok(vr) = run(&files) else { panic!("result") };
        let jumps = |shape: &str| -> Vec<String> {
            let of = vr.notices.iter().filter(|n| n.entity_id.as_deref() == Some(shape));
            of.filter(|n| n.rule_id == "GEO_006" || n.rule_id == "GEO_007").map(|n| n.rule_id.to_string()).collect()
        };
        // The bus and the shape without trips are judged as before, whatever R1 is.
        assert_eq!(jumps("BUS").len(), 1, "{route_type} {from} {to}");
        assert_eq!(jumps("NONE").len(), 1, "{route_type} {from} {to}");
        jumps("SH1")
    };
    let none: [&str; 0] = [];
    let (near, far): (&[&str], &[&str]) = (&["S1", "S2"], &["S1", "S3"]);
    assert_eq!(found(3, &[near], (41.0, 41.2)), ["GEO_006"]);
    assert_eq!(found(3, &[far], (41.0, 42.0)), ["GEO_007"]);
    for open_way in [4, 1000, 1200, 1100] {
        assert_eq!(found(open_way, &[near], (41.0, 41.2)), none, "{open_way}");
        assert_eq!(found(open_way, &[far], (41.0, 42.0)), none, "{open_way}");
    }
    // The drawing may start a little beside the stop; a clearly longer run has a wrong point.
    assert_eq!(found(4, &[far], (40.98, 42.02)), none);
    assert_eq!(found(4, &[far], (40.95, 42.1)), ["GEO_007"]);
    assert_eq!(found(4, &[near], (41.0, 41.25)), ["GEO_006"]);
    // Only consecutive stops count, on any trip of the shape.
    assert_eq!(found(4, &[&["S1", "S2", "S3"]], (41.0, 42.0)), ["GEO_007"]);
    assert_eq!(found(4, &[near, far, near], (41.0, 42.0)), none);
}

/// More than 50 long stretches that run from a stop straight to the next stop of a trip are one
/// finding for the feed; other jumps stay one by one.
#[test]
fn shapes_that_join_the_stops_with_straight_lines_are_one_finding() {
    // Stops 0.2° (22 km) apart on one meridian, S3 and S4 like S7 and S8 28 km; the drawing starts `off` degrees
    // beside a stop. Every shape has one stretch from stop i to stop i+1 (its rows in reverse
    // order), SH0 one more to S2, where its trip does not go.
    let found = |shapes: usize, off: f64, skip: bool| {
        let mut stops = "stop_id,stop_name,stop_lat,stop_lon\n".to_string();
        let mut trips = "route_id,service_id,trip_id,shape_id\n".to_string();
        let mut times = "trip_id,arrival_time,departure_time,stop_id,stop_sequence\n".to_string();
        let mut points = "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n".to_string();
        let lat = |i: usize| 30.0 + 0.2 * i as f64 + 0.05 * (usize::from(i > 3) + usize::from(i > 7)) as f64;
        for i in 0..=shapes + 1 {
            stops += &format!("S{i},Stop {i},{:.4},29.0\n", lat(i));
        }
        for i in 0..shapes {
            trips += &format!("R1,SVC1,T{i},SH{i}\n");
            // With `skip` the trip calls somewhere else in between: not from a stop to the next.
            let middle = if skip { format!("T{i},09:00:00,09:00:00,S{},2\n", shapes + 1) } else { String::new() };
            times += &format!("T{i},08:00:00,08:00:00,S{i},1\n{middle}T{i},20:00:00,20:00:00,S{},3\n", i + 1);
            points += &format!("SH{i},{:.4},29.0,2\nSH{i},{:.4},29.0,1\n", lat(i + 1), lat(i) + off);
        }
        points += &format!("SH0,{:.4},29.0,3\n", lat(2));
        let mut files = base_files();
        files.retain(|f| !["stops.txt", "trips.txt", "stop_times.txt"].contains(&f.0));
        files.push(("stops.txt", stops.as_bytes()));
        files.push(("trips.txt", trips.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        files.push(("shapes.txt", points.as_bytes()));
        let ValidateResult::Ok(vr) = run(&files) else { panic!("result") };
        let jumps = vr.notices.iter().filter(|n| n.rule_id == "GEO_006" || n.rule_id == "GEO_007");
        jumps.cloned().collect::<Vec<_>>()
    };
    let summaries = |found: &[gtfs_core::Notice]| found.iter().filter(|n| n.entity_id.is_none()).count();
    // 50 stretches: one by one (a shape shows one). 51: the summary, first, and SH0's other jump.
    let few = found(50, 0.0, false);
    assert_eq!((few.len(), summaries(&few)), (50, 0));
    let many = found(51, 0.0004, false);
    assert_eq!((many.len(), summaries(&many)), (2, 1));
    assert_eq!(many[1].rule_id, "GEO_006");
    assert_eq!(many[1].entity_id.as_deref(), Some("SH0"));
    let n = &many[0];
    assert_eq!((n.rule_id.as_str(), n.observed_value.as_deref()), ("GEO_006", Some("51")));
    let d = n.details.as_ref().unwrap();
    let get = |k: &str| d.get(k).map(|v| v.to_string()).unwrap_or_default();
    assert_eq!(get("message_variant"), "stop_to_stop");
    assert_eq!((get("jump_count"), get("shape_count")), ("51".into(), "51".into()));
    assert_eq!(get("longest_km"), "28");
    // The longest stretch is the example, with its two ends, routes and a trip. Of equal ones it is
    // always the first shape by name (the shapes come in a random order).
    assert_eq!((get("shape_id"), get("from_lat"), get("to_lat")), ("SH3".into(), "30.6004".into(), "30.85".into()));
    for _ in 0..10 {
        assert_eq!(found(51, 0.0004, false)[0].message, n.message);
    }
    assert_eq!((get("from_seq"), get("to_seq")), ("1".into(), "2".into()));
    assert_eq!((get("routes"), get("example_trip_id")), ("R1".into(), "T3".into()));
    // Drawn 90 m beside the stop, or past a call in between: another cause.
    for other in [found(51, 0.0008, false), found(51, 0.0, true)] {
        assert_eq!((other.len(), summaries(&other)), (51, 0));
    }
}

#[test]
fn malformed_stops_does_not_produce_stop_count_quality_findings() {
    let mut files = base_files();
    files[1] = ("stops.txt", b"stop_id,stop_name,stop_lat,\xFF\n");

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert_eq!(vr.status, gtfs_core::ValidationStatus::Partial);
            assert!(vr.notices.iter().all(|notice| {
                !matches!(
                    notice.rule_id.as_str(),
                    "DQ_011" | "DQ_017" | "DQ_022" | "DQ_005c"
                )
            }));
            let partial = vr.partial.expect("bozuk stops PARTIAL üretmeli");
            assert!(partial.unavailable_files.contains(&"stops.txt".to_string()));
            assert!(partial.skipped_checks.contains(&"K6::DQ_011".to_string()));
            assert!(partial
                .skipped_checks
                .contains(&"K6::remaining_analytics".to_string()));
        }
        other => panic!("Partial Ok bekleniyor, gelen: {other:?}"),
    }
}

#[test]
fn malformed_feed_info_keeps_independent_cross_ref_findings() {
    let mut files = base_files();
    files[3] = ("trips.txt", TRIPS_DANGLING_ROUTE);
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_lang\nTest,\xFF\n",
    ));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let partial = vr.partial.expect("bozuk feed_info PARTIAL üretmeli");
            assert!(partial
                .unavailable_files
                .contains(&"feed_info.txt".to_string()));
            assert!(!partial.skipped_stages.contains(&"K4-cross-ref".to_string()));
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "TRP_002"),
                "feed_info bağımsız trip/route cross-ref bulgusunu kapatmamalı"
            );
        }
        other => panic!("Partial Ok bekleniyor, gelen: {other:?}"),
    }
}

// ── Test 2: Minimal valid feed is publishable ─────────────────────────────────

#[test]
fn minimal_valid_feed_is_publishable() {
    match run(&base_files()) {
        ValidateResult::Ok(vr) => assert!(
            vr.reports.r1.publishable,
            "Minimal geçerli feed yayınlanabilir olmalı.\n\
             Blocker notice ID'leri: {:?}",
            vr.reports.r1.blocker_notice_ids,
        ),
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 3: STP_003 → blocks[] GEO_009 ───────────────────────────────────────
// parse_coordinate: the first rule is range_rule_id (STP_003 = out of range).
// stop_lat=999.0 → outside [-90,90] → STP_003 fires.
// The feed has no shape → GEO_009 is not produced naturally; it is present in STP_003.blocks.
// Note: SHP_013 was removed (it double-counted with GEO_009).

#[test]
fn stp_003_blocks_contain_geo_009() {
    const STOPS_BAD_LAT: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,999.0,29.0\nS2,Stop2,41.1,29.1\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_BAD_LAT);

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let stp003 = vr.notices.iter().find(|n| n.rule_id == "STP_003");
            assert!(
                stp003.is_some(),
                "STP_003 olmalı. Mevcut rule_id'ler: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );

            let blocks = &stp003.unwrap().blocks;
            assert!(
                blocks.iter().any(|b| b == "GEO_009"),
                "STP_003.blocks GEO_009 içermeli. Mevcut blocks: {:?}",
                blocks,
            );

            // S1 has no coordinates → GEO_009 must not fire as the root cause.
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "GEO_009"),
                "GEO_009 koordinat eksikken kök neden olarak üretilmemeli",
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 4: TRF_006 → blocks[] OPR_007 ───────────────────────────────────────
// Invalid from_trip_id ("MISSING_TRIP") → K4 fires TRF_006; scope_key is the trip ID.
// A scoped root suppresses only the same scope_key: OPR_007 carries a trip ID, while
// TRF_013..018 carry no scope_key. Those links never matched and were removed on 2026-10-11.

#[test]
fn trf_006_blocks_only_trip_scoped_opr_007() {
    const TRANSFERS: &[u8] =
        b"from_stop_id,to_stop_id,transfer_type,from_trip_id\nS1,S2,3,MISSING_TRIP\n";

    let mut files = base_files();
    files.push(("transfers.txt", TRANSFERS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let trf006 = vr.notices.iter().find(|n| n.rule_id == "TRF_006");
            assert!(
                trf006.is_some(),
                "TRF_006 olmalı. Mevcut rule_id'ler: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );

            let trf006 = trf006.unwrap();
            assert_eq!(trf006.scope_key.as_deref(), Some("MISSING_TRIP"));
            assert_eq!(trf006.blocks, vec!["OPR_007".to_string()]);
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// TRF_003 covers a transfer ROW (`from_stop_id|to_stop_id`). It used to be treated as a
// feed-level root because it carried no `scope_key`, so one broken stop reference hid ALL
// TRF_004 findings in the feed from R9. Now only that row's TRF_004 is a symptom.
#[test]
fn trf_003_masks_only_its_own_transfer_row() {
    const TRANSFERS: &[u8] = b"from_stop_id,to_stop_id,transfer_type\nS1,MISSING,9\nS1,S2,9\n";
    let mut files = base_files();
    files.push(("transfers.txt", TRANSFERS));

    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let trf003: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "TRF_003").collect();
    assert_eq!(trf003.len(), 1);
    assert_eq!(trf003[0].scope_key.as_deref(), Some("S1|MISSING"));
    assert_eq!(vr.notices.iter().filter(|n| n.rule_id == "TRF_004").count(), 2);

    let trf004 = vr.reports.r9.items.iter().find(|i| i.rule_id == "TRF_004");
    assert_eq!(
        trf004.map(|i| i.affected_instance_count),
        Some(1),
        "yalnız kırık satırın TRF_004'ü maskelenmeli"
    );
}

// ── Test 5: TRP_019 — shape_id is required only for CONTINUOUS SERVICE ───────
//
// 🔴 Until 2026-08-19 this test locked in the WRONG BEHAVIOR: it EXPECTED a finding
// for `continuous_pickup=1`. In the Spec, 1 (and empty) means "NO continuous pickup";
// continuous service is 0, 2, and 3. Thus the test treated requiring shape_id from a
// valid feed as correct. This produced 215,288 findings across 100 corpus feeds.

#[test]
fn trp_019_fires_when_continuous_service_is_actually_active() {
    for value in ["0", "2", "3"] {
        let routes = format!(
            "route_id,agency_id,route_short_name,route_type,continuous_pickup\nR1,1,101,3,{value}\n"
        );
        let mut files = base_files();
        files[2] = (
            "routes.txt",
            Box::leak(routes.into_bytes().into_boxed_slice()),
        );
        match run(&files) {
            ValidateResult::Ok(vr) => assert!(
                vr.notices.iter().any(|n| n.rule_id == "TRP_019"),
                "continuous_pickup={value} sürekli servistir → TRP_019 beklenir: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            ),
            _ => panic!("ValidateResult::Ok beklendi"),
        }
    }
}

#[test]
fn trp_019_stays_silent_when_continuous_service_is_declared_absent() {
    // 1 = "No continuous stopping pickup". It has the same meaning as empty and
    // does NOT REQUIRE shape_id; otherwise a valid feed would be rejected.
    for value in ["1", ""] {
        let routes = format!(
            "route_id,agency_id,route_short_name,route_type,continuous_pickup\nR1,1,101,3,{value}\n"
        );
        let mut files = base_files();
        files[2] = (
            "routes.txt",
            Box::leak(routes.into_bytes().into_boxed_slice()),
        );
        match run(&files) {
            ValidateResult::Ok(vr) => assert!(
                !vr.notices.iter().any(|n| n.rule_id == "TRP_019"),
                "continuous_pickup={value:?} sürekli servis DEĞİLDİR → TRP_019 olmamalı",
            ),
            _ => panic!("ValidateResult::Ok beklendi"),
        }
    }
}

// ── Test 6: TRP_019 — no continuous service → silent ──────────────────────────
// The route has no continuous_pickup/drop_off, nor do stop_times → no TRP_019.

#[test]
fn trp_019_silent_when_no_continuous_service() {
    match run(&base_files()) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "TRP_019"),
                "TRP_019 üretilmemeli (continuous service yok). Notices: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

#[test]
fn trp_019_fires_when_stop_time_enables_continuous_service() {
    const STOP_TIMES_CONTINUOUS: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,continuous_drop_off\n\
          T1,08:00:00,08:00:00,S1,1,2\nT1,08:10:00,08:10:00,S2,2,2\n";

    let mut files = base_files();
    files[4] = ("stop_times.txt", STOP_TIMES_CONTINUOUS);

    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices.iter().any(|n| n.rule_id == "TRP_019"),
            "stop_times continuous_drop_off aktifken shape_id eksikliği TRP_019 üretmeli",
        ),
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── RTS_028: routes.continuous_* while any trip on the route has a Flex window ──
// Route-scoped condition (MD `forbidden_continuous_pickup_drop_off` parity). The violating
// row is in routes.txt, NOT stop_times; another row may carry the window.

// T1's second stop has a Flex window (T1 → R1) — R1 therefore becomes a "Flex route".
static STOP_TIMES_FLEX_WINDOW: &[u8] =
    b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,location_id,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_booking_rule_id\n\
      T1,08:00:00,08:00:00,S1,1,,,,\n\
      T1,,,,2,Z1,09:00:00,17:00:00,BR1\n";

#[test]
fn rts_028_fires_when_route_has_flex_window_trip_and_continuous_pickup() {
    const ROUTES_CONTINUOUS: &[u8] =
        b"route_id,agency_id,route_short_name,route_type,continuous_pickup\n\
          R1,1,101,3,0\n";

    let mut files = base_files();
    files[2] = ("routes.txt", ROUTES_CONTINUOUS);
    files[4] = ("stop_times.txt", STOP_TIMES_FLEX_WINDOW);

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let n = vr.notices.iter().find(|n| n.rule_id == "RTS_028");
            assert!(
                n.is_some(),
                "RTS_028 olmalı (rotanın seferinde Flex penceresi + continuous_pickup=0). Mevcut: {:?}",
                vr.notices.iter().map(|n| n.rule_id.as_str()).collect::<Vec<_>>(),
            );
            let n = n.unwrap();
            assert_eq!(
                n.file.as_deref(),
                Some("routes.txt"),
                "ihlal routes.txt'te raporlanmalı"
            );
            assert_eq!(n.field.as_deref(), Some("continuous_pickup"));
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

#[test]
fn rts_028_silent_when_route_has_no_flex_window() {
    // continuous_pickup=0 but no trip has a window → Optional according to the Spec.
    const ROUTES_CONTINUOUS: &[u8] =
        b"route_id,agency_id,route_short_name,route_type,continuous_pickup\n\
          R1,1,101,3,0\n";

    let mut files = base_files();
    files[2] = ("routes.txt", ROUTES_CONTINUOUS);

    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| n.rule_id == "RTS_028"),
            "Flex penceresi olmayan rotada RTS_028 üretilmemeli: {:?}",
            vr.notices
                .iter()
                .map(|n| n.rule_id.as_str())
                .collect::<Vec<_>>(),
        ),
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

#[test]
fn rts_028_silent_when_continuous_is_one() {
    // Route has a Flex window but continuous_pickup=1 (allowed value) → silent.
    const ROUTES_CONTINUOUS: &[u8] =
        b"route_id,agency_id,route_short_name,route_type,continuous_pickup,continuous_drop_off\n\
          R1,1,101,3,1,\n";

    let mut files = base_files();
    files[2] = ("routes.txt", ROUTES_CONTINUOUS);
    files[4] = ("stop_times.txt", STOP_TIMES_FLEX_WINDOW);

    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| n.rule_id == "RTS_028"),
            "continuous_pickup=1 → RTS_028 üretilmemeli: {:?}",
            vr.notices
                .iter()
                .map(|n| n.rule_id.as_str())
                .collect::<Vec<_>>(),
        ),
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

/// Measurement from the 17th corpus run (`tfs-789`): all 829 transfer rows were above 2 km,
/// but there were only 57 distinct stop pairs, averaging 14.5 rows per pair. The rule's
/// identity field is already `from_stop_id|to_stop_id`, i.e. the pair; emitting per row
/// contradicted its own declaration. MD reported 69 for `transfer_distance_above_2_km` —
/// it also counts per pair.
/// Measurement from the 17th corpus run (`mdb-2653`): 108 of 421 trips without a `stop_times`
/// record had whitespace in `trip_id`, and all 108 were suppressed by K7 — we reported 313
/// while MD reported 732. Suppression assumed that the ID failed to match only because of
/// whitespace by consulting the `trip_id` reference set, but that set is populated from the
/// IDs in `trips.txt` ITSELF, and `XFL_002`'s observed value is already the trip's own ID —
/// the condition was therefore always true. The correct set is the IDs PRESENT in `stop_times`.
#[test]
fn xfl_002_survives_suppression_when_the_trip_is_absent_from_stop_times() {
    let trips = "route_id,service_id,trip_id\nR1,SVC1,T1 \nR1,SVC1,T2 \n";
    let stop_times = "trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT2,08:00:00,08:00:00,S1,1\nT2,08:10:00,08:10:00,S2,2\n";
    let mut files = base_files();
    for f in files.iter_mut() {
        if f.0 == "trips.txt" {
            *f = ("trips.txt", trips.as_bytes());
        } else if f.0 == "stop_times.txt" {
            *f = ("stop_times.txt", stop_times.as_bytes());
        }
    }
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let ids: Vec<&str> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "XFL_002")
                .filter_map(|n| n.entity_id.as_deref())
                .collect();
            // `T1 ` is NOT present in stop_times under any spelling → the finding is REAL and must remain visible.
            assert!(
                ids.iter().any(|id| id.trim() == "T1"),
                "stop_times'ta hiç geçmeyen sefer bastırılmamalı: {ids:?}"
            );
            // `T2 ` is PRESENT in stop_times after trimming → whitespace is the only difference, so suppress it.
            assert!(
                !ids.iter().any(|id| id.trim() == "T2"),
                "yalnız boşlukla ayrılan sefer DQ_016'nın konusudur, ayrı bulgu değil: {ids:?}"
            );
            // Suppression must not be untraceable: the DQ_016 root must declare the count.
            let root = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some("trips.txt"))
                .expect("trips.txt için DQ_016 kökü bekleniyor");
            assert!(root
                .details
                .as_ref()
                .and_then(|d| d.get("suppressed_derivative_rules"))
                .is_some_and(|v| v.contains("XFL_002")));
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

#[test]
fn trf_011_skips_null_island_stops_and_leaves_the_root_to_geo_016() {
    // SN (0,0) placeholder: S1→SN distance is meaningless, with GEO_016 as the root. S1→S2 is a real ~13.7 km.
    let stops: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\nSN,StopNull,0.0,0.0\n";
    let transfers = "from_stop_id,to_stop_id,transfer_type,min_transfer_time\nS1,SN,2,300\nSN,S2,2,300\nS1,S2,2,300\n";
    let mut files = base_files();
    files[1] = ("stops.txt", stops);
    files.push(("transfers.txt", transfers.as_bytes()));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let pairs: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "TRF_011")
                .map(|n| n.entity_id.as_deref())
                .collect();
            assert_eq!(
                pairs,
                vec![Some("S1|S2")],
                "Null Island çifti TRF_011 üretmemeli"
            );
            assert!(
                vr.notices
                    .iter()
                    .any(|n| n.rule_id == "GEO_016" && n.entity_id.as_deref() == Some("SN")),
                "kök neden GEO_016 olarak raporlanmalı"
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

#[test]
fn trf_011_reports_one_finding_per_stop_pair_not_per_transfer_row() {
    // The same distant pair appears in THREE rows, and the reverse pair in one row (S1↔S2 ~13.7 km).
    let transfers = "from_stop_id,to_stop_id,transfer_type,min_transfer_time\nS1,S2,2,300\nS1,S2,2,300\nS1,S2,2,300\nS2,S1,2,300\n";
    let mut files = base_files();
    files.push(("transfers.txt", transfers.as_bytes()));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let hits: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "TRF_011")
                .collect();
            assert_eq!(
                hits.len(),
                2,
                "iki yönlü iki çift → iki bulgu, dört satır değil: {:?}",
                hits.iter()
                    .map(|n| n.entity_id.as_deref())
                    .collect::<Vec<_>>()
            );
            let three = hits
                .iter()
                .find(|n| n.entity_id.as_deref() == Some("S1|S2"))
                .expect("S1|S2 çifti bekleniyor");
            assert_eq!(
                three
                    .details
                    .as_ref()
                    .and_then(|d| d.get("transfer_rows"))
                    .map(String::as_str),
                Some("3"),
                "üç satırda tekrarlanan çift sayıyı details'te taşımalı"
            );
            // A single-row pair carries no `details` — do not emit an unnecessary field.
            let single = hits
                .iter()
                .find(|n| n.entity_id.as_deref() == Some("S2|S1"))
                .expect("S2|S1 çifti bekleniyor");
            assert!(single.details.is_none());
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

#[test]
fn transfer_stop_requirements_cover_recommended_and_in_seat_types() {
    for transfer_type in ["0", "1", "2", "3"] {
        let transfers = format!("from_stop_id,to_stop_id,transfer_type\n,,{transfer_type}\n");
        let mut files = base_files();
        files.push(("transfers.txt", transfers.as_bytes()));
        match run(&files) {
            ValidateResult::Ok(vr) => {
                assert!(
                    vr.notices.iter().any(|n| n.rule_id == "TRF_001"),
                    "type={transfer_type}"
                );
                assert!(
                    vr.notices.iter().any(|n| n.rule_id == "TRF_002"),
                    "type={transfer_type}"
                );
            }
            _ => panic!("ValidateResult::Ok beklendi"),
        }
    }

    let mut files = base_files();
    files.push((
        "transfers.txt",
        b"from_stop_id,to_stop_id,transfer_type\nS1,,\n,S2,\n",
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(vr.notices.iter().any(|n| n.rule_id == "TRF_001"));
            assert!(vr.notices.iter().any(|n| n.rule_id == "TRF_002"));
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }

    for transfer_type in ["4", "5"] {
        let transfers = format!(
            "from_stop_id,to_stop_id,transfer_type,from_trip_id,to_trip_id\n,,{transfer_type},T1,T1\n"
        );
        let mut files = base_files();
        files.push(("transfers.txt", transfers.as_bytes()));
        match run(&files) {
            ValidateResult::Ok(vr) => assert!(
                !vr.notices
                    .iter()
                    .any(|n| n.rule_id == "TRF_001" || n.rule_id == "TRF_002"),
                "in-seat transfer_type={transfer_type} stop kimliği istememeli",
            ),
            _ => panic!("ValidateResult::Ok beklendi"),
        }
    }
}

#[test]
fn pathway_recommendations_respect_mode_boundaries() {
    const PATHWAYS: &[u8] =
        b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional,stair_count,max_slope\n\
          WALK,S1,S2,1,0,,0.05\n\
          STAIRS,S1,S2,2,0,,\n\
          MOVING,S1,S2,3,0,,0.05\n\
          ELEVATOR,S1,S2,5,0,,0.05\n";
    let mut files = base_files();
    files.push(("pathways.txt", PATHWAYS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(vr.notices.iter().any(|n| n.rule_id == "PTH_008"));
            // 2026-08-02: this case moved from PTH_017 to PTH_028. PTH_017 now measures only
            // the TYPE violation (non-numeric max_slope); the "used with the wrong pathway_mode"
            // branch is a separate Quality rule because the Spec says "should".
            let wrong_mode = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "PTH_028")
                .collect::<Vec<_>>();
            assert_eq!(
                wrong_mode.len(),
                1,
                "yalnız elevator max_slope bağlam ihlali olmalı"
            );
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "PTH_017"),
                "geçerli sayılar PTH_017 (tip ihlali) üretmemeli"
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 7: PTH_014 — pathway connecting different stations → fires ───────────
// PLT_A parent=STA1, PLT_B parent=STA2; PW1 PLT_A→PLT_B → cross-station ihlali.

#[test]
fn pth_014_fires_for_cross_station_pathway() {
    const STOPS_TWO_STATIONS: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,Stop1,41.0,29.0,,\n\
          S2,Stop2,41.1,29.1,,\n\
          STA1,Station1,41.2,29.2,1,\n\
          STA2,Station2,41.3,29.3,1,\n\
          PLT_A,PlatformA,41.2,29.2,0,STA1\n\
          PLT_B,PlatformB,41.3,29.3,0,STA2\n";
    const PATHWAYS_CROSS: &[u8] =
        b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\n\
          PW1,PLT_A,PLT_B,1,0\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_TWO_STATIONS);
    files.push(("pathways.txt", PATHWAYS_CROSS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "PTH_014"),
                "PTH_014 olmalı (cross-station pathway). Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 8: PTH_014 — pathway within one station → silent ─────────────────────
// PLT_A and PLT_B belong to the same station (STA1) → no PTH_014.

#[test]
fn pth_014_silent_for_same_station_pathway() {
    const STOPS_ONE_STATION: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,Stop1,41.0,29.0,,\n\
          S2,Stop2,41.1,29.1,,\n\
          STA1,Station1,41.2,29.2,1,\n\
          PLT_A,PlatformA,41.2,29.2,0,STA1\n\
          PLT_B,PlatformB,41.25,29.25,0,STA1\n";
    const PATHWAYS_SAME: &[u8] =
        b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\n\
          PW1,PLT_A,PLT_B,1,0\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_ONE_STATION);
    files.push(("pathways.txt", PATHWAYS_SAME));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "PTH_014"),
                "PTH_014 üretilmemeli (aynı istasyon). Notices: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 9: STP_016 — two stops at the same coordinates → warning ─────────────

#[test]
fn stp_016_fires_for_stops_at_identical_coordinates() {
    const STOPS_SAME_COORD: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,Stop1,41.0,29.0\nS2,Stop2,41.0,29.0\n"; // S1 and S2 have the same coordinates

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_SAME_COORD);

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "STP_016"),
                "STP_016 olmalı. Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 10: STP_016 — stops at different coordinates are silent ──────────────

#[test]
fn stp_016_silent_for_stops_at_different_coordinates() {
    match run(&base_files()) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "STP_016"),
                "STP_016 üretilmemeli (S1 ve S2 farklı koordinat).",
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 10b: STP_016 — parent/child at the same coordinates is silent ─────────
// A child stop may share coordinates with its station (normal GTFS).
// STP_016 must not flag this pair as an FP.

#[test]
fn stp_016_silent_for_parent_child_at_identical_coordinates() {
    const STOPS_PARENT_CHILD: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          ST1,Station,41.0,29.0,1,\n\
          ST1-01,Platform,41.0,29.0,0,ST1\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_PARENT_CHILD);

    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| n.rule_id == "STP_016"),
            "STP_016 üretilmemeli (çocuk durak parent istasyonla aynı koordinatta).",
        ),
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 10c: TRN_017 — field_value modunda record_sub_id muaf ───────────────
// If the stop_times translation is matched by field_value, record_id/record_sub_id
// must be empty (Spec). TRN_010/TRN_017 must not fire in this mode; in record_id mode,
// only TRN_017 should fire for a missing record_sub_id.

#[test]
fn trn_017_silent_in_field_value_mode_but_fires_in_record_id_mode() {
    const TR_FIELD_VALUE: &[u8] =
        b"table_name,field_name,language,translation,record_id,record_sub_id,field_value\n\
          stop_times,stop_headsign,ja,Hedef,,,Headsign\n";
    const TR_RECORD_ID: &[u8] =
        b"table_name,field_name,language,translation,record_id,record_sub_id,field_value\n\
          stop_times,stop_headsign,ja,Hedef,T1,,\n";

    let mut files = base_files();
    files.push(("translations.txt", TR_FIELD_VALUE));
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| n.rule_id == "TRN_010"),
            "field_value modunda TRN_010 üretilmemeli.",
        ),
        _ => panic!("ValidateResult::Ok beklendi"),
    }

    let mut files = base_files();
    files.push(("translations.txt", TR_RECORD_ID));
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices.iter().any(|n| n.rule_id == "TRN_017")
                && !vr.notices.iter().any(|n| n.rule_id == "TRN_010"),
            "record_id modunda record_sub_id yoksa yalnız TRN_017 ateşlenmeli.",
        ),
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 10d: TRN_007 — translations in feed_lang are grouped into one summary ─

#[test]
fn trn_007_same_language_translations_aggregate_to_feed_summary() {
    const FEED_INFO: &[u8] =
        b"feed_publisher_name,feed_publisher_url,feed_lang\nP,http://x.example,ja\n";
    // Two ja translations (feed_lang=ja) → one feed-level TRN_007 instead of two per row.
    const TR_JA: &[u8] =
        b"table_name,field_name,language,translation,record_id,record_sub_id,field_value\n\
          stops,stop_name,ja,S1 Stop,S1,,\n\
          stops,stop_name,ja,S2 Stop,S2,,\n";
    let mut files = base_files();
    files.push(("feed_info.txt", FEED_INFO));
    files.push(("translations.txt", TR_JA));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let trn: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "TRN_007")
                .collect();
            assert_eq!(
                trn.len(),
                1,
                "aynı dildeki çeviriler tek feed-özetinde toplanmalı"
            );
            assert_eq!(
                trn[0].observed_value.as_deref(),
                Some("2"),
                "etkilenen satır sayısı 2"
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 11: PTH_012 + PTH_013 — inaccessible platform → warning ──────────────
// Station: STA → ENT (loc=2), MID (loc=3), PLT (loc=0).
// Pathway: ENT↔MID — PLT is unreachable from every entrance → PTH_012.
// PLT is also unreachable in accessible BFS → PTH_013 (no wheelchair path).

#[test]
fn pth_012_fires_when_entrance_cannot_reach_platform() {
    const STOPS_WITH_STATION: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,Stop1,41.0,29.0,,\n\
          S2,Stop2,41.1,29.1,,\n\
          STA,Station,41.05,29.05,1,\n\
          ENT,Entrance,41.05,29.05,2,STA\n\
          MID,Middle,41.05,29.05,3,STA\n\
          PLT,Platform,41.05,29.05,0,STA\n";
    // PW1: ENT↔MID — no pathway connection to PLT
    const PATHWAYS: &[u8] =
        b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional,traversal_time\n\
          PW1,ENT,MID,1,1,30\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_WITH_STATION);
    files.push(("pathways.txt", PATHWAYS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "PTH_012"),
                "PTH_012 olmalı. Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
            // Coverage information for PTH_013 must also be produced.
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "PTH_013"),
                "PTH_013 bilgi notu olmalı",
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 12: PTH_013 negative — silent when an accessible route exists ─────────
// ENT→PLT: max_slope=0.05 (≤0.08) AND min_width=1.0 (≥0.9) → accessible path exists.
// PTH_013 must not be produced; neither should PTH_012.

#[test]
fn pth_013_silent_when_accessible_path_exists() {
    const STOPS_ACCESSIBLE: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,Stop1,41.0,29.0,,\n\
          S2,Stop2,41.1,29.1,,\n\
          STA,Station,41.05,29.05,1,\n\
          ENT,Entrance,41.05,29.05,2,STA\n\
          PLT,Platform,41.05,29.05,0,STA\n";
    // PW1: ENT↔PLT, max_slope=0.05 ≤ 0.08, min_width=1.0 ≥ 0.9
    const PATHWAYS_ACCESSIBLE: &[u8] =
        b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional,traversal_time,max_slope,min_width\n\
          PW1,ENT,PLT,1,1,30,0.05,1.0\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_ACCESSIBLE);
    files.push(("pathways.txt", PATHWAYS_ACCESSIBLE));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "PTH_013"),
                "PTH_013 üretilmemeli (accessible path mevcut). Notices: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "PTH_012"),
                "PTH_012 üretilmemeli (PLT erişilebilir). Notices: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 13: PTH_015 — speed > 3.0 m/s → fires ────────────────────────────────
// length=300m, traversal_time=50s → speed=6.0 m/s > threshold (3.0) → PTH_015.

#[test]
fn pth_015_fires_when_speed_exceeds_3ms() {
    const PATHWAYS_HIGH_SPEED: &[u8] =
        b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional,traversal_time,length\n\
          PW1,S1,S2,1,0,50,300.0\n";

    let mut files = base_files();
    files.push(("pathways.txt", PATHWAYS_HIGH_SPEED));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "PTH_015"),
                "PTH_015 olmalı (hız=6.0 m/s). Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 14: PTH_015 — speed ≤ 3.0 m/s → silent ───────────────────────────────
// length=100m, traversal_time=60s → speed≈1.67 m/s ≤ threshold → no PTH_015.

#[test]
fn pth_015_silent_when_speed_within_limit() {
    const PATHWAYS_NORMAL_SPEED: &[u8] =
        b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional,traversal_time,length\n\
          PW1,S1,S2,1,0,60,100.0\n";

    let mut files = base_files();
    files.push(("pathways.txt", PATHWAYS_NORMAL_SPEED));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "PTH_015"),
                "PTH_015 üretilmemeli (hız≈1.67 m/s). Notices: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 16: R9 score calculation — critical notice produces priority_score > 0 ─
// STP_003 (Critical, base_effort=2) → visible in R9 and included in priority_score.

#[test]
fn r9_priority_score_positive_for_critical_notice() {
    const STOPS_BAD_LAT: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,999.0,29.0\nS2,Stop2,41.1,29.1\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_BAD_LAT);

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.reports.r9.items.is_empty(),
                "STP_003 (Kritik) mevcut — R9 en az 1 item içermeli",
            );
            assert!(
                vr.reports.r9.items.iter().any(|i| i.priority_score > 0.0),
                "En az 1 R9 item priority_score > 0 olmalı. Items: {:?}",
                vr.reports
                    .r9
                    .items
                    .iter()
                    .map(|i| (i.rule_id.as_str(), i.priority_score))
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 16b: PTH_019 — must fire when both directions use two ROWS ────────────
// #158: the rule counted pathway ROWS. In feeds with one row per direction between
// the same two stops, the count is 2 and the rule stayed silent even for a dead-end node.
// MobilityData says "only one incident LOCATION"; the measure is the neighbor count.

#[test]
fn pth_019_fires_when_one_neighbour_is_written_as_two_rows() {
    const STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,Stop1,41.0,29.0,,\n\
          S2,Stop2,41.1,29.1,,\n\
          STA1,Station1,41.2,29.2,1,\n\
          PLT_A,PlatformA,41.2,29.2,0,STA1\n\
          GN1,GenericNode1,41.2,29.21,3,STA1\n";
    // One neighbor (PLT_A), two rows — one outbound and one return.
    const PATHWAYS: &[u8] = b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\n\
          PW1,PLT_A,GN1,1,0\n\
          PW2,GN1,PLT_A,1,0\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files.push(("pathways.txt", PATHWAYS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "PTH_019"),
                "İki satır tek komşu demektir; PTH_019 ateşlemeli. Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 16c: PTH_019 — a node with two DIFFERENT neighbors must be silent ─────

#[test]
fn pth_019_silent_for_a_generic_node_with_two_neighbours() {
    const STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,Stop1,41.0,29.0,,\n\
          S2,Stop2,41.1,29.1,,\n\
          STA1,Station1,41.2,29.2,1,\n\
          PLT_A,PlatformA,41.2,29.2,0,STA1\n\
          PLT_B,PlatformB,41.2,29.22,0,STA1\n\
          GN1,GenericNode1,41.2,29.21,3,STA1\n";
    const PATHWAYS: &[u8] = b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\n\
          PW1,PLT_A,GN1,1,0\n\
          PW2,GN1,PLT_B,1,0\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files.push(("pathways.txt", PATHWAYS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "PTH_019"),
                "İki farklı komşu → çıkmaz değil. Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 16: PTH_019 — generic node with one pathway → fires ──────────────────
// GN1 (location_type=3) occurs in only 1 pathway → dead end → PTH_019.

#[test]
fn pth_019_fires_for_dangling_generic_node() {
    const STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,Stop1,41.0,29.0,,\n\
          S2,Stop2,41.1,29.1,,\n\
          STA1,Station1,41.2,29.2,1,\n\
          PLT_A,PlatformA,41.2,29.2,0,STA1\n\
          GN1,GenericNode1,41.2,29.21,3,STA1\n";
    const PATHWAYS: &[u8] = b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\n\
          PW1,PLT_A,GN1,1,0\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files.push(("pathways.txt", PATHWAYS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "PTH_019"),
                "PTH_019 olmalı (dangling generic node). Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 17: PTH_019 — generic node with two pathways → silent ────────────────
// GN1 is connected by both PLT_A→GN1 and GN1→PLT_B → bridge → no PTH_019.

#[test]
fn pth_019_silent_for_connected_generic_node() {
    const STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,Stop1,41.0,29.0,,\n\
          S2,Stop2,41.1,29.1,,\n\
          STA1,Station1,41.2,29.2,1,\n\
          PLT_A,PlatformA,41.2,29.2,0,STA1\n\
          PLT_B,PlatformB,41.2,29.25,0,STA1\n\
          GN1,GenericNode1,41.2,29.21,3,STA1\n";
    const PATHWAYS: &[u8] = b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\n\
          PW1,PLT_A,GN1,1,0\n\
          PW2,GN1,PLT_B,1,0\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files.push(("pathways.txt", PATHWAYS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "PTH_019"),
                "PTH_019 üretilmemeli (connected generic node). Notices: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 18: LVL_006 — elevator pathway lacks level_id → fires ─────────────────
// ELV_STOP is connected to an elevator but has no level_id → LVL_006.

#[test]
fn lvl_006_fires_when_elevator_stop_missing_level_id() {
    const STOPS: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station,level_id\n\
          S1,Stop1,41.0,29.0,,,\n\
          S2,Stop2,41.1,29.1,,,\n\
          STA1,Station1,41.2,29.2,1,,\n\
          PLT_A,PlatformA,41.2,29.2,0,STA1,L1\n\
          ELV_STOP,ElevatorStop,41.2,29.21,0,STA1,\n";
    const PATHWAYS: &[u8] = b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\n\
          PW1,PLT_A,ELV_STOP,5,1\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files.push(("pathways.txt", PATHWAYS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "LVL_006"),
                "LVL_006 olmalı (asansör stop level_id eksik). Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("Fatal hata"),
    }
}

// ── Test 19: LVL_006 — elevator pathway has level_id → silent ──────────────────
// Both PLT_A and PLT_B have level_id → no LVL_006.

#[test]
fn lvl_006_silent_when_elevator_stops_have_level_id() {
    const STOPS: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station,level_id\n\
          S1,Stop1,41.0,29.0,,,\n\
          S2,Stop2,41.1,29.1,,,\n\
          STA1,Station1,41.2,29.2,1,,\n\
          PLT_A,PlatformA,41.2,29.2,0,STA1,L0\n\
          PLT_B,PlatformB,41.2,29.25,0,STA1,L1\n";
    const PATHWAYS: &[u8] = b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\n\
          PW1,PLT_A,PLT_B,5,1\n";

    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files.push(("pathways.txt", PATHWAYS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "LVL_006"),
                "LVL_006 üretilmemeli (level_id dolu). Notices: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 20: XFL_019 — both routes.network_id and route_networks.txt → fires ──
// routes.txt has network_id AND route_networks.txt exists → XFL_019.

#[test]
fn xfl_019_fires_when_network_defined_in_both_files() {
    const ROUTES_WITH_NETWORK: &[u8] =
        b"route_id,agency_id,route_short_name,route_long_name,route_type,network_id\n\
          R1,A1,1,Route One,3,NET1\n";
    const ROUTE_NETWORKS: &[u8] = b"network_id,route_id\n\
          NET1,R1\n";

    let mut files = base_files();
    files[2] = ("routes.txt", ROUTES_WITH_NETWORK);
    files.push(("route_networks.txt", ROUTE_NETWORKS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "XFL_019"),
                "XFL_019 olmalı (çift ağ tanımı). Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

// ── Test 21: XFL_019 — only route_networks.txt exists → silent ─────────────────
// routes.txt has no network_id, while route_networks.txt exists → no XFL_019.

#[test]
fn xfl_019_silent_when_only_route_networks_file() {
    const ROUTE_NETWORKS: &[u8] = b"network_id,route_id\n\
          NET1,R1\n";

    let mut files = base_files();
    files.push(("route_networks.txt", ROUTE_NETWORKS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "XFL_019"),
                "XFL_019 üretilmemeli (sadece route_networks.txt). Notices: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        _ => panic!("ValidateResult::Ok beklendi"),
    }
}

#[test]
fn path_traversal_entries_rejected_and_root_file_intact() {
    // Traversal/nested entry names inside the ZIP must not replace root files.
    let evil: &[u8] =
        b"agency_id,agency_name,agency_url,agency_timezone\n9,EVIL_TRAVERSAL,http://evil.com,UTC\n";
    let mut files = base_files();
    files.extend([
        ("../agency.txt", evil),
        ("nested/agency.txt", evil),
        ("nested\\agency.txt", evil),
        ("/agency.txt", evil),
        ("C:\\agency.txt", evil),
    ]);

    let k1 = parse(&make_zip(&files), &ValidatorConfig::default())
        .expect("gecerli kok dosyalar mevcut oldugunda Ok donmeli");

    assert_eq!(
        k1.files.len(),
        6,
        "yalnizca kok dosyalar islenmeli; traversal girisleri degil",
    );
    for name in [
        "../agency.txt",
        "nested/agency.txt",
        "nested\\agency.txt",
        "/agency.txt",
        "C:\\agency.txt",
    ] {
        assert!(
            !k1.files.contains_key(name),
            "traversal girisi files'a girmemeli: {name}",
        );
    }

    let agency = k1
        .files
        .get("agency.txt")
        .expect("kok agency.txt islenmeli");
    let joined = agency
        .rows
        .iter()
        .flatten()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(",");
    assert!(
        joined.contains("Test"),
        "kok agency.txt icerigi korunmali: {joined}"
    );
    assert!(
        !joined.contains("EVIL_TRAVERSAL"),
        "poison icerik canonical dosyaya sizmamali: {joined}",
    );

    let arc024 = k1.notices.iter().filter(|n| n.rule_id == "ARC_024").count();
    assert_eq!(
        arc024, 5,
        "5 traversal .txt girisi icin ARC_024 beklenir, bulunan: {arc024}",
    );
}

#[test]
fn nested_zip_is_reported_in_subdirectories_too() {
    // Korpus 13'te olculdu: bes feed (tdg-83019 · tld-768_1 · mdb-3340 · mdb-657 · tld-752)
    // carries its entire GTFS in a nested ZIP in a SUBDIRECTORY. Previously ARC_023 only saw the root
    // dizini goruyordu; o feed'lerde tek cikti "zorunlu dosya eksik" oluyor, SEBEBI hicbir
    // and the reason was not visible in any finding. Location does not change the rule's verdict.
    let inner: &[u8] =
        b"PK\x05\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";
    let mut files = base_files();
    files.extend([("root.zip", inner), ("GTFS_20250111/gtfs_data.zip", inner)]);

    let k1 =
        parse(&make_zip(&files), &ValidatorConfig::default()).expect("kok GTFS dosyalari mevcut");

    let found: Vec<&str> = k1
        .notices
        .iter()
        .filter(|n| n.rule_id == "ARC_023")
        .filter_map(|n| n.entity_id.as_deref())
        .collect();
    assert_eq!(
        found.len(),
        2,
        "kok VE alt dizindeki nested ZIP icin ARC_023 beklenir, bulunan: {found:?}",
    );
    assert!(
        found
            .iter()
            .any(|f| f.contains("GTFS_20250111/gtfs_data.zip")),
        "alt dizindeki nested ZIP tam yoluyla raporlanmali: {found:?}",
    );
}

#[test]
fn gtfs_named_file_with_wrong_extension_is_reported_in_subdirectories() {
    // Corpus 13: mdb-3434 and mdb-3135 carry their entire GTFS in a subdirectory with a `.csv` extension.
    // Previously the only output was ARC_004 ("required file missing"), while the files' presence THERE
    // was not visible in any finding. OTHER files in the subdirectory must remain silent — reporting a repo's
    // zip'inin LICENSE/README'sini raporlamak gurultudur.
    let blob: &[u8] = b"x\n";
    let mut files = base_files();
    files.extend([
        ("sub/agency.csv", blob),
        ("sub/stop_times.csv", blob),
        ("sub/LICENSE", blob),
        ("sub/README.md", blob),
        ("sub/lib/main.dart", blob),
    ]);

    let k1 =
        parse(&make_zip(&files), &ValidatorConfig::default()).expect("kok GTFS dosyalari mevcut");

    let found: Vec<&str> = k1
        .notices
        .iter()
        .filter(|n| n.rule_id == "ARC_007")
        .filter_map(|n| n.entity_id.as_deref())
        .collect();
    assert!(
        found.contains(&"sub/agency.csv") && found.contains(&"sub/stop_times.csv"),
        "alt dizindeki GTFS-adli yanlis uzantili dosyalar ARC_007 almali: {found:?}",
    );
    for quiet in ["sub/LICENSE", "sub/README.md", "sub/lib/main.dart"] {
        assert!(
            !found.contains(&quiet),
            "GTFS adi tasimayan alt dizin dosyasi sessiz kalmali: {quiet} — {found:?}",
        );
    }
}

/// Zipping the folder instead of its files hides the feed from every consumer that looks at the
/// root: one critical finding blocks it. We read all of it, so nothing is "incomplete".
#[test]
fn arc024_blocks_a_feed_in_a_folder_but_not_one_with_a_stray_copy() {
    let result = |files: Vec<(String, Vec<u8>)>| {
        let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r
    };
    let feed = |folder: &str| -> Vec<(String, Vec<u8>)> {
        base_files().into_iter().map(|(n, b)| (format!("{folder}{n}"), b.to_vec())).collect()
    };
    let found = |r: &gtfs_core::ValidationResult| -> Vec<gtfs_core::Notice> {
        r.notices.iter().filter(|n| n.rule_id == "ARC_024").cloned().collect()
    };
    let plain = result(feed(""));
    assert!(found(&plain).is_empty() && plain.reports.r1.publishable);
    assert_eq!(plain.reports.r5.pub_score, 100.0);

    // Only the `.txt` files are counted.
    let mut with_readme = feed("GTFS/");
    with_readme.push(("GTFS/readme.pdf".into(), b"x".to_vec()));
    let wrapped = result(with_readme);
    let n = &found(&wrapped)[..];
    let files = base_files().len().to_string();
    assert_eq!(n.len(), 1);
    assert_eq!((n[0].severity, n[0].entity_type), (gtfs_core::Severity::Kritik, gtfs_core::EntityType::Feed));
    for (key, value) in [("message_variant", "wrapped_feed"), ("folder", "GTFS"), ("affected_files", files.as_str())] {
        assert_eq!(detail(&n[0], key).as_deref(), Some(value), "{key}");
    }
    assert!(n[0].remediation.starts_with("Zip the files themselves"), "{}", n[0].remediation);
    assert_eq!(wrapped.status, gtfs_core::ValidationStatus::Partial);
    let r1 = &wrapped.reports.r1;
    assert_eq!((r1.publishable, r1.coverage_complete, &r1.blocker_notice_ids), (false, true, &vec![n[0].id.clone()]));
    assert!(wrapped.reports.r5.pub_score < 100.0);

    // The same feed at the root with an old copy of one file: a hint, nothing is lost.
    let mut files = feed("");
    files.push(("old/stops.txt".into(), b"stop_id,stop_name,stop_lat,stop_lon\nS9,Old,41,29\n".to_vec()));
    let stray = result(files);
    let n = found(&stray);
    assert_eq!((n.len(), n[0].severity, n[0].file.as_deref()), (1, gtfs_core::Severity::Orta, Some("old/stops.txt")));
    assert_eq!(detail(&n[0], "message_variant").as_deref(), Some("stray_file"));
    assert!(n[0].remediation.ends_with("otherwise delete it."), "{}", n[0].remediation);
    assert_eq!(stray.status, plain.status);
    assert!(stray.reports.r1.publishable && stray.reports.r1.coverage_complete);
    assert_eq!(stray.reports.r5.pub_score, 100.0);

    // Two folders: the root is unknown, ARC_004 blocks and the files stay hints.
    let mut files = feed("a/");
    files.push(("b/stops.txt".into(), b"stop_id\nS9\n".to_vec()));
    let split = result(files);
    assert!(found(&split).len() > 1 && found(&split).iter().all(|n| n.severity == gtfs_core::Severity::Orta));
    assert!(found(&split).iter().all(|n| n.details.is_none() && n.remediation.starts_with("Move the file")));
    assert!(split.notices.iter().any(|n| n.rule_id == "ARC_004"));
    assert!(!split.reports.r1.publishable && !split.reports.r1.coverage_complete);
    // One required file missing at the root and present in a folder: still not a stray copy.
    let mut files = feed("");
    files.iter_mut().find(|(n, _)| n == "stops.txt").unwrap().0 = "x/stops.txt".into();
    let split = result(files);
    assert_eq!(split.status, gtfs_core::ValidationStatus::Partial);
    assert!(!split.partial.unwrap().root_structural_errors.is_empty());
}

#[test]
fn wrapped_feed_streams_stop_times_instead_of_reading_it_as_empty() {
    // 13th corpus run: K1 strips the root prefix from the wrapped feed and processes the file as
    // `stop_times.txt`, but K2 reopens large files from the ZIP as streams and
    // `by_name("stop_times.txt")` found NOTHING in the wrapped archive. The file was silently
    // treated as empty, so in all 44 of the 44 feeds that triggered ARC_024, not a single STM_*
    // rule fired; moreover every stop appeared to have "no trip passing through it", producing
    // an STP_020 FP (678 findings in mdb-3459).
    let wrapped: Vec<(String, &[u8])> = base_files()
        .into_iter()
        .map(|(name, body)| (format!("GTFS/{name}"), body))
        .collect();
    let files: Vec<(&str, &[u8])> = wrapped.iter().map(|(n, b)| (n.as_str(), *b)).collect();

    let k1 = parse(&make_zip(&files), &ValidatorConfig::default()).expect("sarili feed acilmali");

    let st = k1
        .files
        .get("stop_times.txt")
        .expect("kok oneki dusulmus adla islenmeli");
    assert_eq!(
        st.zip_entry_name.as_deref(),
        Some("GTFS/stop_times.txt"),
        "K2'nin ZIP'i yeniden acabilmesi icin GERCEK girdi adi tasinmali",
    );

    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("sarili feed fatal olmamali")
    };
    // If stop_times was actually read, the stops are USED; if it was not, STP_020
    // ("stop with no trip passing through it") would fire for every stop.
    let stp020 = vr.notices.iter().filter(|n| n.rule_id == "STP_020").count();
    assert_eq!(
        stp020, 0,
        "sarili feed'de stop_times okunmali; STP_020 atesliyorsa stream yolu yine kor",
    );
    // Treating the file as empty also incorrectly triggered ARC_035 (Critical·Spec = publication blocker).
    assert!(
        !vr.notices.iter().any(|n| n.rule_id == "ARC_035"),
        "dolu bir stop_times.txt ARC_035 uretmemeli",
    );
}

#[test]
fn empty_required_file_is_spec_critical_while_empty_optional_stays_informational() {
    // 13th corpus run: the "does the required file exist?" test checked only the file's PRESENCE.
    // 0 baytlik bir stop_times.txt "mevcut" sayilip yayin kapisindan geciyordu — en az
    // In 32 feeds a required file was empty, and five (mdb-1817 · mdb-342 · mdb-3181 · mdb-3459 ·
    // mdb-1819) received a PUBLICATION SCORE of 100.0. Deleting the file produced ARC_004, while
    // emptying it went unpenalized.
    let empty_stops: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n";
    // NOTE: the optional side was built with `frequencies.txt`. A header-only `shapes.txt`
    // bugun HIC ARC_009 uretmiyor (k2/shapes.rs kolu `raw_text.is_some()` istiyor, kucuk
    // does not enter the shapes stream path) — a separate, smaller gap outside this test's scope.
    let empty_freq: &[u8] = b"trip_id,start_time,end_time,headway_secs\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stops.txt");
    files.push(("stops.txt", empty_stops));
    files.push(("frequencies.txt", empty_freq));

    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal olmamali")
    };

    let arc035: Vec<&str> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "ARC_035")
        .filter_map(|n| n.entity_id.as_deref())
        .collect();
    assert_eq!(
        arc035,
        vec!["stops.txt"],
        "bos ZORUNLU dosya ARC_035 almali: {arc035:?}"
    );

    let arc009: Vec<&str> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "ARC_009")
        .filter_map(|n| n.entity_id.as_deref())
        .collect();
    assert!(
        arc009.contains(&"frequencies.txt") && !arc009.contains(&"stops.txt"),
        "bos OPSIYONEL dosya ARC_009'da kalmali, zorunlu olan ARC_035'e gecmeli: {arc009:?}",
    );
}

#[test]
fn header_only_stream_files_are_not_silently_treated_as_present() {
    // For the four files in the `is_zip_stream` list (stop_times · shapes · trips ·
    // calendar_dates), K1 reads ONLY the header and K2 streams the body. K1's own
    // empty-file check requires `!stream_mode`, so it does not inspect these four; the
    // corresponding check must exist in K2. Measured on 2026-08-31: only `stop_times.txt`
    // dogru davraniyordu.
    //   · shapes.txt  → the K2 branch required `raw_text.is_some()`, but for is_zip_stream
    //                   files raw_text is ALWAYS None → the branch was DEAD CODE.
    //   · trips.txt   → no corresponding branch had been written (and trips is REQUIRED → ARC_035).
    // Note: the 0-byte case was already caught by K1's `records.is_empty()` branch;
    // gorunmeyen tam olarak "baslik var, veri yok" araligiydi.
    let mut files = base_files();
    files.push((
        "shapes.txt",
        &b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n"[..],
    ));
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal olmamali")
    };
    assert!(
        vr.notices
            .iter()
            .any(|n| n.rule_id == "ARC_009" && n.file.as_deref() == Some("shapes.txt")),
        "baslik-only shapes.txt ARC_009 uretmeli (opsiyonel dosya → Bilgi)",
    );

    let mut files = base_files();
    files.retain(|(n, _)| *n != "trips.txt");
    files.push(("trips.txt", &b"route_id,service_id,trip_id\n"[..]));
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal olmamali")
    };
    assert!(
        vr.notices
            .iter()
            .any(|n| n.rule_id == "ARC_035" && n.file.as_deref() == Some("trips.txt")),
        "baslik-only trips.txt ARC_035 uretmeli (ZORUNLU dosya → Kritik·Spec)",
    );
}

#[test]
fn empty_calendar_dates_stays_suppressed_only_while_calendar_txt_carries_the_service() {
    // Conditional pair tolerance: an empty calendar_dates.txt is a false positive when calendar.txt
    // defines service. But suppression must not apply when calendar.txt is ABSENT — otherwise
    // "hic servis tanimi yok" hali sessizce gecerdi.
    let empty_cd: &[u8] = b"service_id,date,exception_type\n";

    let mut with_calendar = base_files();
    with_calendar.push(("calendar_dates.txt", empty_cd));
    let ValidateResult::Ok(vr) = run(&with_calendar) else {
        panic!("fatal olmamali")
    };
    assert!(
        !vr.notices
            .iter()
            .any(|n| n.rule_id == "ARC_009" && n.file.as_deref() == Some("calendar_dates.txt")),
        "calendar.txt servisi tasirken bos calendar_dates.txt bastirilmali",
    );

    let mut without_calendar = base_files();
    without_calendar.retain(|(n, _)| *n != "calendar.txt");
    without_calendar.push(("calendar_dates.txt", empty_cd));
    let ValidateResult::Ok(vr) = run(&without_calendar) else {
        panic!("fatal olmamali")
    };
    assert!(
        vr.notices
            .iter()
            .any(|n| n.rule_id == "ARC_009" && n.file.as_deref() == Some("calendar_dates.txt")),
        "calendar.txt yokken bos calendar_dates.txt SUSMAMALI",
    );
}

#[test]
fn empty_required_file_alone_blocks_publication() {
    // This is the ONLY REAL justification for ARC_035, and the corpus had no pure example:
    // agency/stops/routes/calendar are FULL, while only trips.txt and stop_times.txt are
    // header-only. Because those two files took the `is_zip_stream` path, the old code did not
    // even emit ARC_009 — the feed was marked `publishable` without producing a single finding.
    // sayiliyordu. (55 feed'lik dogrulama orneklemindeki 10 ARC_035 feed'inin
    // all already had an STP_018 or ARC_025 blocker, so this rule did not turn the gate there
    // cevirmiyor; ceviren yer tam olarak burasi.)
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", ROUTES),
        ("calendar.txt", CALENDAR),
        ("trips.txt", &b"route_id,service_id,trip_id\n"[..]),
        (
            "stop_times.txt",
            &b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n"[..],
        ),
    ];
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal olmamali")
    };

    let blockers: Vec<&str> = vr
        .reports
        .r1
        .blocker_notice_ids
        .iter()
        .filter_map(|id| vr.notices.iter().find(|n| &n.id == id))
        .map(|n| n.rule_id.as_str())
        .collect();
    assert!(
        !vr.reports.r1.publishable,
        "bos zorunlu dosyali feed yayina uygun sayilmamali",
    );
    assert!(
        blockers.iter().all(|r| *r == "ARC_035"),
        "bu vakada TEK engel ARC_035 olmali (baska engel varsa test kendi iddiasini olcmuyor): {blockers:?}",
    );
    assert_eq!(
        blockers.len(),
        2,
        "trips.txt + stop_times.txt icin iki engel: {blockers:?}"
    );
}

// ── ARC_025: required column absent from the header (header-level) ───────────

#[test]
fn missing_required_column_produces_arc_025() {
    // The required 'agency_name' column is absent from agency.txt's header → ARC_025 (once per file).
    let bad_agency: &[u8] = b"agency_id,agency_url,agency_timezone\n1,http://test.example,UTC\n";
    let mut files = base_files();
    files[0] = ("agency.txt", bad_agency);
    let k1 = parse(&make_zip(&files), &ValidatorConfig::default())
        .expect("gecerli kok dosyalar Ok donmeli");

    let arc025_name = k1
        .notices
        .iter()
        .filter(|n| n.rule_id == "ARC_025" && n.field.as_deref() == Some("agency_name"))
        .count();
    assert_eq!(
        arc025_name, 1,
        "agency_name sutunu basligta yok → 1 ARC_025, bulunan: {arc025_name}",
    );

    // ARC_025 must NOT fire for an existing column (agency_url) — that is a value-empty issue (K2 group rule).
    assert!(
        !k1.notices
            .iter()
            .any(|n| n.rule_id == "ARC_025" && n.field.as_deref() == Some("agency_url")),
        "mevcut sutun icin ARC_025 cikmamali",
    );
}

#[test]
fn complete_headers_produce_no_arc_025() {
    // base_files contains all required columns → no ARC_025 should be emitted.
    let k1 = parse(&make_zip(&base_files()), &ValidatorConfig::default())
        .expect("gecerli kok dosyalar Ok donmeli");
    let arc025 = k1.notices.iter().filter(|n| n.rule_id == "ARC_025").count();
    assert_eq!(
        arc025, 0,
        "tam basliklarda ARC_025 cikmamali, bulunan: {arc025}"
    );
}

// ── XFL_027: route-level contactless EMV precedence information ────────────────
// Shared setup: 1 route (R1, 2 stops), contactless fare_media(type=3) + fare_product.
// routes.txt (cemv/network) + fare_leg_rules + networks vary by scenario.
fn cemv_base() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\nA1,T,http://t.co,UTC\n" as &[u8]),
        ("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\nS1,S1,40.0,-73.0\nS2,S2,40.1,-73.1\n"),
        ("trips.txt", b"route_id,service_id,trip_id\nR1,SVC,T1\n"),
        ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n"),
        ("calendar.txt", b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nSVC,1,1,1,1,1,0,0,20250101,20261231\n"),
        ("fare_media.txt", b"fare_media_id,fare_media_name,fare_media_type\nemv,Contactless,3\n"),
        ("fare_products.txt", b"fare_product_id,fare_product_name,amount,currency,fare_media_id\np_emv,EMV,2.00,USD,emv\n"),
    ]
}

#[test]
fn xfl027_route_cemv2_with_global_contactless() {
    // R1 cemv_support=2 (unsupported) but the leg rule is GLOBAL (no network/area) → every route is covered → conflict.
    let mut files = cemv_base();
    files.push((
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_type,cemv_support\nR1,A1,1,3,2\n",
    ));
    files.push((
        "fare_leg_rules.txt",
        b"leg_group_id,fare_product_id\nlg1,p_emv\n",
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices.iter().any(|n| n.rule_id == "XFL_027"),
            "XFL_027 bekleniyor (cemv=2 + global contactless). Cikan: {:?}",
            vr.notices
                .iter()
                .map(|n| n.rule_id.as_str())
                .collect::<Vec<_>>()
        ),
        other => panic!("Ok bekleniyordu: {other:?}"),
    }
}

#[test]
fn xfl026_route_cemv1_network_mismatch_is_not_reported() {
    // cEMV=1 alone does not require evidence of Fares v2; XFL_026 is no longer produced.
    let mut files = cemv_base();
    files.push((
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_type,network_id,cemv_support\nR1,A1,1,3,N1,1\n",
    ));
    files.push(("networks.txt", b"network_id,network_name\nN1,N1\nN2,N2\n"));
    files.push((
        "fare_leg_rules.txt",
        b"leg_group_id,fare_product_id,network_id\nlg1,p_emv,N2\n",
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| n.rule_id == "XFL_026"),
            "XFL_026 üretilmemeli. Cikan: {:?}",
            vr.notices
                .iter()
                .map(|n| n.rule_id.as_str())
                .collect::<Vec<_>>()
        ),
        other => panic!("Ok bekleniyordu: {other:?}"),
    }
}

#[test]
fn xfl_019_fires_when_networks_file_is_present() {
    let mut files = base_files();
    files[2] = (
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_long_name,route_type,network_id\nR1,A1,1,Route One,3,N1\n",
    );
    files.push(("networks.txt", b"network_id,network_name\nN1,Network\n"));
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(has(&vr, "XFL_019")),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn xfl026_silent_when_route_coverage_unresolvable() {
    // R1 cemv=1, network_id EMPTY; contactless leg rule is network-based → route coverage cannot be resolved → FP guard stays silent.
    let mut files = cemv_base();
    files.push((
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_type,cemv_support\nR1,A1,1,3,1\n",
    ));
    files.push(("networks.txt", b"network_id,network_name\nN1,N1\n"));
    files.push((
        "fare_leg_rules.txt",
        b"leg_group_id,fare_product_id,network_id\nlg1,p_emv,N1\n",
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let ids: Vec<&str> = vr.notices.iter().map(|n| n.rule_id.as_str()).collect();
            assert!(
                !ids.contains(&"XFL_026") && !ids.contains(&"XFL_027"),
                "FP guard susmali (network/area cozulemez). Cikan: {ids:?}"
            );
        }
        other => panic!("Ok bekleniyordu: {other:?}"),
    }
}

// ── ARC_029: decompression guard (zip bomb) end to end ─────────────────────────
// The #46 guard is unit-tested at GuardedReader level (decompress_guard.rs), but no test
// verified wiring it through validate_bytes with DEFAULT_DECOMPRESSION_LIMITS. These tests
// prove ARC_029's two distinct read_fatal call sites: the zip-stream path
// (stop_times/trips/calendar_dates) and the read_to_end path (other .txt files).
//
// Trigger condition (DEFAULT): entry_decompressed > ratio_floor (16 MiB) AND
// entry_decompressed > 80 × entry_compressed. Zero bytes compress at roughly 1000:1.
const BOMB_DECOMPRESSED: usize = 24 * 1024 * 1024; // above the 16 MiB ratio_floor

fn bomb_payload() -> Vec<u8> {
    vec![b'\n'; BOMB_DECOMPRESSED]
}

fn assert_decompression_limit(result: ValidateResult, ctx: &str) {
    match result {
        ValidateResult::Fatal(e) => assert_eq!(
            e.code,
            FatalCode::DecompressionLimit,
            "{ctx}: beklenen DecompressionLimit, alınan {:?} ({})",
            e.code,
            e.message,
        ),
        other => panic!("{ctx}: Fatal(DecompressionLimit) beklendi, alınan: {other:?}"),
    }
}

#[test]
fn arc029_zip_bomb_in_streamed_file_returns_fatal_decompression_limit() {
    let bomb = bomb_payload();
    let mut files = base_files();
    // stop_times.txt = #38 zip-stream path (k1_parse.rs read_fatal call site 1)
    files.retain(|(n, _)| *n != "stop_times.txt");
    files.push(("stop_times.txt", &bomb));
    let zip = make_zip(&files);
    assert_decompression_limit(
        validate_bytes(&zip, &ValidatorConfig::default(), TODAY),
        "stop_times.txt (zip-stream yolu)",
    );
}

#[test]
fn arc029_zip_bomb_in_buffered_file_returns_fatal_decompression_limit() {
    let bomb = bomb_payload();
    let mut files = base_files();
    // shapes.txt = read_to_end path (k1_parse.rs read_fatal call site 2)
    files.push(("shapes.txt", &bomb));
    let zip = make_zip(&files);
    assert_decompression_limit(
        validate_bytes(&zip, &ValidatorConfig::default(), TODAY),
        "shapes.txt (read_to_end yolu)",
    );
}

#[test]
fn arc029_legitimate_small_high_ratio_file_does_not_trip_guard() {
    // FP guard: a legitimate highly compressed file BELOW ratio_floor is not a bomb.
    // (The "legitimate-high-ratio" risk identified by an external participant when #46 closed.)
    let small_high_ratio = vec![b'\n'; 1024 * 1024]; // 1 MiB << 16 MiB floor, oran ~1000:1
    let mut files = base_files();
    files.push(("shapes.txt", &small_high_ratio));
    let zip = make_zip(&files);
    match validate_bytes(&zip, &ValidatorConfig::default(), TODAY) {
        ValidateResult::Fatal(e) => panic!(
            "Meşru yüksek-oranlı küçük dosya guard'ı tetiklememeli, alınan: {:?} ({})",
            e.code, e.message,
        ),
        ValidateResult::Ok(_) => {}
    }
}

// ── Determinism gate ──────────────────────────────────────────────────────────
// Same feed, same `today` → EXACTLY the same output. This guarantee did NOT EXIST until
// 2026-07-27: notice contents and IDs changed between runs because emission order depended
// on HashMap iteration, and dedup selected its keep-first representative from that order
// (829 records varied in VBB). Golden comparisons and A/B measurements were therefore unreliable.
#[test]
fn same_feed_twice_produces_identical_output() {
    // Contains patterns that trigger nondeterminism: a REPEATED stop in one trip (OPR_007),
    // multiple shapes (SHP/GEO families), and multiple route+service combinations (OPR_001/003/024).
    let shapes = b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
        S1,41.0,29.0,1\nS1,41.0,29.0,2\nS1,41.5,29.5,3\n\
        S2,40.0,28.0,1\nS2,40.0,28.0,2\nS2,40.9,28.9,3\n\
        S3,39.0,27.0,1\nS3,39.0,27.0,2\nS3,39.8,27.8,3\n" as &[u8];
    let routes =
        b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR2,1,102,3\nR3,1,103,3\n"
            as &[u8];
    let trips = b"route_id,service_id,trip_id,shape_id\n\
        R1,SVC1,T1,S1\nR2,SVC1,T2,S2\nR3,SVC1,T3,S3\n" as &[u8];
    // T1: stop S1 appears twice, with another stop between → OPR_007 candidate (multiple repeats possible)
    let stop_times = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
        T1,08:00:00,08:00:00,S1,1\nT1,08:05:00,08:05:00,S2,2\nT1,08:10:00,08:10:00,S1,3\n\
        T2,09:00:00,09:00:00,S1,1\nT2,09:30:00,09:30:00,S2,2\n\
        T3,10:00:00,10:00:00,S2,1\nT3,10:30:00,10:30:00,S1,2\n" as &[u8];

    let mut files = base_files();
    files.retain(|(n, _)| *n != "trips.txt" && *n != "stop_times.txt" && *n != "routes.txt");
    files.push(("routes.txt", routes));
    files.push(("trips.txt", trips));
    files.push(("stop_times.txt", stop_times));
    files.push(("shapes.txt", shapes));
    let zip = make_zip(&files);

    // Scope: FULLY SERIALIZED JSON — everything, not only notice fields, including `Notice.details`,
    // `NameIndex`, and `capped_totals`. This was NOT possible until 2026-07-31: those fields were
    // `HashMap`s and serde wrote keys in a different order on each run, so bytes differed despite
    // identical content. All were changed to `BTreeMap`; this gate protects that gain.
    // Weakening it by narrowing the comparison to a field subset would silently lose the guarantee.
    let render = || match validate_bytes(&zip, &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => {
            serde_json::to_string(&vr).expect("ValidationResult serialize edilebilmeli")
        }
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    };

    // Repetition within the SAME PROCESS: because each HashMap instance gets its own seed in Rust,
    // this is a stricter gate than running in separate processes.
    let first = render();
    for run in 2..=4 {
        let cur = render();
        if cur != first {
            // Show the first divergence: printing the full JSON would be unreadable.
            let at = first
                .bytes()
                .zip(cur.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(first.len().min(cur.len()));
            let lo = at.saturating_sub(80);
            panic!(
                "çıktı deterministik değil ({run}. koşu, {at}. bayt):\n  1. koşu: …{}…\n  {run}. koşu: …{}…",
                &first[lo..(at + 80).min(first.len())],
                &cur[lo..(at + 80).min(cur.len())],
            );
        }
    }
}

// ── STM_015/016: Flex guard and first/last stop scope ──────────────────────────
// The Spec says "Forbidden when start_pickup_drop_off_window or
// end_pickup_drop_off_window are defined" for arrival_time/departure_time. A missing time
// field on a Flex trip is NOT a violation; it is expected. Without the guard, these two
// rules would produce a false positive for every Flex trip.

#[test]
fn stm015_016_silent_for_flex_pickup_drop_off_window() {
    static FLEX_STOP_TIMES: &[u8] =
        b"trip_id,stop_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window\n\
          T1,S1,1,08:00:00,12:00:00\nT1,S2,2,08:00:00,12:00:00\n";
    let mut files = base_files();
    files[4] = ("stop_times.txt", FLEX_STOP_TIMES);

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let hits: Vec<&str> = vr
                .notices
                .iter()
                .map(|n| n.rule_id.as_str())
                .filter(|id| *id == "STM_015" || *id == "STM_016")
                .collect();
            assert!(
                hits.is_empty(),
                "Flex pencereli seferde STM_015/016 üretilmemeli, çıkanlar: {hits:?}",
            );
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn stm015_016_cover_arrival_only_departure_left_to_stm034() {
    // The first stop has arrival but no departure → NOT STM_015 (the Spec does not require
    // departure); STM_034 ("only one defined") already covers this case.
    // The last stop has departure but no arrival → STM_016 (the Spec requires arrival).
    static EDGE_STOP_TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,,S1,1\nT1,,08:10:00,S2,2\n";
    let mut files = base_files();
    files[4] = ("stop_times.txt", EDGE_STOP_TIMES);

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let ids: Vec<&str> = vr.notices.iter().map(|n| n.rule_id.as_str()).collect();
            assert!(
                !ids.contains(&"STM_015"),
                "ilk durakta arrival var → STM_015 olmamalı: {ids:?}"
            );
            assert!(
                ids.contains(&"STM_016"),
                "son durakta arrival yok → STM_016 bekleniyor: {ids:?}"
            );
            assert!(
                ids.contains(&"STM_034"),
                "departure tarafını STM_034 karşılamalı: {ids:?}"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn stm015_016_carry_edge_stop_and_neighbour_time() {
    // The planner cards show each edge stop and its two adjacent actual rows. The existing
    // nearest-timed-neighbor keys remain unchanged for compatibility.
    static EDGE_STOP_TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT1,,08:20:00,S3,3\n";
    let mut files = base_files();
    files[4] = ("stop_times.txt", EDGE_STOP_TIMES);

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert_eq!(
                vr.notices.iter().filter(|n| n.rule_id == "STM_015").count(),
                1,
                "details enrichment must not change the STM_015 notice count"
            );
            assert_eq!(
                vr.notices.iter().filter(|n| n.rule_id == "STM_016").count(),
                1,
                "details enrichment must not change the STM_016 notice count"
            );
            let detail = |rule: &str, key: &str| {
                vr.notices
                    .iter()
                    .find(|n| n.rule_id == rule)
                    .and_then(|n| n.details.as_ref())
                    .and_then(|d| d.get(key).cloned())
            };
            assert_eq!(detail("STM_015", "stop_id").as_deref(), Some("S1"));
            assert_eq!(detail("STM_015", "departure").as_deref(), Some("08:00:00"));
            assert_eq!(detail("STM_015", "next_stop_id").as_deref(), Some("S2"));
            assert_eq!(detail("STM_015", "next_time").as_deref(), Some("08:10:00"));
            assert_eq!(detail("STM_015", "stop_sequence").as_deref(), Some("1"));
            assert_eq!(
                detail("STM_015", "following_stop_id").as_deref(),
                Some("S2")
            );
            assert_eq!(
                detail("STM_015", "following_stop_sequence").as_deref(),
                Some("2")
            );
            assert_eq!(
                detail("STM_015", "following_arrival").as_deref(),
                Some("08:10:00")
            );
            assert_eq!(
                detail("STM_015", "following_departure").as_deref(),
                Some("08:10:00")
            );
            assert_eq!(
                detail("STM_015", "following2_stop_id").as_deref(),
                Some("S3")
            );
            assert_eq!(
                detail("STM_015", "following2_stop_sequence").as_deref(),
                Some("3")
            );
            assert_eq!(
                detail("STM_015", "following2_departure").as_deref(),
                Some("08:20:00")
            );
            assert_eq!(detail("STM_016", "stop_id").as_deref(), Some("S3"));
            assert_eq!(detail("STM_016", "prev_stop_id").as_deref(), Some("S2"));
            assert_eq!(detail("STM_016", "prev_time").as_deref(), Some("08:10:00"));
            assert_eq!(detail("STM_016", "stop_sequence").as_deref(), Some("3"));
            assert_eq!(
                detail("STM_016", "preceding_stop_id").as_deref(),
                Some("S2")
            );
            assert_eq!(
                detail("STM_016", "preceding_stop_sequence").as_deref(),
                Some("2")
            );
            assert_eq!(
                detail("STM_016", "preceding_arrival").as_deref(),
                Some("08:10:00")
            );
            assert_eq!(
                detail("STM_016", "preceding_departure").as_deref(),
                Some("08:10:00")
            );
            assert_eq!(
                detail("STM_016", "preceding2_stop_id").as_deref(),
                Some("S1")
            );
            assert_eq!(
                detail("STM_016", "preceding2_stop_sequence").as_deref(),
                Some("1")
            );
            assert_eq!(
                detail("STM_016", "preceding2_departure").as_deref(),
                Some("08:00:00")
            );
            assert_eq!(detail("STM_015", "stop_count").as_deref(), Some("3"));
            assert_eq!(detail("STM_015", "timed_stops").as_deref(), Some("3"));
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn stm008_carries_previous_and_next_stop_times() {
    // In the backward-time segment, the planner also shows the previous and next stop times.
    static BACKWARDS: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,07:50:00,07:50:00,S0,1\nT1,08:00:00,08:00:00,S1,2\nT1,07:55:00,07:55:00,S2,3\nT1,08:20:00,08:20:00,S3,4\n";
    let mut files = base_files();
    files[4] = ("stop_times.txt", BACKWARDS);

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let d = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "STM_008")
                .and_then(|n| n.details.clone())
                .expect("STM_008 ayrıntısı bekleniyor");
            assert_eq!(d.get("prev_stop_id").map(String::as_str), Some("S0"));
            assert_eq!(d.get("prev_time").map(String::as_str), Some("07:50:00"));
            assert_eq!(d.get("next_stop_id").map(String::as_str), Some("S3"));
            assert_eq!(d.get("next_time").map(String::as_str), Some("08:20:00"));
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn trip_level_time_rules_carry_the_stops_to_fix() {
    // The planner card identifies the bad location by stop name: STM_028/029 use the trip's
    // endpoint stops, STM_045 uses the stop whose departure exceeds the window, and STM_021
    // uses the two stops at the same location.
    fn details_of(files: &[(&str, &[u8])], rule: &str) -> gtfs_core::NoticeDetails {
        match run(files) {
            ValidateResult::Ok(vr) => vr
                .notices
                .iter()
                .find(|n| n.rule_id == rule)
                .and_then(|n| n.details.clone())
                .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor")),
            other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
        }
    }
    let get = |d: &gtfs_core::NoticeDetails, k: &str| d.get(k).cloned();

    static SHORT: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:00:30,08:00:30,S2,2\n";
    let mut files = base_files();
    files[4] = ("stop_times.txt", SHORT);
    let d = details_of(&files, "STM_029");
    assert_eq!(get(&d, "first_stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "first_departure").as_deref(), Some("08:00:00"));
    assert_eq!(get(&d, "last_stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "last_arrival").as_deref(), Some("08:00:30"));

    static LONG: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,01:00:00,01:00:00,S1,1\nT1,26:00:00,26:00:00,S2,2\n";
    files[4] = ("stop_times.txt", LONG);
    let d = details_of(&files, "STM_028");
    assert_eq!(get(&d, "first_stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "last_arrival").as_deref(), Some("26:00:00"));

    static LATE: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,28:00:00,28:00:00,S2,2\n";
    files[4] = ("stop_times.txt", LATE);
    assert_eq!(get(&details_of(&files, "STM_045"), "stop_id").as_deref(), Some("S2"));

    static SAME_PLACE: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\nS2,Stop2,41.0,29.0\n";
    let mut files = base_files();
    files[1] = ("stops.txt", SAME_PLACE);
    let d = details_of(&files, "STM_021");
    assert_eq!(get(&d, "stop_a").as_deref(), Some("S1"));
    assert_eq!(get(&d, "stop_b").as_deref(), Some("S2"));

    // With neighbours: the card lists the previous stop, the two stops at the same place and
    // the next stop, each with its position in the trip.
    static SAME_PLACE4: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S0,Stop0,40.99,28.99\nS1,Stop1,41.0,29.0\nS2,Stop2,41.0,29.0\nS3,Stop3,41.01,29.01\n";
    static FOUR_STOPS: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,07:55:00,07:55:00,S0,4\nT1,08:00:00,08:00:00,S1,5\n\
          T1,08:01:00,08:01:00,S2,6\nT1,08:05:00,08:05:00,S3,7\n";
    files[1] = ("stops.txt", SAME_PLACE4);
    files[4] = ("stop_times.txt", FOUR_STOPS);
    let d = details_of(&files, "STM_021");
    for (key, value) in [
        ("stop_a", "S1"),
        ("stop_b", "S2"),
        ("stop_a_sequence", "5"),
        ("stop_a_departure", "08:00:00"),
        ("stop_b_sequence", "6"),
        ("stop_b_arrival", "08:01:00"),
        ("prev_stop_id", "S0"),
        ("prev_stop_sequence", "4"),
        ("next_stop_id", "S3"),
        ("next_stop_sequence", "7"),
    ] {
        assert_eq!(get(&d, key).as_deref(), Some(value), "{key}");
    }
    assert_eq!(
        get(&d, "stop_a_stop_sequence"),
        None,
        "pair uses the STM_020 key names"
    );
}

#[test]
fn malformed_time_carries_stop_and_neighbour_rows() {
    // Gaziantep (mdb-3401) example: the trip is valid at 09:44, but later stops begin with
    // negative times such as "-15:46:01". The planner should show the bad-time stop and its two neighbors.
    static STOPS3: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\nS2,Stop2,41.01,29.01\nS3,Stop3,41.02,29.02\n";
    static NEGATIVE: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,09:44:16,09:44:16,S1,1\nT1,-15:46:01,-15:46:01,S2,2\nT1,-15:47:54,-15:47:54,S3,3\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS3);
    files[4] = ("stop_times.txt", NEGATIVE);
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let d = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "STM_003" && n.observed_value.as_deref() == Some("-15:46:01"))
                .and_then(|n| n.details.clone())
                .expect("STM_003 ayrıntısı bekleniyor");
            let get = |k: &str| d.get(k).map(String::as_str);
            assert_eq!(get("stop_id"), Some("S2"));
            assert_eq!(get("arrival"), Some("-15:46:01"));
            assert_eq!(get("departure"), Some("-15:46:01"));
            assert_eq!(get("prev_stop_id"), Some("S1"));
            assert_eq!(get("prev_arrival"), Some("09:44:16"));
            assert_eq!(get("prev_departure"), Some("09:44:16"));
            assert_eq!(get("next_stop_id"), Some("S3"));
            assert_eq!(get("next_arrival"), Some("-15:47:54"));
            assert_eq!(get("next_departure"), Some("-15:47:54"));
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

// ── STM_057 KALDIRILDI (2026-08-01, WP-1) ─────────────────────────────────────
// Both tests for the rule used to be here. The Spec sentence is conditional ("travel WITHIN THE SAME
// location group…requires two records"); the rule had turned it into a requirement for two records at
// every location and rejected a normal point-to-point Flex trip such as L1 → L2.
// Replacement gate: spec_conformance.rs — valid Flex feeds PRODUCE NO Spec notice.

// ── stops.txt CONDITIONALLY required (Flex-only feed) ─────────────────────────
// Spec (Schedule Reference, file table): "stops.txt — Conditionally Required —
// Optional if demand-responsive zones are defined in locations.geojson. Required otherwise."
// Until 2026-08-01 stops.txt was unconditionally in REQUIRED_FILES → a valid Flex-only
// feed received ARC_004 Fatal and would not open at all; the user could not see even one finding.

static FLEX_GEOJSON: &[u8] = br#"{"type":"FeatureCollection","features":[
    {"type":"Feature","id":"zone_a","properties":{},"geometry":{"type":"Polygon","coordinates":
    [[[29.0,41.0],[29.1,41.0],[29.1,41.1],[29.0,41.1],[29.0,41.0]]]}}]}"#;
static FLEX_STOP_TIMES: &[u8] =
    b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window\n\
      T1,zone_a,1,08:00:00,12:00:00\nT1,zone_a,2,08:00:00,12:00:00\n";
static EMPTY_STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n";

#[test]
fn dq020_leaves_out_trips_with_flex_zone_or_group_rows() {
    // MobilityData gtfs-validator #2319: an on-demand trip has no fixed destination to sign, so
    // DQ_020 counts neither zone-only (T2), group (T3) nor mixed fixed-stop + zone (T4) trips.
    // T1 (fixed, no headsign) and T5 (fixed, headsign) stay in scope: 1/2. A blank location_id
    // (T5's spaces) does not make a trip Flex.
    static TRIPS_MIXED: &[u8] = b"route_id,service_id,trip_id,trip_headsign\n\
          R1,SVC1,T1,\nR1,SVC1,T2,\nR1,SVC1,T3,\nR1,SVC1,T4,\nR1,SVC1,T5,Centre\n";
    static STOP_TIMES_MIXED: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,location_id,location_group_id,start_pickup_drop_off_window,end_pickup_drop_off_window\n\
          T1,08:00:00,08:00:00,S1,1,,,,\nT1,08:10:00,08:10:00,S2,2,,,,\n\
          T2,,,,1,zone_a,,08:00:00,12:00:00\nT2,,,,2,zone_a,,08:00:00,12:00:00\n\
          T3,,,,1,,G1,08:00:00,12:00:00\nT3,,,,2,,G1,08:00:00,12:00:00\n\
          T4,08:00:00,08:00:00,S1,1,,,,\nT4,,,,2,zone_a,,09:00:00,12:00:00\n\
          T5,08:00:00,08:00:00,S1,1,  ,,,\nT5,08:10:00,08:10:00,S2,2,,,,\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "trips.txt" && *n != "stop_times.txt");
    files.push(("trips.txt", TRIPS_MIXED));
    files.push(("stop_times.txt", STOP_TIMES_MIXED));
    files.push(("locations.geojson", FLEX_GEOJSON));
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("feed okunmalı");
    };
    let hits: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "DQ_020").collect();
    assert_eq!(hits.len(), 1, "sabit seferde boş yön adı DQ_020 vermeli");
    assert_eq!(hits[0].observed_value.as_deref(), Some("1/2"), "Flex seferler kapsam dışı");
    let d = hits[0].details.clone().expect("DQ_020 ayrıntısı");
    assert_eq!(d.get("missing_trips").map(|v| v.to_string()).as_deref(), Some("1"));
    assert_eq!(d.get("route_0_trips").map(|v| v.to_string()).as_deref(), Some("2"));
    assert_eq!(d.get("example_trip_id").map(|v| v.to_string()).as_deref(), Some("T1"));

    // Every trip without a headsign is on-demand: no DQ_020 at all.
    let mut flex_only = base_files();
    flex_only.retain(|(n, _)| *n != "stop_times.txt");
    flex_only.push(("stop_times.txt", FLEX_STOP_TIMES));
    flex_only.push(("locations.geojson", FLEX_GEOJSON));
    let ValidateResult::Ok(vr) = run(&flex_only) else {
        panic!("Flex feed okunmalı");
    };
    assert!(!has(&vr, "DQ_020"), "yalnız çağrılı sefer yön adı uyarısı almamalı");
}

#[test]
fn flex_only_feed_without_stops_txt_is_not_fatal() {
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stops.txt" && *n != "stop_times.txt");
    files.push(("stop_times.txt", FLEX_STOP_TIMES));
    files.push(("locations.geojson", FLEX_GEOJSON));

    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Fatal(e) => {
            panic!(
            "locations.geojson varken stops.txt eksikliği Fatal OLMAMALI (spec: koşullu zorunlu); \
             alınan: {:?} — {}", e.code, e.message)
        }
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices
                    .iter()
                    .any(|n| n.rule_id == "ARC_004"
                        && n.observed_value.as_deref() == Some("stops.txt")),
                "stops.txt için ARC_004 üretilmemeli"
            );
            assert!(!has(&vr, "STP_018"), "geçerli Flex feed duraksız sayılmamalı");
        }
    }
}

#[test]
fn referenced_valid_flex_zone_exempts_header_only_stops() {
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stops.txt" && *n != "stop_times.txt");
    files.push(("stops.txt", EMPTY_STOPS));
    files.push(("stop_times.txt", FLEX_STOP_TIMES));
    files.push(("locations.geojson", FLEX_GEOJSON));

    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("geçerli Flex feed okunmalı");
    };
    assert!(!has(&vr, "ARC_035"), "boş stops.txt Flex bölgesiyle muaf olmalı");
    assert!(!has(&vr, "STP_018"), "STP_018 aynı Flex muafiyetini uygulamalı");
}

#[test]
fn unreferenced_geojson_zone_does_not_exempt_empty_or_missing_stops() {
    static OTHER_ZONE_STOP_TIMES: &[u8] =
        b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window\n\
          T1,other_zone,1,08:00:00,12:00:00\nT1,other_zone,2,08:00:00,12:00:00\n";

    let mut empty = base_files();
    empty.retain(|(n, _)| *n != "stops.txt" && *n != "stop_times.txt");
    empty.push(("stops.txt", EMPTY_STOPS));
    empty.push(("stop_times.txt", OTHER_ZONE_STOP_TIMES));
    empty.push(("locations.geojson", FLEX_GEOJSON));
    let ValidateResult::Ok(vr) = run(&empty) else {
        panic!("feed okunmalı");
    };
    assert!(has(&vr, "ARC_035"), "kullanılmayan bölge boş stops.txt'i muaf etmemeli");
    assert!(has(&vr, "STP_018"), "kullanılmayan bölge STP_018'i bastırmamalı");

    empty.retain(|(n, _)| *n != "stops.txt");
    let ValidateResult::Ok(vr) = run(&empty) else {
        panic!("eksik stops.txt PARTIAL rapor üretmeli");
    };
    assert!(vr.partial.is_some(), "stops.txt kanıtı yoksa kapsam eksik olmalı");
    assert!(has(&vr, "ARC_004"), "kullanılmayan bölge eksik stops.txt'i muaf etmemeli");
}

#[test]
fn readable_polygon_with_invalid_or_duplicate_feature_does_not_exempt_stops() {
    static MISSING_TYPE: &[u8] = br#"{"type":"FeatureCollection","features":[
        {"id":"zone_a","properties":{},"geometry":{"type":"Polygon","coordinates":
        [[[29.0,41.0],[29.1,41.0],[29.1,41.1],[29.0,41.1],[29.0,41.0]]]}}]}"#;
    static MISSING_PROPERTIES: &[u8] = br#"{"type":"FeatureCollection","features":[
        {"type":"Feature","id":"zone_a","geometry":{"type":"Polygon","coordinates":
        [[[29.0,41.0],[29.1,41.0],[29.1,41.1],[29.0,41.1],[29.0,41.0]]]}}]}"#;
    static DUPLICATE_ID: &[u8] = br#"{"type":"FeatureCollection","features":[
        {"type":"Feature","id":"zone_a","properties":{},"geometry":{"type":"Polygon","coordinates":
        [[[29.0,41.0],[29.1,41.0],[29.1,41.1],[29.0,41.1],[29.0,41.0]]]}},
        {"type":"Feature","id":"zone_a","properties":{},"geometry":{"type":"Polygon","coordinates":
        [[[30.0,41.0],[30.1,41.0],[30.1,41.1],[30.0,41.1],[30.0,41.0]]]}}]}"#;
    static OPEN_RING: &[u8] = br#"{"type":"FeatureCollection","features":[
        {"type":"Feature","id":"zone_a","properties":{},"geometry":{"type":"Polygon","coordinates":
        [[[29.0,41.0],[29.1,41.0],[29.1,41.1],[29.0,41.1]]]}}]}"#;

    for (label, geojson, expected_rule) in [
        ("type eksik", MISSING_TYPE, "LOC_008"),
        ("properties eksik", MISSING_PROPERTIES, "LOC_009"),
        ("id yinelenmiş", DUPLICATE_ID, "LOC_007"),
        ("poligon halkası açık", OPEN_RING, "LOC_004"),
    ] {
        let mut files = base_files();
        files.retain(|(n, _)| *n != "stops.txt" && *n != "stop_times.txt");
        files.push(("stops.txt", EMPTY_STOPS));
        files.push(("stop_times.txt", FLEX_STOP_TIMES));
        files.push(("locations.geojson", geojson));
        let ValidateResult::Ok(vr) = run(&files) else {
            panic!("{label}: feed okunmalı");
        };
        assert!(has(&vr, expected_rule), "{label}: kök GeoJSON bulgusu görünmeli");
        assert!(has(&vr, "ARC_035"), "{label}: geçersiz bölge muafiyet vermemeli");
        assert!(has(&vr, "STP_018"), "{label}: geçersiz bölge STP_018'i bastırmamalı");
    }
}

#[test]
fn invalid_geojson_does_not_make_missing_stops_optional() {
    static INVALID_GEOJSON: &[u8] = b"{not valid geojson";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stops.txt");
    files.push(("locations.geojson", INVALID_GEOJSON));

    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => {
            let partial = vr
                .partial
                .expect("bozuk locations.geojson PARTIAL üretmeli");
            assert!(partial
                .unavailable_files
                .contains(&"locations.geojson".to_string()));
            assert!(partial.unavailable_files.contains(&"stops.txt".to_string()));
            assert!(vr.notices.iter().any(|n| {
                n.rule_id == "ARC_004" && n.observed_value.as_deref() == Some("stops.txt")
            }));
        }
        ValidateResult::Fatal(e) => panic!("bozuk optional GeoJSON Fatal olmamalı: {e:?}"),
    }
}

/// If both stops.txt AND locations.geojson are absent, where service is provided is undefined
/// → report PARTIAL; it is not Fatal because the ZIP remains readable.
#[test]
fn feed_without_stops_txt_and_without_geojson_is_partial() {
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stops.txt");
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => {
            assert_eq!(vr.status, gtfs_core::ValidationStatus::Partial);
            assert!(vr
                .partial
                .expect("partial kapsamı raporlanmalı")
                .unavailable_files
                .contains(&"stops.txt".to_string()));
        }
        ValidateResult::Fatal(e) => panic!("okunabilir ZIP Fatal olmamalı: {e:?}"),
    }
}

// ── Flex stop_times: stop_id CONDITIONALLY required ───────────────────────────
// Spec (stop_times.stop_id): "Conditionally Required — Required if
// stop_times.location_group_id AND stop_times.location_id are NOT defined.
// Forbidden if stop_times.location_group_id or stop_times.location_id are defined."
// Until 2026-08-01 K1 treated stop_id as unconditionally required, the six official Flex
// columns were absent from known_columns, and STM_006 fired unconditionally for an empty
// stop_id — although the K2 parser ALREADY read these fields. K1 and K2 disagreed about one row.

#[test]
fn flex_stop_times_row_is_valid_without_stop_id() {
    static FLEX_STOP_TIMES: &[u8] =
        b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,\
pickup_booking_rule_id,drop_off_booking_rule_id\n\
          T1,zone_a,1,08:00:00,12:00:00,BR1,BR1\n\
          T1,zone_b,2,08:00:00,12:00:00,BR1,BR1\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stop_times.txt");
    files.push(("stop_times.txt", FLEX_STOP_TIMES));

    let vr = match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(v) => v,
        ValidateResult::Fatal(e) => {
            panic!("Flex stop_times Fatal olmamalı: {:?} {}", e.code, e.message)
        }
    };
    let ids: Vec<&str> = vr.notices.iter().map(|n| n.rule_id.as_str()).collect();
    assert!(
        !ids.contains(&"STM_006"),
        "location_id taşıyan satır stop_id istemez → STM_006 çıkmamalı"
    );
    assert!(
        !ids.contains(&"ARC_025"),
        "Flex dosyada stop_id sütunu beklenmez → ARC_025 çıkmamalı"
    );
    // None of the six official Flex columns should count as an "unknown column".
    let unknown: Vec<&str> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "ARC_017")
        .filter_map(|n| n.field.as_deref())
        .collect();
    assert!(
        unknown.is_empty(),
        "resmî Flex sütunları ARC_017 üretmemeli: {unknown:?}"
    );
}

/// Narrowing the requirement must not come at a cost: an empty stop_id is still an error
/// on a row WITHOUT Flex fields.
#[test]
fn non_flex_row_with_empty_stop_id_still_produces_stm_006() {
    static BAD_STOP_TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,,1\nT1,08:10:00,08:10:00,S2,2\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stop_times.txt");
    files.push(("stop_times.txt", BAD_STOP_TIMES));
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices.iter().any(|n| n.rule_id == "STM_006"),
            "Flex alanı olmayan satırda boş stop_id STM_006 üretmeli"
        ),
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

// ── XFL_019: routes.network_id cannot be combined with a SEPARATE network file ─
// Spec (routes.network_id): "Conditionally Forbidden — Forbidden if the route_networks.txt
// OR networks.txt file exists." Until 2026-08-01 only the route_networks.txt branch
// was checked; using networks.txt as well was equally forbidden but went undetected.

#[test]
fn xfl019_fires_when_networks_txt_is_used_with_routes_network_id() {
    static ROUTES_NET: &[u8] =
        b"route_id,agency_id,route_short_name,route_type,network_id\nR1,1,101,3,N1\n";
    static NETWORKS: &[u8] = b"network_id,network_name\nN1,Ana Ag\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "routes.txt");
    files.push(("routes.txt", ROUTES_NET));
    files.push(("networks.txt", NETWORKS));
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices.iter().any(|n| n.rule_id == "XFL_019"),
            "networks.txt + routes.network_id → XFL_019 çıkmalı"
        ),
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

/// routes.network_id is VALID by itself when no network file exists (Spec: "Optional otherwise").
#[test]
fn xfl019_silent_when_routes_network_id_is_used_alone() {
    static ROUTES_NET: &[u8] =
        b"route_id,agency_id,route_short_name,route_type,network_id\nR1,1,101,3,N1\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "routes.txt");
    files.push(("routes.txt", ROUTES_NET));
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| n.rule_id == "XFL_019"),
            "ayrı ağ dosyası yokken routes.network_id geçerlidir → XFL_019 çıkmamalı"
        ),
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

// ── DQ_021: COMPOSITE primary keys ────────────────────────────────────────────
// Most Fares v2 and Flex files use composite keys; DQ_021 used to scan only duplicates of
// stop_id, route_id, and trip_id. The key lists were copied directly from the Spec.

#[test]
fn dq021_detects_duplicate_composite_key_in_fare_leg_rules() {
    // Spec PK: (network_id, from_area_id, to_area_id, from_timeframe_group_id,
    //           to_timeframe_group_id, fare_product_id) — two rows are exactly identical.
    static FLR: &[u8] = b"network_id,from_area_id,to_area_id,fare_product_id\n\
                          N1,A1,A2,P1\nN1,A1,A2,P1\n";
    let mut files = base_files();
    files.push(("fare_leg_rules.txt", FLR));
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices
                .iter()
                .any(|n| n.rule_id == "DQ_021" && n.file.as_deref() == Some("fare_leg_rules.txt")),
            "aynı bileşik anahtara sahip iki satır DQ_021 üretmeli"
        ),
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

/// If even ONE key field differs, the rows are distinct — there must be no false positive.
#[test]
fn dq021_silent_when_one_composite_field_differs() {
    static FLR: &[u8] = b"network_id,from_area_id,to_area_id,fare_product_id\n\
                          N1,A1,A2,P1\nN1,A1,A3,P1\n";
    let mut files = base_files();
    files.push(("fare_leg_rules.txt", FLR));
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices
                .iter()
                .any(|n| n.rule_id == "DQ_021" && n.file.as_deref() == Some("fare_leg_rules.txt")),
            "to_area_id farklı → ayrı anahtarlar, DQ_021 çıkmamalı"
        ),
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

#[test]
fn dq021_detects_duplicate_location_group_id_and_group_stop_row() {
    static LG: &[u8] = b"location_group_id,location_group_name\nLG1,Bolge\nLG1,Bolge Tekrar\n";
    static LGS: &[u8] = b"location_group_id,stop_id\nLG1,S1\nLG1,S1\n";
    let mut files = base_files();
    files.push(("location_groups.txt", LG));
    files.push(("location_group_stops.txt", LGS));
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices
                    .iter()
                    .any(|n| n.rule_id == "DQ_021"
                        && n.file.as_deref() == Some("location_groups.txt")),
                "yinelenen location_group_id DQ_021 üretmeli"
            );
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "DQ_021"
                    && n.file.as_deref() == Some("location_group_stops.txt")),
                "yinelenen (location_group_id, stop_id) satırı DQ_021 üretmeli"
            );
        }
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

// ── XFL_031: shared identifier namespace ─────────────────────────────────────
// Spec (location_groups.location_group_id): "ID must be unique across all stops.stop_id,
// locations.geojson id, and location_groups.location_group_id values."

#[test]
fn xfl031_detects_location_group_id_clashing_with_stop_id() {
    // LG1 appears in both stops.txt and location_groups.txt → the
    // stop_times.location_group_id reference becomes ambiguous.
    static STOPS_CLASH: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
        S1,Durak1,41.0,29.0\nS2,Durak2,41.1,29.1\nLG1,Cakisan,41.2,29.2\n";
    static LG: &[u8] = b"location_group_id,location_group_name\nLG1,Bolge\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stops.txt");
    files.push(("stops.txt", STOPS_CLASH));
    files.push(("location_groups.txt", LG));
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices
                .iter()
                .any(|n| n.rule_id == "XFL_031" && n.entity_id.as_deref() == Some("LG1")),
            "stop_id ile çakışan location_group_id XFL_031 üretmeli"
        ),
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

/// No notice should be emitted when IDs are distinct — the rule measures only CLASHES.
#[test]
fn xfl031_silent_when_ids_are_distinct() {
    static LG: &[u8] = b"location_group_id,location_group_name\nLG1,Bolge\n";
    let mut files = base_files();
    files.push(("location_groups.txt", LG));
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| n.rule_id == "XFL_031"),
            "ayrık kimliklerde XFL_031 çıkmamalı"
        ),
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

#[test]
fn xfl031_detects_geojson_id_clashing_with_stop_id() {
    static GEOJSON: &[u8] = br#"{"type":"FeatureCollection","features":[
        {"type":"Feature","id":"S1","geometry":{"type":"Polygon","coordinates":
        [[[29.0,41.0],[29.1,41.0],[29.1,41.1],[29.0,41.1],[29.0,41.0]]]},"properties":{}}]}"#;
    let mut files = base_files();
    files.push(("locations.geojson", GEOJSON));
    match validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices
                .iter()
                .any(|n| n.rule_id == "XFL_031" && n.entity_id.as_deref() == Some("S1")),
            "stops.txt'teki S1 ile çakışan geojson id XFL_031 üretmeli"
        ),
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

// ── LOC_008/009/010: required locations.geojson members ───────────────────────
// The Spec (locations.geojson field table) marks type / properties /
// geometry.coordinates as Required for every Feature. None were checked:
// missing members were silently skipped and the file appeared "validated".

fn geojson_feed(geojson: &'static [u8]) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    files.push(("locations.geojson", geojson));
    files
}

#[test]
fn loc008_009_010_detect_missing_required_feature_members() {
    // no type · no properties · no coordinates
    static BAD: &[u8] = br#"{"type":"FeatureCollection","features":[
        {"id":"z1","geometry":{"type":"Polygon"}}]}"#;
    match validate_bytes(
        &make_zip(&geojson_feed(BAD)),
        &ValidatorConfig::default(),
        TODAY,
    ) {
        ValidateResult::Ok(vr) => {
            let ids: Vec<&str> = vr.notices.iter().map(|n| n.rule_id.as_str()).collect();
            assert!(
                ids.contains(&"LOC_008"),
                "'type' eksik → LOC_008 çıkmalı: {ids:?}"
            );
            assert!(
                ids.contains(&"LOC_009"),
                "'properties' eksik → LOC_009 çıkmalı: {ids:?}"
            );
            assert!(
                ids.contains(&"LOC_010"),
                "'coordinates' eksik → LOC_010 çıkmalı: {ids:?}"
            );
        }
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

/// A valid feature must produce none of them; an empty `properties` object is VALID
/// (stop_name/stop_desc are optional).
#[test]
fn loc008_009_010_silent_on_a_valid_feature() {
    static GOOD: &[u8] = br#"{"type":"FeatureCollection","features":[
        {"type":"Feature","id":"z1","properties":{},"geometry":{"type":"Polygon","coordinates":
        [[[29.0,41.0],[29.1,41.0],[29.1,41.1],[29.0,41.1],[29.0,41.0]]]}}]}"#;
    match validate_bytes(
        &make_zip(&geojson_feed(GOOD)),
        &ValidatorConfig::default(),
        TODAY,
    ) {
        ValidateResult::Ok(vr) => {
            let bad: Vec<&str> = vr
                .notices
                .iter()
                .map(|n| n.rule_id.as_str())
                .filter(|r| matches!(*r, "LOC_008" | "LOC_009" | "LOC_010"))
                .collect();
            assert!(bad.is_empty(), "geçerli feature notice üretmemeli: {bad:?}");
        }
        ValidateResult::Fatal(e) => panic!("beklenmeyen fatal: {:?} {}", e.code, e.message),
    }
}

// ── rule_priority belongs only to fare_leg_rules.txt ───────────────────────────
// Spec (27 April 2026): `rule_priority` is defined in fare_leg_rules.txt; it is NOT in the
// fare_transfer_rules.txt field table. K1 treated it as a "known column" in both, so a
// rule_priority column in the wrong file did not produce ARC_017 (caught in the WP-2 Spec anchor pass).

#[test]
fn rule_priority_in_fare_transfer_rules_is_an_unknown_column() {
    static FTR: &[u8] =
        b"from_leg_group_id,to_leg_group_id,fare_transfer_type,rule_priority\nLG1,LG2,0,1\n";
    let mut files = base_files();
    files.push(("fare_transfer_rules.txt", FTR));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let hit = vr.notices.iter().any(|n| {
                n.rule_id == "ARC_017"
                    && n.file.as_deref() == Some("fare_transfer_rules.txt")
                    && n.field.as_deref() == Some("rule_priority")
            });
            assert!(
                hit,
                "fare_transfer_rules.rule_priority ARC_017 üretmeli, emit: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>()
            );
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn rule_priority_in_fare_leg_rules_stays_a_known_column() {
    static FLR: &[u8] = b"leg_group_id,network_id,rule_priority\nLG1,N1,1\n";
    let mut files = base_files();
    files.push(("fare_leg_rules.txt", FLR));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let hit = vr
                .notices
                .iter()
                .any(|n| n.rule_id == "ARC_017" && n.field.as_deref() == Some("rule_priority"));
            assert!(
                !hit,
                "fare_leg_rules.rule_priority resmî alandır, ARC_017 çıkmamalı"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

// ── Linked-trip continuations: TRF_022 / TRF_023 ─────────────────────────────
//
// The Spec (`transfers.txt` → "Linked trips") has THREE sentences, and the third LIMITS the first two:
// continuation trips MUST have identical `service_id`, BUT one trip may belong to multiple separate
// continuations — as long as their calendars do not overlap on any day. Since the data has no field
// identifying a continuation group, the only implementable reading is their combination.
// The four tests below draw exactly that boundary: one proves firing, and two prove SILENCE.

static CAL_TWO_SERVICES: &[u8] =
    b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
      SVC1,1,1,1,1,1,0,0,20250101,20271231\n\
      SVC2,1,1,1,1,1,1,1,20250101,20271231\n";
// SVC3 is weekends only → it overlaps with SVC1 (weekdays) on NO day.
static CAL_DISJOINT: &[u8] =
    b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
      SVC1,1,1,1,1,1,0,0,20250101,20271231\n\
      SVC3,0,0,0,0,0,1,1,20250101,20271231\n";
static ST_THREE_TRIPS: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
      T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n\
      T2,09:00:00,09:00:00,S1,1\nT2,09:10:00,09:10:00,S2,2\n\
      T3,10:00:00,10:00:00,S1,1\nT3,10:10:00,10:10:00,S2,2\n";

fn linked_trip_files(
    calendar: &'static [u8],
    trips: &'static [u8],
    transfers: &'static [u8],
) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    files.retain(|(n, _)| *n != "calendar.txt" && *n != "trips.txt" && *n != "stop_times.txt");
    files.push(("calendar.txt", calendar));
    files.push(("trips.txt", trips));
    files.push(("stop_times.txt", ST_THREE_TRIPS));
    files.push(("transfers.txt", transfers));
    files
}

fn has(vr: &gtfs_core::ValidationResult, rule: &str) -> bool {
    vr.notices.iter().any(|n| n.rule_id == rule)
}

#[test]
fn trf022_flags_one_to_n_continuation_with_overlapping_calendars() {
    // T1 connects to both T2 (SVC1, weekdays) and T3 (SVC2, every day).
    // Both are active on weekdays → which continuation applies is ambiguous.
    let files = linked_trip_files(
        CAL_TWO_SERVICES,
        b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\nR1,SVC2,T3\n",
        b"from_stop_id,to_stop_id,transfer_type,from_trip_id,to_trip_id\nS1,S2,4,T1,T2\nS1,S2,4,T1,T3\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                has(&vr, "TRF_022"),
                "TRF_022 olmalı. Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>()
            );
            // The reverse direction must not fire: T2 and T3 each have only one incoming trip.
            assert!(
                !has(&vr, "TRF_023"),
                "n-to-1 çelişkisi yok, TRF_023 çıkmamalı"
            );
            // Planner context: the two continuations, their calendars and a shared day.
            let d = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "TRF_022")
                .and_then(|n| n.details.as_ref())
                .expect("TRF_022 details");
            for key in ["trip_a", "service_a", "trip_b", "service_b", "conflict_day"] {
                assert!(d.contains_key(key), "TRF_022 details.{key} eksik: {d:?}");
            }
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn trf022_silent_when_continuation_trips_share_one_service_id() {
    // A REAL 1-to-n split: T1 branches to two trips, but both use the SAME calendar.
    // This is exactly what the Spec allows — the rule must stay silent.
    let files = linked_trip_files(
        CAL_TWO_SERVICES,
        b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\nR1,SVC1,T3\n",
        b"from_stop_id,to_stop_id,transfer_type,from_trip_id,to_trip_id\nS1,S2,4,T1,T2\nS1,S2,4,T1,T3\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            !has(&vr, "TRF_022"),
            "Özdeş service_id geçerli 1-to-n devamlılıktır, TRF_022 çıkmamalı"
        ),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn trf022_silent_when_separate_continuations_do_not_share_a_service_day() {
    // SEPARATE CONTINUATIONS: T1 continues to T2 on weekdays and to T3 on weekends.
    // The service_ids are DIFFERENT but never overlap → the Spec EXPLICITLY allows this.
    // Without this test, the rule would repeat the `PTH_017` mistake of treating Spec permission as a norm.
    let files = linked_trip_files(
        CAL_DISJOINT,
        b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\nR1,SVC3,T3\n",
        b"from_stop_id,to_stop_id,transfer_type,from_trip_id,to_trip_id\nS1,S2,4,T1,T2\nS1,S2,4,T1,T3\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            !has(&vr, "TRF_022"),
            "Çakışmayan takvimler ayrı devamlılıktır, TRF_022 çıkmamalı. Mevcut: {:?}",
            vr.notices
                .iter()
                .map(|n| n.rule_id.as_str())
                .collect::<Vec<_>>()
        ),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn trf023_flags_n_to_one_continuation_with_overlapping_calendars() {
    // Both T2 (SVC1) and T3 (SVC2) connect to T1 → the incoming side conflicts.
    let files = linked_trip_files(
        CAL_TWO_SERVICES,
        b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\nR1,SVC2,T3\n",
        b"from_stop_id,to_stop_id,transfer_type,from_trip_id,to_trip_id\nS1,S2,4,T2,T1\nS1,S2,4,T3,T1\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                has(&vr, "TRF_023"),
                "TRF_023 olmalı. Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>()
            );
            assert!(
                !has(&vr, "TRF_022"),
                "1-to-n çelişkisi yok, TRF_022 çıkmamalı"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

// ── DQ_021 primary key — three files added on 2026-08-06 ─────────────────────

#[test]
fn dq021_flags_calendar_dates_with_conflicting_exception_types() {
    // The same (service_id, date) has both exception_type=1 and =2 → service on that day is UNDEFINED.
    // The most severe form of a primary-key violation; no CLD_* rule detected it.
    static CLD: &[u8] = b"service_id,date,exception_type\nSVC1,20260701,1\nSVC1,20260701,2\n";
    let mut files = base_files();
    files.push(("calendar_dates.txt", CLD));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let hit = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "DQ_021" && n.file.as_deref() == Some("calendar_dates.txt"));
            assert!(
                hit.is_some(),
                "calendar_dates için DQ_021 olmalı. Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>()
            );
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn dq021_silent_when_calendar_dates_keys_are_unique() {
    static CLD: &[u8] = b"service_id,date,exception_type\nSVC1,20260701,2\nSVC1,20260702,2\n";
    let mut files = base_files();
    files.push(("calendar_dates.txt", CLD));
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| {
                n.rule_id == "DQ_021" && n.file.as_deref() == Some("calendar_dates.txt")
            }),
            "Benzersiz (service_id, date) çiftlerinde DQ_021 çıkmamalı"
        ),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn dq021_flags_duplicate_rows_in_stop_areas_and_fare_rules() {
    static AREAS: &[u8] = b"area_id\nA1\n";
    static STOP_AREAS: &[u8] = b"area_id,stop_id\nA1,S1\nA1,S1\n";
    static FARE_ATTR: &[u8] =
        b"fare_id,price,currency_type,payment_method,transfers\nF1,2.50,USD,0,0\n";
    static FARE_RULES: &[u8] = b"fare_id,route_id\nF1,R1\nF1,R1\n";
    let mut files = base_files();
    files.push(("areas.txt", AREAS));
    files.push(("stop_areas.txt", STOP_AREAS));
    files.push(("fare_attributes.txt", FARE_ATTR));
    files.push(("fare_rules.txt", FARE_RULES));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let files_hit: Vec<&str> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "DQ_021")
                .filter_map(|n| n.file.as_deref())
                .collect();
            assert!(
                files_hit.contains(&"stop_areas.txt"),
                "stop_areas.txt için DQ_021 olmalı. DQ_021 dosyaları: {files_hit:?}"
            );
            assert!(
                files_hit.contains(&"fare_rules.txt"),
                "fare_rules.txt için DQ_021 olmalı. DQ_021 dosyaları: {files_hit:?}"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

/// CAL_025 finds an empty weekday in any column; one that holds only blanks is empty, a missing
/// column is not (ARC_025). A row with several gives one finding that names them all.
#[test]
fn cal025_finds_an_empty_weekday_in_any_column() {
    let mut files: Vec<_> = base_files().into_iter().filter(|(name, _)| *name != "calendar.txt").collect();
    files.push((
        "calendar.txt",
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,start_date,end_date\nA,1,,1,1,1,0,20260101,20271231\nB,1,1,1,1,1,1,20260101,20271231\nC,,1,1,1,1,1,20260101,20271231\nD,1,1,1,1,1,  ,20260101,20271231\nE,1,,1,1, ,,20260101,20271231\n",
    ));
    let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
    let mut found: Vec<_> = result
        .notices
        .iter()
        .filter(|n| n.rule_id == "CAL_025")
        .map(|n| (n.entity_id.as_deref().unwrap_or(""), n.line, n.field.as_deref().unwrap_or("")))
        .collect();
    found.sort_unstable();
    assert_eq!(found, [("A", Some(2), "tuesday"), ("C", Some(4), "monday"), ("D", Some(5), "saturday"), ("E", Some(6), "tuesday")]);
    let detail = |id: &str, key: &str| {
        let n = result.notices.iter().find(|n| n.rule_id == "CAL_025" && n.entity_id.as_deref() == Some(id)).unwrap();
        n.details.as_ref().and_then(|d| d.get(key)).map(String::as_str)
    };
    assert_eq!(detail("E", "empty_fields"), Some("tuesday, friday, saturday"));
    assert_eq!(detail("A", "empty_fields"), None);
}

/// XFL_013 reports only the shapes that trips of both directions use, with all their routes and
/// services, wherever the first trip of the other direction stands.
#[test]
fn xfl013_reports_only_shapes_used_in_both_directions() {
    let replaced = ["trips.txt", "routes.txt", "calendar.txt"];
    let mut files: Vec<_> = base_files().into_iter().filter(|(name, _)| !replaced.contains(name)).collect();
    files.push(("routes.txt", b"route_id,route_short_name,route_type\nR1,1,3\nR2,2,3\n"));
    files.push((
        "calendar.txt",
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nA,1,1,1,1,1,1,1,20260101,20271231\nB,1,1,1,1,1,1,1,20260101,20271231\n",
    ));
    files.push((
        "trips.txt",
        b"route_id,service_id,trip_id,direction_id,shape_id\nR1,A,T1,0,BOTH\nR1,A,T2,0,OUT\nR2,B,T3,0,BOTH\nR1,A,T4,1,BACK\nR1,A,T5,,OUT\nR1,A,T6,1,\nR1,A,T7,0,\nR2,A,T8,1,BOTH\nR1,B,T9,0,OUT\n",
    ));
    let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
    let found: Vec<_> = result.notices.iter().filter(|n| n.rule_id == "XFL_013").collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].entity_id.as_deref(), Some("BOTH"));
    let details = found[0].details.as_ref().unwrap();
    let get = |key: &str| details.get(key).map(String::as_str);
    assert_eq!((get("fwd_routes"), get("fwd_services")), (Some("R1, R2"), Some("A, B")));
    assert_eq!((get("bwd_routes"), get("bwd_services")), (Some("R2"), Some("A")));
}

/// DQ_021 counts each repeated fare rule once, however often it is written; an empty field is a
/// value of its own and the column a value stands in matters.
#[test]
fn dq021_counts_each_repeated_fare_rule_once() {
    let mut files = base_files();
    files.push(("fare_attributes.txt", b"fare_id,price,currency_type,payment_method,transfers\nF1,2.50,USD,0,0\n"));
    files.push((
        "fare_rules.txt",
        b"fare_id,route_id,origin_id,destination_id\nF1,R1,A,\nF1,R1,,A\nF1,R1,A,\nF1,,A,A\nF1,R1,A,\nF1,R1,B,A\nF1,,A,A\n",
    ));
    let ValidateResult::Ok(result) = run(&files) else { panic!("not validated") };
    let finding = result
        .notices
        .iter()
        .find(|n| n.rule_id == "DQ_021" && n.file.as_deref() == Some("fare_rules.txt"))
        .expect("DQ_021");
    assert_eq!(finding.observed_value.as_deref(), Some("2"));
    let text = format!("{:?}", finding.details);
    assert!(text.contains("F1, R1, A, , ") && text.contains("F1, , A, A, "), "{text}");
}

// ── PTH_031: a stop with stop_access=1 cannot be a pathway endpoint ──────────
//
// Spec `pathways.from_stop_id`/`to_stop_id`: "Values for stop_id that identify stations
// (location_type=1), **or stops (location_type=0 or empty) with stop_access=1**, are
// forbidden." The second branch was not measured until 2026-08-06; the catalog could not see it
// either because the prohibition was written in lowercase ("are forbidden").

static STOPS_WITH_ACCESS: &[u8] =
    b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station,stop_access\n\
      ST,Station,41.0,29.0,1,,\nS1,Platform1,41.0,29.0,0,ST,1\nS2,Platform2,41.1,29.1,0,ST,0\n";
static STOPS_NO_ACCESS: &[u8] =
    b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station,stop_access\n\
      ST,Station,41.0,29.0,1,,\nS1,Platform1,41.0,29.0,0,ST,0\nS2,Platform2,41.1,29.1,0,ST,0\n";
static PATHWAY_S1_S2: &[u8] =
    b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\nP1,S1,S2,1,1\n";

fn pathway_files(stops: &'static [u8]) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stops.txt");
    files.push(("stops.txt", stops));
    files.push(("pathways.txt", PATHWAY_S1_S2));
    files
}

#[test]
fn pth031_flags_pathway_endpoint_with_stop_access_1() {
    match run(&pathway_files(STOPS_WITH_ACCESS)) {
        ValidateResult::Ok(vr) => assert!(
            has(&vr, "PTH_031"),
            "PTH_031 olmalı. Mevcut: {:?}",
            vr.notices
                .iter()
                .map(|n| n.rule_id.as_str())
                .collect::<Vec<_>>()
        ),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn pth031_silent_when_endpoints_are_not_street_accessed() {
    // stop_access=0 = "not directly accessible from the street; a pathway must be used" →
    // exactly the case where a pathway is expected. The rule must be silent here.
    match run(&pathway_files(STOPS_NO_ACCESS)) {
        ValidateResult::Ok(vr) => assert!(
            !has(&vr, "PTH_031"),
            "stop_access=0 pathway'in beklendiği hâldir, PTH_031 çıkmamalı"
        ),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn stp024_k2_range_and_stp026_normative_enum_are_distinct() {
    static STOPS_WITH_ENUMS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,stop_access\n\
          S1,Stop1,41.0,29.0,2\n\
          S2,Stop2,41.1,29.1,9\n";
    let mut files = base_files();
    files.retain(|(name, _)| *name != "stops.txt");
    files.push(("stops.txt", STOPS_WITH_ENUMS));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert_eq!(
                vr.notices.iter().filter(|n| n.rule_id == "STP_024").count(),
                1,
                "K2 0/1/2 kümesinde 2 kabul edilmeli, 9 için STP_024 üretilmeli"
            );
            assert_eq!(
                vr.notices.iter().filter(|n| n.rule_id == "STP_026").count(),
                1,
                "9 için STP_024, STP_026'yı bloklar; K4'ün bağımsız 2 bulgusu kalmalı"
            );
            assert_eq!(
                vr.notices
                    .iter()
                    .find(|n| n.rule_id == "STP_026")
                    .and_then(|n| n.observed_value.as_deref()),
                Some("2")
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

// ── Pc3b911a6: "Files must be comma-delimited text" — MEASUREMENT, NOT ASSUMPTION ─
//
// The ledger counted this provision as INDIRECT ("if the delimiter is not a comma, the header
// collapses to one column → ARC_025 fatal"), but marked the rationale **[Assumption] — this path was not measured**.
// The 2026-08-06 external review correctly pointed out that `badge_status.py` counted it as
// `KANITLI + DOLAYLI`, so an untested inference was treated as "measured". We MEASURE it instead of dropping the assumption.

#[test]
fn semicolon_delimited_files_are_rejected_pc3b911a6() {
    // Same content, with a SEMICOLON delimiter. The header collapses to one column → required
    // columns cannot be found. Expected: either Fatal(NoRequiredFiles) or ARC_025 (required column missing).
    static SEMI_STOPS: &[u8] =
        b"stop_id;stop_name;stop_lat;stop_lon\nS1;Stop1;41.0;29.0\nS2;Stop2;41.1;29.1\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stops.txt");
    files.push(("stops.txt", SEMI_STOPS));

    match run(&files) {
        ValidateResult::Fatal(e) => {
            // Required file columns could not be resolved → fatal. The provision is MEASURED.
            assert_eq!(
                e.code,
                FatalCode::NoRequiredFiles,
                "virgül olmayan ayraç fatal üretmeli, gelen: {:?}",
                e.code
            );
        }
        ValidateResult::Ok(vr) => {
            assert!(
                has(&vr, "ARC_025"),
                "noktalı virgülle ayrılmış stops.txt ARC_025 üretmeli. Mevcut: {:?}",
                vr.notices
                    .iter()
                    .map(|n| n.rule_id.as_str())
                    .collect::<Vec<_>>()
            );
        }
    }

    // 🔴 CONTROL INPUT (issue #87). A violating input alone is insufficient: if a neighboring rule
    // fires in EVERY feed, the "measurement" proves nothing. The same content with a COMMA delimiter
    // must stay silent — the difference shows that the provision is genuinely measured.
    match run(&base_files()) {
        ValidateResult::Ok(vr) => assert!(
            !has(&vr, "ARC_025"),
            "virgülle ayrılmış aynı içerik ARC_025 ÜRETMEMELİ (kontrol)"
        ),
        other => panic!("kontrol girdisi Ok olmalı: {other:?}"),
    }
}

// ── Pd59e5eaa: the first row must contain FIELD NAMES (issue #87 evidence pair) ─
//
// The ledger counted this provision as INDIRECT ("if a data row appears instead of a header,
// ARC_025 + ARC_019 + ARC_017 fire together"), but that was a CODE READING, not a measurement.
// #87 was right: it was counted as `KANITLI + DOLAYLI`, i.e. an unmeasured inference.

#[test]
fn first_line_must_be_a_header_pd59e5eaa() {
    // VIOLATION: no header row — the file starts directly with data. The first DATA row is
    // then treated as the header, so required column names cannot be found.
    static NO_HEADER: &[u8] = b"S1,Stop1,41.0,29.0
S2,Stop2,41.1,29.1
";
    let mut files = base_files();
    for slot in files.iter_mut() {
        if slot.0 == "stops.txt" {
            slot.1 = NO_HEADER;
        }
    }
    let violating_fires = match run(&files) {
        ValidateResult::Fatal(e) => e.code == FatalCode::NoRequiredFiles,
        ValidateResult::Ok(vr) => has(&vr, "ARC_025"),
    };
    assert!(
        violating_fires,
        "başlıksız dosya zorunlu sütun ihlali üretmeli"
    );

    // CONTROL: the same data with a header row → silent.
    match run(&base_files()) {
        ValidateResult::Ok(vr) => assert!(
            !has(&vr, "ARC_025"),
            "başlığı olan aynı içerik ARC_025 ÜRETMEMELİ (kontrol)"
        ),
        other => panic!("kontrol girdisi Ok olmalı: {other:?}"),
    }
}

// ── LOC_011: OpenGIS SFS 6.1.11 polygon validity — extended clauses ───────────
//
// The 2026-08-06 external review identified four gaps written on the `LOC_011` card. Three
// were closed (hole-hole intersection · hole PARTIALLY outside · spike/cut line); the fourth
// (ring orientation) is not measured because **6.1.11 does not require orientation** — that is
// a GeoJSON RFC 7946 serialization rule, and treating it as a violation would create false positives.

/// Builds a one-feature `locations.geojson`; the geometry body is supplied per test.
/// `Box::leak`: `run()` expects `&'static [u8]`; one small leak per test is acceptable.
fn loc011_feed(geometry: &str) -> Vec<(&'static str, &'static [u8])> {
    let doc: &'static [u8] = Box::leak(
        format!(
            r#"{{"type":"FeatureCollection","features":[
                 {{"type":"Feature","id":"z1","properties":{{}},"geometry":{geometry}}}]}}"#
        )
        .into_bytes()
        .into_boxed_slice(),
    );
    geojson_feed(doc)
}

fn loc011_fires(geometry: &str) -> bool {
    match run(&loc011_feed(geometry)) {
        ValidateResult::Ok(vr) => has(&vr, "LOC_011"),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn loc011_flags_holes_that_intersect_each_other() {
    // Two holes overlap → 6.1.11 (3) "no two Rings cross".
    assert!(
        loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,10],[10,10],[10,0],[0,0]],
             [[1,1],[1,5],[5,5],[5,1],[1,1]],
             [[3,3],[3,7],[7,7],[7,3],[3,3]]]}"#
        ),
        "birbirini kesen iki delik LOC_011 üretmeli"
    );
}

#[test]
fn loc011_flags_hole_partially_outside_the_shell() {
    // The hole's FIRST POINT is inside the shell, but its body extends outside. The old predicate
    // MISSED this because it looked only at the first point.
    assert!(
        loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,10],[10,10],[10,0],[0,0]],
             [[5,5],[5,15],[8,15],[8,5],[5,5]]]}"#
        ),
        "kısmen dışarı taşan delik LOC_011 üretmeli"
    );
}

#[test]
fn loc011_flags_spike() {
    // The shell leaves along a straight line and returns along the same line → zero-area spike.
    assert!(
        loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,10],[5,10],[20,10],[5,10],[10,10],[10,0],[0,0]]]}"#
        ),
        "spike/cut line LOC_011 üretmeli"
    );
}

#[test]
fn loc011_silent_on_valid_polygon_with_hole() {
    // Fully valid: the hole is inside the shell, with no intersection and no spike.
    assert!(
        !loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,10],[10,10],[10,0],[0,0]],
             [[2,2],[2,4],[4,4],[4,2],[2,2]]]}"#
        ),
        "geçerli poligon LOC_011 üretmemeli"
    );
}

#[test]
fn loc011_silent_on_clockwise_shell() {
    // ⚠️ MOST IMPORTANT TEST: ring orientation is NOT a 6.1.11 validity condition. A clockwise
    // shell is VALID; firing here would repeat the `PTH_017` mistake.
    assert!(
        !loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[10,0],[10,10],[0,10],[0,0]]]}"#
        ),
        "saat yönü kabuk 6.1.11'e göre GEÇERLİDİR, LOC_011 çıkmamalı"
    );
}

// ── STM_060: simultaneous overlap of GeoJSON zone + window + behavior ─────────
//
// The provision forbids satisfying all THREE conditions TOGETHER. Most tests are deliberately NEGATIVE:
// if one condition is absent, the rule must stay SILENT, or Flex feeds produce false positives.

fn flex_overlap_feed(
    geojson: &'static [u8],
    stop_times: &'static [u8],
) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stop_times.txt");
    files.push(("stop_times.txt", stop_times));
    files.push(("locations.geojson", geojson));
    files
}

// Two zones: Z1 and Z2 OVERLAP; Z3 is completely separate.
static ZONES: &[u8] = br#"{"type":"FeatureCollection","features":[
  {"type":"Feature","id":"Z1","properties":{},"geometry":{"type":"Polygon","coordinates":
    [[[0,0],[0,10],[10,10],[10,0],[0,0]]]}},
  {"type":"Feature","id":"Z2","properties":{},"geometry":{"type":"Polygon","coordinates":
    [[[5,5],[5,15],[15,15],[15,5],[5,5]]]}},
  {"type":"Feature","id":"Z3","properties":{},"geometry":{"type":"Polygon","coordinates":
    [[[50,50],[50,60],[60,60],[60,50],[50,50]]]}}]}"#;

fn stm060_fires(stop_times: &'static [u8]) -> bool {
    match run(&flex_overlap_feed(ZONES, stop_times)) {
        ValidateResult::Ok(vr) => has(&vr, "STM_060"),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn stm060_flags_overlapping_zone_window_and_behaviour() {
    // Z1∩Z2 intersect in space · 08:00-10:00 and 09:00-11:00 intersect in time · both allow pickup.
    static ST: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
        T1,Z1,1,08:00:00,10:00:00,2,2\nT1,Z2,2,09:00:00,11:00:00,2,2\n";
    assert!(stm060_fires(ST), "üç koşul da sağlanıyor → STM_060 çıkmalı");
}

/// Two zones given by their polygons, on one trip with overlapping windows and services.
fn stm060_fires_for(a: &str, b: &str) -> bool {
    static ST: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
        T1,Z1,1,08:00:00,10:00:00,2,2\nT1,Z2,2,09:00:00,11:00:00,2,2\n";
    let zone = |id: &str, rings: &str| {
        format!(r#"{{"type":"Feature","id":"{id}","properties":{{}},"geometry":{{"type":"Polygon","coordinates":{rings}}}}}"#)
    };
    let geojson = format!(r#"{{"type":"FeatureCollection","features":[{},{}]}}"#, zone("Z1", a), zone("Z2", b));
    match run(&flex_overlap_feed(Box::leak(geojson.into_bytes().into_boxed_slice()), ST)) {
        ValidateResult::Ok(vr) => {
            if let Some(n) = vr.notices.iter().find(|n| n.rule_id == "STM_060") {
                assert_eq!(n.severity, gtfs_core::Severity::Kritik);
            }
            has(&vr, "STM_060")
        }
        other => panic!("a report is expected: {other:?}"),
    }
}

/// Neighbouring zones share a border, not area (mdb-2052: 3 findings, all wrong).
#[test]
fn stm060_needs_shared_area_not_a_shared_border() {
    let east = "[[[10,0],[20,0],[20,10],[10,10],[10,0]]]";
    // The first vertex lies on the border of the other zone.
    assert!(!stm060_fires_for("[[[10,3],[10,7],[0,7],[0,3],[10,3]]]", east), "part of a side");
    assert!(!stm060_fires_for("[[[10,0],[10,10],[0,10],[0,0],[10,0]]]", east), "a whole side");
    assert!(!stm060_fires_for("[[[20,10],[30,10],[30,20],[20,20],[20,10]]]", east), "one corner");
    // At the equator 0.00001 degrees are 1.1 m: slivers of 0.6 and 1.9 m2.
    let west = |x: &str, y: &str| format!("[[[0,0],[{x},0],[{x},{y}],[0,{y}],[0,0]]]");
    assert!(!stm060_fires_for(&west("10.00001", "0.000005"), east), "rounding of a coordinate");
    assert!(stm060_fires_for(&west("10.00001", "0.000015"), east), "more than 1 m2");
}

#[test]
fn stm060_finds_shared_area_whatever_the_shapes() {
    let square = "[[[0,0],[10,0],[10,10],[0,10],[0,0]]]";
    // The same outline under two ids, starting at another corner: no edges cross.
    assert!(stm060_fires_for(square, "[[[10,10],[0,10],[0,0],[10,0],[10,10]]]"), "same outline");
    assert!(stm060_fires_for(square, "[[[0,0],[5,0],[5,5],[0,5],[0,0]]]"), "inside, on the border");
    assert!(stm060_fires_for(square, "[[[4,4],[6,4],[6,6],[4,6],[4,4]]]"), "wholly inside");
    // A cross: neither zone has a vertex in the other.
    assert!(stm060_fires_for("[[[0,4],[10,4],[10,6],[0,6],[0,4]]]", "[[[4,0],[6,0],[6,10],[4,10],[4,0]]]"), "a cross");
    // A thin spike whose shared part lies between two neighbouring vertex heights.
    assert!(stm060_fires_for("[[[0,0],[10,5],[0,10],[0,0]]]", "[[[20,0],[9.99,5.001],[20,10],[20,0]]]"), "two tips");
    // A town cut out of the zone around it is not shared; a zone larger than the hole is.
    let ring = "[[[0,0],[10,0],[10,10],[0,10],[0,0]],[[3,3],[3,7],[7,7],[7,3],[3,3]]]";
    assert!(!stm060_fires_for(ring, "[[[3,3],[7,3],[7,7],[3,7],[3,3]]]"), "fills the hole");
    assert!(stm060_fires_for(ring, "[[[2,3],[7,3],[7,7],[2,7],[2,3]]]"), "reaches over the hole");
}

#[test]
fn stm060_silent_when_zones_are_spatially_disjoint() {
    // Z1 and Z3 never intersect → the provision is not violated.
    static ST: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
        T1,Z1,1,08:00:00,10:00:00,2,2\nT1,Z3,2,09:00:00,11:00:00,2,2\n";
    assert!(!stm060_fires(ST), "ayrık bölgelerde STM_060 çıkmamalı");
}

#[test]
fn stm060_judges_every_pair_of_zones() {
    // Z1 and Z3 are apart, Z3 and Z2 as well; Z1 and Z2 overlap. A second trip has only Z1 and Z3.
    static ST: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
        T1,Z1,1,08:00:00,10:00:00,2,2\nT1,Z3,2,08:00:00,10:00:00,2,2\n\
        T2,Z1,1,08:00:00,10:00:00,2,2\nT2,Z3,2,08:00:00,10:00:00,2,2\nT2,Z2,3,09:00:00,11:00:00,2,2\n";
    let ValidateResult::Ok(vr) = run(&flex_overlap_feed(ZONES, ST)) else { panic!("a report is expected") };
    let trips: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "STM_060").filter_map(|n| n.entity_id.as_deref()).collect();
    assert_eq!(trips, ["T2"]);
}

#[test]
fn stm060_silent_when_time_windows_do_not_overlap() {
    // The zones intersect, but the windows are consecutive and do not overlap.
    static ST: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
        T1,Z1,1,08:00:00,10:00:00,2,2\nT1,Z2,2,10:00:00,12:00:00,2,2\n";
    assert!(
        !stm060_fires(ST),
        "çakışmayan pencerelerde STM_060 çıkmamalı"
    );
}

#[test]
fn stm060_silent_when_behaviour_does_not_overlap() {
    // The zone and time overlap, but one allows ONLY pickup and the other ONLY drop-off.
    // pickup_type=1 → no pickup · drop_off_type=1 → no drop-off.
    static ST: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
        T1,Z1,1,08:00:00,10:00:00,2,1\nT1,Z2,2,09:00:00,11:00:00,1,2\n";
    assert!(
        !stm060_fires(ST),
        "davranış örtüşmesi yoksa STM_060 çıkmamalı"
    );
}

#[test]
fn stm060_silent_across_different_trips() {
    // The provision applies to records with the SAME trip_id. Different trips are allowed.
    static ST: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
        T1,Z1,1,08:00:00,10:00:00,2,2\nT2,Z2,1,09:00:00,11:00:00,2,2\n";
    assert!(!stm060_fires(ST), "farklı trip'lerde STM_060 çıkmamalı");
}

#[test]
fn stm060_silent_for_two_records_in_the_same_zone() {
    // 🔴 MOST IMPORTANT NEGATIVE TEST. The Spec ITSELF requires this:
    // *"Travel within the same location group or GeoJSON location requires two records in
    // stop_times.txt with the same location_group_id or location_id."*
    // Two records for the same zone are the only representation of travel WITHIN that zone.
    //
    // My first implementation treated this as a violation and produced **21 false positives**
    // in `ch-odv-flex`/`mdb-2053`; MobilityData applies the same rule
    // (`overlapping_zone_and_pickup_drop_off_window`) yet stays SILENT on that feed.
    // Treating something the Spec requires in one place as forbidden elsewhere repeats the `PTH_017` mistake.
    static ST: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
        T1,Z1,1,07:00:00,11:00:00,2,2\nT1,Z1,2,07:00:00,11:00:00,2,2\n";
    assert!(
        !stm060_fires(ST),
        "aynı bölgedeki iki kayıt bölge-içi seyahattir, STM_060 çıkmamalı"
    );
}

#[test]
fn loc011_flags_hole_touching_shell_at_two_points() {
    // OpenGIS 6.1.11 clause 5: the interior must be CONNECTED. If a hole touches the outer ring
    // at TWO points, the polygon interior is split between those contacts.
    // ⚠️ Clause 3 allows tangency at ONE point → the negative test below protects that case.
    assert!(
        loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,10],[10,10],[10,0],[0,0]],
             [[0,3],[5,5],[0,7],[0,3]]]}"#
        ),
        "kabuğa iki noktada dokunan delik iç kısmı böler → LOC_011"
    );
}

#[test]
fn loc011_silent_when_hole_touches_shell_at_one_point() {
    // Tangency at one point is EXPLICITLY allowed by 6.1.11. Firing here would repeat
    // the `PTH_017` mistake.
    assert!(
        !loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,10],[10,10],[10,0],[0,0]],
             [[0,5],[3,7],[3,3],[0,5]]]}"#
        ),
        "tek noktada teğet delik 6.1.11'e göre GEÇERLİDİR"
    );
}

/// The contact point decides nothing, whichever edge it is on. Ray casting put a point on a right
/// edge outside and one on a left edge inside, so both valid polygons were reported (tdg-81651
/// `hole_outside_outer_ring`, tdg-81394 `nested_holes`).
#[test]
fn loc011_ignores_the_contact_point_of_two_rings() {
    let shell = "[[0,0],[0,10],[10,10],[10,0],[0,0]]";
    let fires = |holes: &str| {
        loc011_fires(&format!(
            r#"{{"type":"Polygon","coordinates":[{shell},{holes}]}}"#
        ))
    };
    for contact in ["[10,5],[8,6],[8,4],[10,5]", "[5,10],[6,8],[4,8],[5,10]", "[10,10],[8,9],[9,8],[10,10]"] {
        assert!(!fires(&format!("[{contact}]")), "valid: hole touches the shell once: {contact}");
    }
    let hole = "[[4,4],[4,6],[6,6],[6,4],[4,4]]";
    for contact in ["[4,5],[2,6],[2,4],[4,5]", "[5,4],[6,2],[4,2],[5,4]", "[4,4],[3,2],[2,3],[4,4]"] {
        assert!(!fires(&format!("{hole},[{contact}]")), "valid: holes touch once: {contact}");
    }
    // The other vertices still decide.
    assert!(fires("[[10,5],[12,6],[12,4],[10,5]]"), "hole outside the shell");
    assert!(fires(&format!("{hole},[[4,5],[5,5.5],[5,4.5],[4,5]]")), "hole inside a hole");
}

#[test]
fn loc011_flags_two_holes_touching_at_two_points() {
    assert!(
        loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,20],[20,20],[20,0],[0,0]],
             [[2,2],[2,8],[8,8],[8,2],[2,2]],
             [[8,2],[8,8],[14,8],[14,2],[8,2]]]}"#
        ),
        "iki noktada dokunan iki delik iç kısmı böler → LOC_011"
    );
}

// ── ARC_022: file row-count threshold — THREE emit sites ──────────────────────
//
// Issue #71. Until 2026-08-07 the threshold was HARDCODED in three places (`k1_parse`,
// `k2::shapes`, `k2::stop_times`), and the rule could not have a fixture because K1's
// `parse()` accepted no `ValidatorConfig` — the ledger recorded "requires 1M rows, cannot be inline".
// The correct reason was "the signature does not accept config"; the signature changed.
//
// ⚠️ The fixture (emit_proof) proves ONLY the K1 path. All three emit sites must read
// the same config field; here all three are measured separately, and silence at a row
// count EQUAL to the threshold (boundary behavior) is also verified.
//
// ⚠️ KNOWN GAP (NOT CLOSED in this round): `trips.txt` and `calendar_dates.txt` are streamed
// in K1 (`rows` stays empty), and K2 has NO ARC_022 emit sites → the rule stays silent for
// any row count in these two files. Closing it would produce new findings (feeds with 8M-row
// calendar_dates exist), so it is a behavior change; #71's scope is evidence, not scope expansion.

fn arc022_rows(file: &str, n: usize) -> String {
    let mut s = String::new();
    match file {
        "stops.txt" => {
            s.push_str("stop_id,stop_name,stop_lat,stop_lon\n");
            for i in 1..=n {
                s.push_str(&format!("S{i},Stop{i},41.{:03},29.{:03}\n", i, i));
            }
        }
        "stop_times.txt" => {
            s.push_str("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
            for i in 1..=n {
                s.push_str(&format!("T1,06:{:02}:00,06:{:02}:00,S1,{i}\n", i, i));
            }
        }
        "shapes.txt" => {
            s.push_str("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n");
            for i in 1..=n {
                s.push_str(&format!("SH1,41.{:03},29.{:03},{i}\n", i, i));
            }
        }
        "trips.txt" => {
            s.push_str("route_id,service_id,trip_id\n");
            for i in 1..=n {
                s.push_str(&format!("R1,SVC1,T{i}\n"));
            }
        }
        "calendar_dates.txt" => {
            s.push_str("service_id,date,exception_type\n");
            for i in 1..=n {
                s.push_str(&format!("SVC1,2026{:02}{:02},2\n", 1 + i / 28, 1 + i % 28));
            }
        }
        other => panic!("beklenmeyen dosya: {other}"),
    }
    s
}

/// Builds `file` with `n` rows and returns whether ARC_022 fires for THAT FILE.
/// Threshold `max_file_rows = 10` (config lower bound) — no need to build a 1M-row ZIP.
fn arc022_fires_for(file: &str, n: usize) -> bool {
    let body = arc022_rows(file, n);
    let mut files = base_files();
    if let Some(slot) = files.iter_mut().find(|(name, _)| *name == file) {
        slot.1 = Box::leak(body.clone().into_bytes().into_boxed_slice());
    } else {
        files.push((
            Box::leak(file.to_string().into_boxed_str()),
            Box::leak(body.clone().into_bytes().into_boxed_slice()),
        ));
    }
    let cfg = ValidatorConfig {
        max_file_rows: 10,
        ..ValidatorConfig::default()
    };
    match validate_bytes(&make_zip(&files), &cfg, TODAY) {
        ValidateResult::Ok(vr) => vr
            .notices
            .iter()
            .any(|n| n.rule_id == "ARC_022" && n.entity_id.as_deref() == Some(file)),
        other => panic!("fatal beklenmiyordu: {other:?}"),
    }
}

#[test]
fn arc022_fires_on_k1_non_streamed_file() {
    // stops.txt is read outside the stream path → the threshold is read in k1_parse.
    assert!(
        arc022_fires_for("stops.txt", 11),
        "11 satır > eşik 10 → stops.txt için ARC_022 çıkmalı"
    );
}

#[test]
fn arc022_fires_on_k2_stop_times_stream() {
    // stop_times.txt is streamed in K1; K2 emits ARC_022 (rows is empty in K1).
    assert!(
        arc022_fires_for("stop_times.txt", 11),
        "11 satır > eşik 10 → stop_times.txt için ARC_022 çıkmalı"
    );
}

#[test]
fn arc022_fires_on_k2_shapes_stream() {
    assert!(
        arc022_fires_for("shapes.txt", 11),
        "11 satır > eşik 10 → shapes.txt için ARC_022 çıkmalı"
    );
}

// ── issue #75: the remaining TWO stream files ─────────────────────────────────
// `trips.txt` and `calendar_dates.txt` are also streamed in K1, but they had NO emit sites
// in K2 → the rule stayed silent for any row count in those files. The check is now in one
// PASS in `k2/mod.rs`; these two tests lock in that coverage.

#[test]
fn arc022_fires_on_k2_trips_stream() {
    assert!(
        arc022_fires_for("trips.txt", 11),
        "11 satır > eşik 10 → trips.txt için ARC_022 çıkmalı"
    );
}

#[test]
fn arc022_fires_on_k2_calendar_dates_stream() {
    assert!(
        arc022_fires_for("calendar_dates.txt", 11),
        "11 satır > eşik 10 → calendar_dates.txt için ARC_022 çıkmalı"
    );
}

#[test]
fn arc022_silent_at_the_threshold_on_every_path() {
    // Boundary: a row count EQUAL to the threshold is NOT a violation (`>` comparison).
    for file in [
        "stops.txt",
        "stop_times.txt",
        "shapes.txt",
        "trips.txt",
        "calendar_dates.txt",
    ] {
        assert!(
            !arc022_fires_for(file, 10),
            "{file}: eşiğe eşit (10) satır ARC_022 üretmemeli"
        );
    }
}

#[test]
fn arc022_notice_order_is_stable_across_runs() {
    // ⚠️ This test is NOT the guard for K2 ordering — measured on 2026-08-07: K7 itself guarantees
    // alphabetical output (`notice_order_key` sorts ARC_022 by `entity_id`); this test still passed
    // when K2's `sort` was removed. The unit test that checks that ordering is
    // birim testi `k2/mod.rs::files_over_row_limit_is_alphabetical_and_strict`.
    // The claim here is narrower but real: end-to-end output order is STABLE and alphabetical.
    let mut files = base_files();
    for name in ["shapes.txt", "trips.txt", "calendar_dates.txt"] {
        let body = Box::leak(arc022_rows(name, 11).into_bytes().into_boxed_slice());
        match files.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = body,
            None => files.push((name, body)),
        }
    }
    let cfg = ValidatorConfig {
        max_file_rows: 10,
        ..ValidatorConfig::default()
    };
    let zip = make_zip(&files);
    let order = |vr: &gtfs_core::ValidationResult| -> Vec<String> {
        vr.notices
            .iter()
            .filter(|n| n.rule_id == "ARC_022")
            .map(|n| n.entity_id.clone().unwrap_or_default())
            .collect()
    };
    let first = match validate_bytes(&zip, &cfg, TODAY) {
        ValidateResult::Ok(vr) => order(&vr),
        other => panic!("fatal beklenmiyordu: {other:?}"),
    };
    assert_eq!(
        first,
        vec!["calendar_dates.txt", "shapes.txt", "trips.txt"],
        "ARC_022 bulguları dosya adına göre sıralı gelmeli"
    );
    for _ in 0..5 {
        let again = match validate_bytes(&zip, &cfg, TODAY) {
            ValidateResult::Ok(vr) => order(&vr),
            other => panic!("fatal beklenmiyordu: {other:?}"),
        };
        assert_eq!(again, first, "aynı girdi aynı sırayı vermeli");
    }
}

// ── LOC_011 · 6.1.11 clause 5 REMAINDER: contact graph cycle (issue #74) ─────
//
// Until 2026-08-07 the measured criterion was "two rings touch at TWO points"; that is
// the shortest cycle in the contact graph (two parallel edges). Remainder: three rings can
// also close a cycle by touching pairwise at ONE point and split the interior. The criterion
// is now the cycle itself — the special case is covered automatically.

#[test]
fn loc011_flags_three_holes_touching_pairwise_in_a_chain() {
    // A–B, B–C, C–A: each contact is ONE point (clause 3 allows each individually), but together
    // they close a cycle → the enclosed area is CUT OFF from the rest of the interior.
    // The holes do not touch the shell; the cycle is only among the holes.
    assert!(
        loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,20],[20,20],[20,0],[0,0]],
             [[2,2],[12,2],[2,12],[2,2]],
             [[18,4],[18,12],[12,2],[18,4]],
             [[4,18],[2,12],[18,12],[4,18]]]}"#
        ),
        "üçgen temas zinciri iç kısmı böler → LOC_011"
    );
}

#[test]
fn loc011_silent_on_open_chain_of_single_point_contacts() {
    // A–B and B–C touch at one point each, C–A does NOT → the graph is a TREE, with no cycle.
    // The interior remains CONNECTED because one can go around the pinch points.
    // This proves that the cycle criterion does not become a false positive (`PTH_017` lesson).
    assert!(
        !loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,20],[20,20],[20,0],[0,0]],
             [[2,2],[12,2],[2,12],[2,2]],
             [[18,4],[18,12],[12,2],[18,4]],
             [[4,18],[6,14],[18,12],[4,18]]]}"#
        ),
        "kapanmayan temas zinciri iç kısmı bölmez, LOC_011 çıkmamalı"
    );
}

#[test]
fn loc011_flags_ring_that_touches_itself() {
    // Figure-eight shell: it visits corner (5,5) TWICE. `ring_is_simple` cannot see this
    // — tangency deliberately does not count as an "intersection" — but the interior splits
    // into two lobes, violating clause 5 (a SELF-LOOP in the contact graph).
    assert!(
        loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[10,0],[5,5],[10,10],[0,10],[5,5],[0,0]]]}"#
        ),
        "kendine dokunan ring iç kısmı böler → LOC_011"
    );
}

/// Several rings may meet at ONE point: that encloses nothing, so the polygon is valid (JTS agrees).
#[test]
fn loc011_silent_when_rings_meet_at_one_point() {
    for rings in [
        // two holes and the shell at (0,6)
        "[[0,0],[10,0],[10,10],[0,10],[0,0]],[[0,6],[2,1],[8,4],[0,6]],[[0,6],[3,7],[9,8],[0,6]]",
        // three holes at (5,5)
        "[[0,0],[10,0],[10,10],[0,10],[0,0]],[[5,5],[7,5],[7,6],[5,5]],[[5,5],[5,7],[4,7],[5,5]],[[5,5],[3,5],[3,4],[5,5]]",
    ] {
        assert!(!loc011_fires(&format!(r#"{{"type":"Polygon","coordinates":[{rings}]}}"#)), "{rings}");
    }
}

/// A vertex written twice in a row must not hide a spike, and a ring needs three points.
#[test]
fn loc011_looks_through_repeated_vertices() {
    for ring in [
        "[1,2],[5,6],[5,6],[3,4],[4,4],[1,2]",
        "[2,3],[1,2],[2,2],[2,2],[0,2],[2,3]",
        "[3,2],[3,2],[3,2],[3,2]",
        "[3,2],[4,2],[4,2],[3,2]",
    ] {
        assert!(loc011_fires(&format!(r#"{{"type":"Polygon","coordinates":[[{ring}]]}}"#)), "{ring}");
    }
}

#[test]
fn loc011_silent_on_duplicate_consecutive_vertex() {
    // A CONSECUTIVE repeated coordinate (zero-length edge) is common in real data and is
    // NOT a self-contact. If self-contact checking did not skip adjacent indices, this common
    // imperfection would immediately become a false positive.
    assert!(
        !loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,10],[0,10],[10,10],[10,0],[0,0]]]}"#
        ),
        "ardışık yinelenen köşe öz-temas değildir, LOC_011 çıkmamalı"
    );
}

#[test]
fn loc011_silent_on_collinear_vertex_on_a_straight_edge() {
    // The intermediate vertex ((0,5)) on a straight edge lies on its neighboring edges;
    // it does NOT count as self-contact. Otherwise every densified boundary would fail.
    assert!(
        !loc011_fires(
            r#"{"type":"Polygon","coordinates":[
             [[0,0],[0,5],[0,10],[10,10],[10,0],[0,0]]]}"#
        ),
        "düz kenar üzerindeki ara köşe öz-temas değildir, LOC_011 çıkmamalı"
    );
}

// ── ARC_033: RFC 4180 quote rule ───────────────────────────────────────────────
//
// 🔴 First real FALSIFIER (2026-08-07, external reading). The tokenizer's unquoted-field branch
// stopped only at `,`, LF, and CR; `"` counted as an ordinary character. Thus the Spec's TWO hard
// provisions (`Pfedb83cf`, `Pa4c60372`) were counted INDIRECTLY through `ARC_013` in the ledger,
// while the violation was actually NEVER visible — measured: the finding set matched a valid feed EXACTLY.
//
// ⚠️ Making the rule MEASURABLE requires knowing field boundaries: `"12"" Street"`
// (valid) and `12" Street` (violation) produce the SAME value. The decision therefore belongs in the tokenizer.

fn arc033_feed(stops: &str) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    let body: &'static [u8] = Box::leak(stops.to_string().into_bytes().into_boxed_slice());
    for slot in files.iter_mut() {
        if slot.0 == "stops.txt" {
            slot.1 = body;
        }
    }
    files
}

fn arc033_fires(stops: &str) -> bool {
    match run(&arc033_feed(stops)) {
        ValidateResult::Ok(vr) => has(&vr, "ARC_033"),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn arc033_flags_bare_quote_in_unquoted_field() {
    assert!(
        arc033_fires(
            "stop_id,stop_name,stop_lat,stop_lon\nS1,12\" Street,41.0,29.0\nS2,Stop2,41.1,29.1\n"
        ),
        "tırnaksız alandaki tırnak RFC 4180 ihlalidir → ARC_033"
    );
}

#[test]
fn arc033_flags_characters_after_a_closing_quote() {
    // `"Broadway"Ave` — the inner quote is NOT ESCAPED. Until now the tokenizer silently
    // split the record; ARC_012 appeared, but the reason was not recorded anywhere.
    assert!(arc033_fires(
        "stop_id,stop_name,stop_lat,stop_lon\nS1,\"Broadway\"Ave,41.0,29.0\nS2,Stop2,41.1,29.1\n"
    ), "kapanış tırnağından sonra karakter RFC 4180 ihlalidir → ARC_033");
}

#[test]
fn arc033_silent_on_a_quoted_header_after_a_bom() {
    // jbda-shinjobankotsu: every value quoted and a BOM in front. The streamed files (trips,
    // stop_times, shapes, calendar_dates) kept the BOM, so the first header cell looked unquoted.
    let mut files = base_files();
    for (_, body) in files.iter_mut() {
        let text = std::str::from_utf8(body).unwrap();
        assert!(!text.contains('"'));
        let quoted = text
            .lines()
            .map(|line| format!("\"{}\"\n", line.replace(',', "\",\"")))
            .collect::<String>();
        *body = Box::leak(format!("\u{feff}{quoted}").into_bytes().into_boxed_slice());
    }
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(has(&vr, "ARC_010"), "the BOM itself is still reported");
            let hits: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "ARC_033").collect();
            assert!(hits.is_empty(), "{hits:?}");
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

/// A repeated trip_id: one row's service_id only has a stray space, the other row's is really
/// undefined (TRP_003). The second must not be taken for the first.
#[test]
fn a_calendar_finding_is_judged_by_its_own_row_when_the_trip_id_is_repeated() {
    for (rule, service) in [("TRP_003", "NONE"), ("OPR_011", "E1")] {
        let mut files = base_files();
        let mut append = |name: &str, tail: String| {
            let body = &mut files.iter_mut().find(|(n, _)| *n == name).unwrap().1;
            let text = std::str::from_utf8(body).unwrap().trim_end();
            *body = Box::leak(format!("{text}\n{tail}").into_bytes().into_boxed_slice());
        };
        append("calendar.txt", "E1,0,0,0,0,0,0,0,20260101,20271231\n".into());
        let calendar = std::str::from_utf8(CALENDAR).unwrap();
        let used = calendar.lines().nth(1).unwrap().split(',').next().unwrap();
        append("trips.txt", format!("R1,{service},DUP\nR1, {used},DUP\n"));
        let ValidateResult::Ok(vr) = run(&files) else { panic!("a report is expected") };
        assert!(has(&vr, rule), "{rule}: hidden by the other row of the trip");
    }
}

/// A trip without a service_id has no calendar: TRP_035 says so. OPR_011 used to report it as a
/// calendar named '' without an active day, next to the calendars that really have none.
#[test]
fn opr011_does_not_report_a_blank_service_id_as_a_calendar() {
    let mut files = base_files();
    let mut append = |name: &str, tail: &str| {
        let body = &mut files.iter_mut().find(|(n, _)| *n == name).unwrap().1;
        let text = std::str::from_utf8(body).unwrap().trim_end();
        *body = Box::leak(format!("{text}\n{tail}").into_bytes().into_boxed_slice());
    };
    append("calendar.txt", "E1,0,0,0,0,0,0,0,20260101,20271231\n");
    append("trips.txt", "R1,,B1\nR1,  ,B2\nR1,E1,B3\n");
    let ValidateResult::Ok(vr) = run(&files) else { panic!("a report is expected") };
    let of = |rule: &str| vr.notices.iter().filter(|n| n.rule_id == rule).collect::<Vec<_>>();
    let calendars: Vec<_> = of("OPR_011").iter().filter_map(|n| n.entity_id.clone()).collect();
    assert_eq!(calendars, ["E1"]);
    assert!(!of("TRP_035").is_empty(), "the blank service_id itself must be reported");
}

/// One CAL_008 is kept per feed. It must be the calendar that ends first, wherever it stands in
/// calendar.txt, and it must say how many others end soon.
#[test]
fn cal008_keeps_the_earliest_end_date_and_counts_the_later_ones() {
    let mut files = base_files();
    let calendar = &mut files.iter_mut().find(|(n, _)| *n == "calendar.txt").unwrap().1;
    let text = std::str::from_utf8(calendar).unwrap().trim_end();
    *calendar = Box::leak(
        format!(
            "{text}\nLATE,1,1,1,1,1,1,1,20260101,20260601\nMID1,1,1,1,1,1,1,1,20260101,20260525\n\
             SOON,1,1,1,1,1,1,1,20260101,20260520\nMID2,1,1,1,1,1,1,1,20260101,20260525\n"
        )
        .into_bytes()
        .into_boxed_slice(),
    );
    let ValidateResult::Ok(vr) = run(&files) else { panic!("a report is expected") };
    let found: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "CAL_008").collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].observed_value.as_deref(), Some("20260520"));
    let get = |key: &str| found[0].details.as_ref().and_then(|d| d.get(key).cloned());
    assert_eq!(get("services").as_deref(), Some("SOON"));
    assert_eq!(get("later_services").as_deref(), Some("3"));
    assert_eq!(get("later_end_dates").as_deref(), Some("20260525:2,20260601:1"));
    assert_eq!(get("last_end_date").as_deref(), Some("20260601"));
}

#[test]
fn arc033_example_shows_the_whole_cell_as_written() {
    // mdb-1271: `"Gen.a.e.f."nila"-Różana"` was reported as `Gen.a.e.f.` — the example stopped
    // at the stray quote and hid exactly the part the planner must fix.
    let feed = arc033_feed(
        "stop_id,stop_name,stop_lat,stop_lon\nS1,\"Gen.a.e.f.\"nila\"-Różana\",41.0,29.0\nS2,Stop2,41.1,29.1\n",
    );
    match run(&feed) {
        ValidateResult::Ok(vr) => {
            let n = vr.notices.iter().find(|n| n.rule_id == "ARC_033").expect("ARC_033 bekleniyor");
            let example = n.details.as_ref().and_then(|d| d.get("example_value")).cloned();
            assert_eq!(example.as_deref(), Some("\"Gen.a.e.f.\"nila\"-Różana\""));
            // The row names its own stop, so the planner can say WHICH stop is broken.
            let d = n.details.as_ref().expect("details");
            assert_eq!(d.get("group_0_value").map(String::as_str), Some("\"Gen.a.e.f.\"nila\"-Różana\""));
            // A broken stop_name in stops.txt names its own stop.
            assert_eq!(d.get("group_0_stop").map(String::as_str), Some("S1"));
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn arc033_groups_rows_by_value() {
    // A planner fixes a VALUE once: 15 rows of one broken name are one group (all counted, first
    // 10 lines kept), 2 rows of another are a second group; the largest group comes first.
    let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
    for i in 1..=17 {
        let name = if i <= 2 { "Main\" St" } else { "12\" Street" };
        stops.push_str(&format!("S{i},{name},41.0,29.0\n"));
    }
    match run(&arc033_feed(&stops)) {
        ValidateResult::Ok(vr) => {
            let n = vr.notices.iter().find(|n| n.rule_id == "ARC_033").expect("ARC_033 bekleniyor");
            let d = n.details.as_ref().expect("details");
            let get = |k: &str| d.get(k).map(String::as_str);
            assert_eq!(get("affected_rows"), Some("17"));
            assert_eq!(get("group_0_value"), Some("12\" Street"));
            assert_eq!(get("group_0_rows"), Some("15"));
            assert_eq!(get("group_0_field"), Some("stop_name"));
            assert_eq!(get("group_0_lines"), Some("4, 5, 6, 7, 8, 9, 10, 11, 12, 13"), "ilk 10 satır");
            assert_eq!(get("group_0_ids").map(|v| v.split(',').count()), Some(15), "durakların hepsi");
            assert_eq!(get("group_1_value"), Some("Main\" St"));
            assert_eq!(get("group_1_rows"), Some("2"));
            assert!(get("group_2_value").is_none());
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
    // Past 100 distinct values the rest is counted, not grouped.
    let mut big = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
    for i in 1..=150 {
        big.push_str(&format!("S{i},{i}\" Street,41.0,29.0\n"));
    }
    match run(&arc033_feed(&big)) {
        ValidateResult::Ok(vr) => {
            let n = vr.notices.iter().find(|n| n.rule_id == "ARC_033").expect("ARC_033 bekleniyor");
            let d = n.details.as_ref().expect("details");
            assert_eq!(d.get("affected_rows").map(String::as_str), Some("150"));
            assert!(d.get("group_99_value").is_some());
            assert!(d.get("group_100_value").is_none(), "en çok 100 değer");
            assert_eq!(d.get("ungrouped_rows").map(String::as_str), Some("50"));
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn arc033_groups_padding_after_the_closing_quote_by_column() {
    // mdb-213: `"100"␠␠␠` — every value differs, the fault (blanks after the closing quote) is
    // the same, so all rows form ONE group per column instead of one group per value.
    let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
    for i in 1..=4 {
        stops.push_str(&format!("S{i},\"Stop{i}\"   ,41.0,29.0\n"));
    }
    stops.push_str("S5,\"Main \"X\"\",41.0,29.0\n");
    match run(&arc033_feed(&stops)) {
        ValidateResult::Ok(vr) => {
            let n = vr.notices.iter().find(|n| n.rule_id == "ARC_033").expect("ARC_033 bekleniyor");
            let d = n.details.as_ref().expect("details");
            let get = |k: &str| d.get(k).map(String::as_str);
            assert_eq!(get("affected_rows"), Some("5"));
            assert_eq!(get("group_0_rows"), Some("4"), "dolgulu satırlar tek grup");
            assert_eq!(get("group_0_issue"), Some("spaces_after_closing_quote"));
            assert_eq!(get("group_0_value"), Some("\"Stop1\"   "));
            assert_eq!(get("group_1_rows"), Some("1"));
            assert!(get("group_1_issue").is_none(), "içteki tırnak ayrı tür");
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn arc033_headsign_that_is_a_stop_name_names_the_stop_and_routes() {
    // mdb-1151: the export writes each stop's name into stop_headsign and leaves its quotes
    // unescaped; the planner must fix that ONE stop name, so the group names the stop and routes.
    let mut files = base_files();
    let stops: &'static [u8] = b"stop_id,stop_name,stop_lat,stop_lon\nS1,Hotel Sowa,41.0,29.0\nS2,Stop2,41.1,29.1\n";
    let st: &'static [u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n\
        T1,08:00:00,08:00:00,S1,1,\"Hotel \"Sowa\"\"\nT1,08:10:00,08:10:00,S2,2,\"Sto\"p2\"\n";
    for slot in files.iter_mut() {
        match slot.0 {
            "stops.txt" => slot.1 = stops,
            "stop_times.txt" => slot.1 = st,
            _ => {}
        }
    }
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let n = vr.notices.iter().find(|n| n.rule_id == "ARC_033").expect("ARC_033 bekleniyor");
            let d = n.details.as_ref().expect("details");
            let value_of = |stop: &str| (0..2).find(|i| d.get(&format!("group_{i}_stop")).map(String::as_str) == Some(stop));
            let i = value_of("S1").expect("Hotel Sowa durağı adıyla eşleşmeli");
            assert_eq!(d.get(&format!("group_{i}_routes")).map(String::as_str), Some("R1"));
            assert_eq!(d.get(&format!("group_{i}_trip")).map(String::as_str), Some("T1"));
            assert!(d.get(&format!("group_{i}_ids")).is_none(), "sefer listesi çıktıya yazılmaz");
            // `"Sto"p2"` is "Stop2" once the quotes are set aside: it names S2 too. Both rows
            // count — line 2 used to be swallowed by K1's header-only pass (1-row summary).
            assert!(value_of("S2").is_some(), "tırnaklar dışında aynı ad eşleşir");
            assert_eq!(d.get("affected_rows").map(String::as_str), Some("2"));
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn arc033_marks_a_cut_cell() {
    let long = format!("\"{}\"x", "a".repeat(100));
    let stops = format!("stop_id,stop_name,stop_lat,stop_lon\nS1,{long},41.0,29.0\n");
    match run(&arc033_feed(&stops)) {
        ValidateResult::Ok(vr) => {
            let n = vr.notices.iter().find(|n| n.rule_id == "ARC_033").expect("ARC_033 bekleniyor");
            let v = n.details.as_ref().and_then(|d| d.get("group_0_value")).cloned().unwrap_or_default();
            assert_eq!(v.chars().count(), 81, "80 karakter + …: {v}");
            assert!(v.ends_with('…'), "kesilen hücre … ile bitmeli: {v}");
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn arc033_silent_on_correctly_escaped_quotes() {
    // 🔴 FALSE-POSITIVE GUARD. When parsed, this row produces the value `12" Street` —
    // the SAME value as the violating form. If the rule inspected the value, it would fire here
    // too and reject valid data (`PTH_017` mistake).
    assert!(!arc033_fires(
        "stop_id,stop_name,stop_lat,stop_lon\nS1,\"12\"\" Street\",41.0,29.0\nS2,Stop2,41.1,29.1\n"
    ), "doğru kaçırılmış tırnak GEÇERLİDİR, ARC_033 çıkmamalı");
}

#[test]
fn arc033_silent_on_quoted_value_containing_a_comma() {
    // A value containing a comma satisfies the rule when it is quoted.
    assert!(!arc033_fires(
        "stop_id,stop_name,stop_lat,stop_lon\nS1,\"Main St, North\",41.0,29.0\nS2,Stop2,41.1,29.1\n"
    ), "tırnaklanmış virgül GEÇERLİDİR, ARC_033 çıkmamalı");
}

#[test]
fn arc033_silent_on_a_feed_with_no_quotes_at_all() {
    assert!(
        !arc033_fires(
            "stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\n"
        ),
        "tırnaksız temiz feed ARC_033 üretmemeli"
    );
}

#[test]
fn arc033_reports_one_summary_per_file_not_one_per_row() {
    // ARC_032/DQ_016 pattern: per-row emission for a feed with 1,176 marked stop names
    // overwhelms the scanner. The summary says how many ROWS were affected.
    let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
    for i in 1..=5 {
        stops.push_str(&format!("S{i},{i}\" Street,41.{i:03},29.{i:03}\n"));
    }
    match run(&arc033_feed(&stops)) {
        ValidateResult::Ok(vr) => {
            let hits: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "ARC_033")
                .collect();
            assert_eq!(
                hits.len(),
                1,
                "dosya başına TEK özet bekleniyor, gelen: {}",
                hits.len()
            );
            let observed = hits[0].observed_value.clone().unwrap_or_default();
            assert!(
                observed.starts_with("rows=5;"),
                "özet satır sayısını taşımalı: {observed}"
            );
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn arc033_covers_streamed_files_too() {
    // ⚠️ `trips.txt` is STREAMED in K1 (`rows` stays empty) — tokenize_csv sees only the header.
    // Body scanning happens in `csv_scan`; if the two scanners diverged, the same file would stay
    // silent in stream mode. This would repeat the scope gap seen in ARC_022.
    let mut files = base_files();
    let trips: &'static [u8] = Box::leak(
        "route_id,service_id,trip_id,trip_headsign\nR1,SVC1,T1,5\" Line\n"
            .to_string()
            .into_bytes()
            .into_boxed_slice(),
    );
    for slot in files.iter_mut() {
        if slot.0 == "trips.txt" {
            slot.1 = trips;
        }
    }
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices
                .iter()
                .any(|n| {
                let d = n.details.as_ref();
                n.rule_id == "ARC_033"
                    && n.entity_id.as_deref() == Some("trips.txt")
                    // The stream reader must keep the whole cell, quote included, and its column.
                    && d.and_then(|d| d.get("group_0_value")).map(String::as_str) == Some("5\" Line")
                    && d.and_then(|d| d.get("group_0_field")).map(String::as_str) == Some("trip_headsign")
            }),
            "akış modundaki trips.txt için de ARC_033 çıkmalı, hücre tam ve sütun adıyla"
        ),
        other => panic!("Ok beklendi: {other:?}"),
    }
}

// ── P71943a6f: file and field names are CASE-SENSITIVE ────────────────────────
//
// Spec (File Requirements): *"All file and field names are case-sensitive."* Because this sentence
// carries no modal, it was absent from the CATALOG until 2026-08-07 (issue #81) — so it could not
// be adjudicated or counted as orphaned. The behavior was already correct but NOT WRITTEN DOWN;
// bu testler onu sabitler.

#[test]
fn case_sensitivity_wrong_case_file_is_not_the_required_file() {
    // `Stops.txt` ≠ `stops.txt`. A wrong-case file does NOT count as required → PARTIAL.
    let mut files = base_files();
    for slot in files.iter_mut() {
        if slot.0 == "stops.txt" {
            slot.0 = "Stops.txt";
        }
    }
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert_eq!(vr.status, gtfs_core::ValidationStatus::Partial);
            assert!(vr.notices.iter().any(|n| n.rule_id == "ARC_004"));
        }
        other => panic!("Partial Ok beklendi, gelen: {other:?}"),
    }
}

#[test]
fn case_sensitivity_wrong_case_required_column_is_missing() {
    // `STOP_ID` ≠ `stop_id` → required column MISSING (ARC_025) + unknown column (ARC_017).
    let files =
        arc033_feed("STOP_ID,stop_name,stop_lat,stop_lon\nS1,A,41.0,29.0\nS2,B,41.1,29.1\n");
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                has(&vr, "ARC_025"),
                "yanlış-case zorunlu sütun ARC_025 üretmeli"
            );
            assert!(
                has(&vr, "ARC_017"),
                "yanlış-case sütun bilinmeyen sütun olarak da görünmeli"
            );
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn case_sensitivity_correct_case_stays_silent() {
    // Guard: correct casing must produce neither rule.
    let files =
        arc033_feed("stop_id,stop_name,stop_lat,stop_lon\nS1,A,41.0,29.0\nS2,B,41.1,29.1\n");
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(!has(&vr, "ARC_025"), "doğru yazımda ARC_025 çıkmamalı");
            assert!(!has(&vr, "ARC_017"), "doğru yazımda ARC_017 çıkmamalı");
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

// ── issue #85: ID fields were silently trimmed before PK/FK checks ─────────────
//
// 🔴 5th audit round. `get_trimmed_field`/`get_col` trimmed every value, and IDs were built
// from the trimmed value. `" A "` and `A` are not the same LEXICAL value; PK/FK semantics are
// strict. Two cases measured on `main = 44d516d8`:
//   1) stops `" A "` + stop_times FK `A` → matched (fabricated FK SUCCESS)
//   2) stops has `A` and `" A "` → `STP_001` duplicate (fabricated CLASH)
// Extra whitespace is a separate quality signal, already reported by `DQ_016`.

fn id_ws_feed(stops: &'static str, stop_times: &'static str) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    for slot in files.iter_mut() {
        match slot.0 {
            "stops.txt" => slot.1 = stops.as_bytes(),
            "stop_times.txt" => slot.1 = stop_times.as_bytes(),
            _ => {}
        }
    }
    files
}

#[test]
fn id85_padded_stop_id_does_not_satisfy_a_reference_to_the_bare_id() {
    // stops defines only `" A "`; stop_times refers to `A` → the FK must NOT be satisfied.
    let files = id_ws_feed(
        "stop_id,stop_name,stop_lat,stop_lon\n\" A \",Bosluklu,41.0,29.0\nS2,Iki,41.1,29.1\n",
        "trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
         T1,08:00:00,08:00:00,A,1\nT1,08:10:00,08:10:00,S2,2\n",
    );
    // The raw join still breaks (identity is not trimmed), so STM_002 is born — but since the
    // trimmed join holds, it is a whitespace derivative: declared under the stops.txt DQ_016
    // root instead of being reported as a Critical undefined stop (same as TRP_003, 2026-09-18).
    let (notices, declared) = join_run(&files);
    assert!(
        !notices.iter().any(|n| n.rule_id == "STM_002"),
        "STM_002 is a derivative of the padded stop_id, not a separate finding"
    );
    assert!(
        declared.get("stops.txt").is_some_and(|r| r.contains("STM_002")),
        "`A` referansı `\" A \"` ile ham eşleşmez; STM_002 stops.txt DQ_016 altında beyan edilmeli: {declared:?}"
    );
}

#[test]
fn id85_padded_and_bare_ids_are_not_duplicates() {
    // `A` and `" A "` are DIFFERENT IDs; reporting a duplicate is a fabricated clash.
    let files = id_ws_feed(
        "stop_id,stop_name,stop_lat,stop_lon\nA,Bir,41.0,29.0\n\" A \",Iki,41.1,29.1\n",
        "trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
         T1,08:00:00,08:00:00,A,1\nT1,08:10:00,08:10:00,A,2\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            !vr.notices.iter().any(|n| n.rule_id == "STP_001"),
            "farklı sözlüksel kimlikler duplicate DEĞİLDİR"
        ),
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn id85_whitespace_only_id_still_reports_the_required_field() {
    // ⚠️ BOUNDARY: whitespace diagnosis USES trimming but does not change the ID. A `stop_id`
    // made only of whitespace must still count as "required field empty" (`STP_002`) — otherwise
    // this fix would LOSE a finding. Extra whitespace also remains reported separately as a quality
    // signal (`DQ_016`).
    let files = id_ws_feed(
        "stop_id,stop_name,stop_lat,stop_lon\n\"   \",Bosluk,41.0,29.0\nS2,Iki,41.1,29.1\n",
        "trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
         T1,08:00:00,08:00:00,S2,1\nT1,08:10:00,08:10:00,S2,2\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                has(&vr, "STP_002"),
                "yalnız boşluktan oluşan stop_id zorunlu-alan ihlalidir"
            );
            assert!(
                has(&vr, "DQ_016"),
                "fazladan boşluk AYRI kalite sinyali olarak kalmalı"
            );
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

// ── issue #112: whitespace root, strict lexical semantics, and cascade gate ───

#[test]
fn whitespace112_keeps_root_and_independent_errors_but_suppresses_derivatives() {
    let files = vec![
        ("agency.txt", AGENCY),
    // The range violation at S1's latitude 91.0 is independent of whitespace and remains;
    // S2's value 41.1 can be reduced to a whitespace-only root.
        ("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1, 91.0,181.0\nS2,Stop2, 41.1,29.1\n" as &[u8]),
    // R1's value 99 is also semantically invalid; R2's value 3 carries only lexical
    // whitespace. The two independent URL errors remain visible as well.
        ("routes.txt", b"route_id,agency_id,route_short_name,route_type,route_url\n\
          R1,1,101, 99,ftp://bad.example\nR2,1,102, 3,ftp://bad.example\n" as &[u8]),
        ("trips.txt", TRIPS),
    // " S1" is the raw FK value. The root finding preserves this value as evidence; STM_002
    // is derived only because the trimmed counterpart of the same record exists in stops.txt.
    // The unknown " UNKNOWN " value must remain a real FK error.
        ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,\" S1\",1\nT1,08:10:00,08:10:00,S2,2\nT1,08:20:00,08:20:00,\" UNKNOWN \",3\n" as &[u8]),
        ("calendar.txt", CALENDAR),
    ];

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let routes_root = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some("routes.txt"))
                .expect("routes.txt için DQ_016 kök bulgusu");
            let evidence = routes_root
                .details
                .as_ref()
                .and_then(|d| d.get("raw_samples"))
                .cloned()
                .unwrap_or_default();
            assert!(
                evidence.contains("route_type=\" 99\""),
                "ham enum değeri korunmalı: {evidence}"
            );
            assert!(
                routes_root
                    .details
                    .as_ref()
                    .and_then(|d| d.get("suppressed_derivative_rules"))
                    .is_some_and(|rules| rules.contains("RTS_004")),
                "typed route_type türevi audit özetinde görünmeli"
            );
            assert_eq!(
                vr.notices.iter().filter(|n| n.rule_id == "RTS_004").count(),
                1,
                "trim sonrası bağımsız geçersiz enum korunmalı, yalnız R2 türevi bastırılmalı"
            );
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "RTS_005"),
                "aynı route entity'deki bağımsız URL hatası korunmalı"
            );

            let stops_root = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some("stops.txt"))
                .expect("stops.txt için DQ_016 kök bulgusu");
            assert!(
                stops_root
                    .details
                    .as_ref()
                    .and_then(|d| d.get("suppressed_derivative_rules"))
                    .is_some_and(|rules| rules.contains("STP_004")),
                "numeric parse türevi audit özetinde görünmeli"
            );
            assert_eq!(
                vr.notices.iter().filter(|n| n.rule_id == "STP_004").count(),
                1,
                "trim sonrası bağımsız geçersiz enlem korunmalı, yalnız S2 türevi bastırılmalı"
            );
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "STP_005"),
                "aynı stop entity'deki bağımsız longitude aralık hatası korunmalı"
            );

            let stop_times_root = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some("stop_times.txt"))
                .expect("stop_times.txt için DQ_016 kök bulgusu");
            let stm_details = stop_times_root.details.as_ref().expect("audit details");
            assert!(
                stm_details
                    .get("raw_samples")
                    .is_some_and(|v| v.contains("stop_id=\" S1\"")),
                "ham PK/FK değeri kanıtta korunmalı"
            );
            assert!(
                stm_details
                    .get("suppressed_derivative_rules")
                    .is_some_and(|rules| rules.contains("STM_002")),
                "FK türevi audit özetinde görünmeli"
            );
            let stm_fk: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "STM_002")
                .collect();
            assert_eq!(
                stm_fk.len(),
                1,
                "trim edilmiş hedefin türevi bastırılmalı, bilinmeyen FK hatası korunmalı"
            );
            assert!(
                stm_fk[0]
                    .observed_value
                    .as_deref()
                    .is_some_and(|v| v.contains("UNKNOWN")),
                "korunan STM_002 bilinmeyen ham FK değerini göstermeli: {:?}",
                stm_fk[0]
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn whitespace_fare_derivatives_are_counted_before_notice_allocation() {
    let mut files = base_files();
    files.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers,agency_id\n\
          F1, 1.00,EUR, 0, 0, 1\n\
          F2, -1,EUR, 9, 9, UNKNOWN \n",
    ));
    files.push((
        "fare_rules.txt",
        b"fare_id,route_id,origin_id,destination_id,contains_id\nF1,R1,,,\nF2,R1,,,\n",
    ));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let root = vr
                .notices
                .iter()
                .find(|notice| {
                    notice.rule_id == "DQ_016"
                        && notice.file.as_deref() == Some("fare_attributes.txt")
                })
                .expect("fare_attributes.txt DQ_016 kökü");
            let details = root.details.as_ref().expect("DQ_016 audit özeti");
            assert_eq!(
                details
                    .get("suppressed_derivative_count")
                    .map(String::as_str),
                Some("4")
            );
            assert_eq!(
                details
                    .get("suppressed_derivative_rules")
                    .map(String::as_str),
                Some("FAR_002, FAR_004, FAR_005, FAR_008")
            );

            for rule in ["FAR_002", "FAR_004", "FAR_005", "FAR_008"] {
                let kept: Vec<_> = vr
                    .notices
                    .iter()
                    .filter(|notice| notice.rule_id == rule)
                    .collect();
                assert_eq!(kept.len(), 1, "{rule}: gerçek F2 hatası korunmalı");
                assert_eq!(kept[0].entity_id.as_deref(), Some("F2"));
                if rule == "FAR_008" {
                    assert_eq!(
                        kept[0]
                            .details
                            .as_ref()
                            .and_then(|details| details.get("whitespace_candidate"))
                            .map(String::as_str),
                        Some("true"),
                        "korunan K4 adayı eski JSON details sözleşmesini sürdürmeli"
                    );
                }
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// The FRL family aggregates FK violations per DISTINCT ID. While aggregation wrote
/// `"Z1 (2 rows)"` into `observed_value`, K7 suppression searched for that text as if it were
/// the ID and never matched: in the 17 September counterfactual measurement, 7 feeds had
/// 20,452 Critical·Spec findings and 7 publication decisions came only from surrounding whitespace
/// (`mdb-1196` `origin_id` "ADR ").
#[test]
fn whitespace_fare_rule_fk_derivatives_are_suppressed_after_aggregation() {
    let mut files = base_files();
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon,zone_id\nS1,Stop1,41.0,29.0,Z1\nS2,Stop2,41.1,29.1,Z2\n",
    );
    files.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers\nF1,1.00,EUR,0,0\n",
    ));
    files.push((
        "fare_rules.txt",
        b"fare_id,route_id,origin_id,destination_id,contains_id\n\
          F1,R1, Z1,Z2 ,\n\
          F1,R1, Z1,Z2 ,\n\
          F1,R1,NOPE ,Z1,\n \
          F1,R1,,,\n\
          FNOPE ,R1,,,\n",
    ));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let of = |rule: &str| -> Vec<_> {
                vr.notices.iter().filter(|n| n.rule_id == rule).collect()
            };

            let frl003 = of("FRL_003");
            assert_eq!(
                frl003.len(),
                1,
                "yalnız gerçekten tanımsız zone kalmalı: {frl003:?}"
            );
            assert_eq!(frl003[0].observed_value.as_deref(), Some("NOPE "));
            assert_eq!(
                frl003[0]
                    .details
                    .as_ref()
                    .and_then(|d| d.get("affected_rows"))
                    .map(String::as_str),
                Some("1")
            );
            assert!(
                of("FRL_004").is_empty(),
                "' Z2 ' türevi bastırılmalı: {:?}",
                of("FRL_004")
            );

            let frl001 = of("FRL_001");
            assert_eq!(frl001.len(), 1, "yalnız FNOPE kalmalı: {frl001:?}");
            assert_eq!(frl001[0].observed_value.as_deref(), Some("FNOPE "));

            let root = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some("fare_rules.txt"))
                .expect("fare_rules.txt DQ_016 kökü");
            let rules = root
                .details
                .as_ref()
                .and_then(|d| d.get("suppressed_derivative_rules"))
                .expect("bastırılan türevler kökte beyan edilmeli");
            for rule in ["FRL_001", "FRL_003", "FRL_004"] {
                assert!(rules.contains(rule), "{rule} beyan edilmeli: {rules}");
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// The same departures with another arrival are not the same trip, and a row repeated in
/// trips.txt under a second route is one trip, not two.
#[test]
fn vat_001_compares_arrivals_and_skips_a_repeated_trip_id() {
    let stops: String = (1..=5).map(|i| format!("P{i},P{i},41.{i},29.0\n")).collect();
    let stops = format!("stop_id,stop_name,stop_lat,stop_lon\n{stops}");
    let routes = b"route_id,agency_id,route_short_name,route_type\nRA,1,1,3\nRB,1,2,3\n";
    let count = |trips: &str, arrival_b: &str| {
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        for (trip, third) in [("TA", "08:30:00"), ("TB", arrival_b)] {
            for i in 1..=5 {
                let dep = format!("08:{i}0:00");
                let arr = if i == 3 { third } else { &dep };
                times += &format!("{trip},{arr},{dep},P{i},{i}\n");
            }
        }
        let trips = format!("route_id,service_id,trip_id\n{trips}");
        let mut files = base_files();
        for (name, body) in [
            ("stops.txt", stops.as_bytes()),
            ("routes.txt", routes.as_slice()),
            ("trips.txt", trips.as_bytes()),
            ("stop_times.txt", times.as_bytes()),
        ] {
            files.iter_mut().find(|f| f.0 == name).unwrap().1 = body;
        }
        let ValidateResult::Ok(vr) = run(&files) else { panic!("expected Ok") };
        vr.notices.iter().filter(|n| n.rule_id == "VAT_001").count()
    };
    let two = "RA,SVC1,TA\nRB,SVC1,TB\n";
    assert_eq!(count(two, "08:30:00"), 1);
    assert_eq!(count(two, "08:27:00"), 0);
    assert_eq!(count("RA,SVC1,TA\nRB,SVC1,TA\n", "08:30:00"), 0);
}

/// One finding per first route is kept: a same-name partner must not hide a real duplicate.
#[test]
fn vat_001_identical_partner_comes_before_a_same_name_one() {
    let mut files = base_files();
    let stops: String = (1..=5).map(|i| format!("P{i},P{i},41.{i},29.0\n")).collect();
    let stops = format!("stop_id,stop_name,stop_lat,stop_lon\n{stops}");
    let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    for (trip, hour) in [("TA", 8), ("TB", 9), ("TC", 8)] {
        for i in 1..=5 {
            times += &format!("{trip},{hour:02}:{i}0:00,{hour:02}:{i}0:00,P{i},{i}\n");
        }
    }
    let routes = b"route_id,agency_id,route_short_name,route_type\nRA,1,1,3\nRB,1,1,3\nRC,1,3,3\n";
    let trips = b"route_id,service_id,trip_id\nRA,SVC1,TA\nRB,SVC1,TB\nRC,SVC1,TC\n";
    for (name, body) in [
        ("stops.txt", stops.as_bytes()),
        ("routes.txt", routes.as_slice()),
        ("trips.txt", trips.as_slice()),
        ("stop_times.txt", times.as_bytes()),
    ] {
        files.iter_mut().find(|f| f.0 == name).unwrap().1 = body;
    }
    let ValidateResult::Ok(vr) = run(&files) else { panic!("expected Ok") };
    let found: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "VAT_001").collect();
    assert_eq!(found.len(), 1);
    let d = found[0].details.as_ref().unwrap();
    assert_eq!(d.get("route_b").map(|v| v.to_string()).as_deref(), Some("RC"));
    assert_eq!(d.get("identical_trips").map(|v| v.to_string()).as_deref(), Some("1"));
}

/// "3 years or more from today" is a date, not a difference of year numbers: 2029-09-05 is 2.7 years
/// after 2026-12-25 (mdb-2808).
#[test]
fn cal_023_counts_full_years_from_today() {
    let fires = |end: u32| {
        let calendar = format!(
            "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
             SVC1,1,1,1,1,1,1,1,20260101,{end}\n"
        );
        let mut files: Vec<(&str, &[u8])> = base_files();
        for f in files.iter_mut().filter(|f| f.0 == "calendar.txt") {
            f.1 = calendar.as_bytes();
        }
        let ValidateResult::Ok(vr) = run(&files) else { panic!("expected Ok") };
        vr.notices.iter().any(|n| n.rule_id == "CAL_023")
    };
    let limit = TODAY + 3 * 10_000;
    assert!(!fires(limit - 1), "one day short of three years");
    assert!(fires(limit), "exactly three years");
}

/// Three years after 29 February 2024 there is no 29 February: the limit is 1 March 2027, and the
/// expected value must be a date that exists.
#[test]
fn cal_023_on_29_february_names_a_real_date() {
    let found = |end: u32| {
        let calendar = format!(
            "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
             SVC1,1,1,1,1,1,1,1,20240101,{end}\n"
        );
        let mut files: Vec<(&str, &[u8])> = base_files();
        for f in files.iter_mut().filter(|f| f.0 == "calendar.txt") {
            f.1 = calendar.as_bytes();
        }
        let ValidateResult::Ok(vr) = validate_bytes(&make_zip(&files), &ValidatorConfig::default(), 20240229) else {
            panic!("expected Ok")
        };
        vr.notices.iter().find(|n| n.rule_id == "CAL_023").map(|n| n.expected_value.clone().unwrap())
    };
    assert_eq!(found(20270228), None);
    assert_eq!(found(20270301).as_deref(), Some("< 20270301"));
}

/// `STM_017` reads only `stop_times.txt`. When `shapes.txt` has distances the summary must not say
/// that the feed has none (tld-592).
#[test]
fn stm_017_summary_names_the_file_without_distances() {
    let mut files = base_files();
    files[3] = ("trips.txt", b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\nR1,SVC1,T2,SH1\n");
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:30:00,08:30:00,S2,2\n\
          T2,09:00:00,09:00:00,S1,1\nT2,09:30:00,09:30:00,S2,2\n",
    );
    files.push((
        "shapes.txt",
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
          SH1,41.0,29.0,1,0\nSH1,41.1,29.1,2,13.9\n",
    ));
    let ValidateResult::Ok(vr) = run(&files) else { panic!("expected Ok") };
    let found: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "STM_017").collect();
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].message,
        "stop_times.txt has no shape_dist_traveled values: 2 trips of 1 shapes are affected — where their stops lie on the shape can only be estimated from coordinates."
    );
}

/// `"  45.5"` is a position with a stray space, not a stop without one: `DQ_016` names the space,
/// so `DQ_005c` counts only the stops whose cells are empty or hold no number.
#[test]
fn padded_coordinates_are_not_counted_as_missing_positions() {
    let run_stops = |stops: &'static [u8]| {
        let mut files = base_files();
        files[1] = ("stops.txt", stops);
        match run(&files) {
            ValidateResult::Ok(vr) => vr,
            other => panic!("expected Ok, got {other:?}"),
        }
    };
    let missing = |vr: &gtfs_core::ValidationResult| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == "DQ_005c")
            .and_then(|n| n.details.as_ref())
            .and_then(|d| d.get("missing_count").map(|v| v.to_string()))
    };

    let padded = run_stops(b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,  41.0, 29.0\nS2,Stop2,41.1 ,29.1\n");
    assert_eq!(missing(&padded), None, "every stop has a position");
    assert!(padded.notices.iter().any(|n| n.rule_id == "DQ_016"), "the whitespace is still reported");

    let with_position = |vr: &gtfs_core::ValidationResult| {
        vr.notices.iter().find(|n| n.rule_id == "GEO_013").and_then(|n| n.observed_value.clone())
    };
    assert_eq!(with_position(&padded).as_deref(), Some("2"), "GEO_013 counts the same positions");

    // One padded, one empty, one without a number, one of spaces only: three of four are missing.
    let mixed = run_stops(
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,  41.0, 29.0\nS2,Stop2,,\nS3,Stop3,north,29.1\nS4,Stop4,41.2,   \n",
    );
    assert_eq!(missing(&mixed).as_deref(), Some("3"));
    assert_eq!(with_position(&mixed).as_deref(), Some("1"));
}

/// Fixed-width export pads the final column with whitespace: `end_date` = `"20271231    "`.
/// The provision (`CAL_004`) uses the raw value and suppresses it under `DQ_016`; but if
/// `None` is written to the calendar record, service is treated as "no active day" and every
/// calendar produces `OPR_011` (17 September partial-trimming measurement: 14,724 `OPR_011`
/// findings came only from this). The same decision for day flags was made
/// for `CAL_006` in `2736bc79`.
#[test]
fn whitespace_padded_calendar_dates_keep_the_service_active() {
    let mut files = base_files();
    files[5] = (
        "calendar.txt",
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,0,0, 20250101,20271231    \n",
    );

    match run(&files) {
        ValidateResult::Ok(vr) => {
            for rule in ["OPR_011", "RTS_016", "CAL_024"] {
                let found: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == rule).collect();
                assert!(
                    found.is_empty(),
                    "{rule} boşluk türevi, çıkmamalı: {found:?}"
                );
            }
            let root = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some("calendar.txt"))
                .expect("calendar.txt DQ_016 kökü");
            let rules = root
                .details
                .as_ref()
                .and_then(|d| d.get("suppressed_derivative_rules"))
                .expect("tarih hükmü kökte beyan edilmeli");
            assert!(
                rules.contains("CAL_003") && rules.contains("CAL_004"),
                "{rules}"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }

    // A date that is still invalid after trimming does NOT enter the service period and remains visible.
    files[5] = (
        "calendar.txt",
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,0,0,20250101, 2027-12-31 \n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "CAL_004"),
                "gerçek biçim hatası korunmalı"
            );
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "OPR_011"),
                "okunamayan end_date servisi aktif yapmamalı"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// A span over an untimed intermediate stop: the consecutive-pair loop `continue`s at the
/// untimed stop, and STM_061 checks only pairs over 10 km. Corpus mdb-2202: 3.5 km from
/// 15:15 → 15:15, MD reports 210 km/h while we report nothing. (Latitude 41.000 → 41.0315 ≈ 3.5 km.)
#[test]
fn speed_checks_span_untimed_intermediate_stops() {
    let stops: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
        A,A,41.0000,29.0\nM1,M1,41.0100,29.0\nM2,M2,41.0200,29.0\nB,B,41.0315,29.0\n\
        C,C,41.0855,29.0\nD,D,41.0900,29.0\nE,E,41.1000,29.0\n";
    let stop_times: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
        T1,15:15:00,15:15:00,A,1\nT1,,,M1,2\nT1,,,M2,3\nT1,15:15:00,15:15:00,B,4\n\
        T1,15:17:00,15:17:00,C,5\n\
        T1,,,D,6\nT1,15:30:00,15:30:00,E,7\n";
    let mut files = base_files();
    files[1] = ("stops.txt", stops);
    files[4] = ("stop_times.txt", stop_times);
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let stm012: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "STM_012").collect();
            assert!(
                stm012.iter().any(|n| n.message.contains("1-4")),
                "A→B 3,5 km / 0 dk görülmeli: {stm012:?}"
            );
            // B→C consecutive (timed) pair: 6 km / 2 min = 180 km/h → the existing loop already sees it.
            // C→E over untimed D: 1.6 km / 13 min ≈ 7 km/h → no finding.
            let stm014: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "STM_014").collect();
            assert!(
                stm014.iter().all(|n| !n.message.contains("5-7")),
                "makul hızlı saatsiz aralık bulgu üretmemeli: {stm014:?}"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// With a row budget of zero no data row is looked at, so nothing is known about the file being
/// empty: `ARC_035` / `ARC_009` stay silent for all streamed files.
#[test]
fn a_row_budget_of_zero_does_not_make_streamed_files_empty() {
    let mut files = base_files();
    files.push((
        "shapes.txt",
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nSH1,41.0,29.0,1\nSH1,41.1,29.1,2\n",
    ));
    let zip = make_zip(&files);
    let cfg = ValidatorConfig::default();
    let k1 = parse(&zip, &cfg).unwrap();
    let k2 =
        gtfs_pipeline::k2::validate_with_stream_limit(k1.files, Some(zip.as_slice().into()), &cfg, Some(0));
    let empty: Vec<_> = k2
        .notices
        .iter()
        .filter(|n| n.rule_id == "ARC_035" || n.rule_id == "ARC_009")
        .map(|n| (&n.rule_id, &n.file))
        .collect();
    assert!(empty.is_empty(), "{empty:?}");
}

/// Two stops at one coordinate stay `STM_021` when `shape_dist_traveled` puts them apart on the
/// shape (mdb-508, mdb-914: 10–20 m); the written distance does not make the position right.
#[test]
fn stm021_fires_when_shape_distance_separates_two_stops_at_one_coordinate() {
    let mut files = base_files();
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon\nA,A,41.0000,29.0000\nB,B,41.0000,29.0000\n",
    );
    files[3] = ("trips.txt", b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\n");
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
          T1,08:00:00,08:00:00,A,1,0\nT1,08:01:00,08:01:00,B,2,0.02\n",
    );
    files.push((
        "shapes.txt",
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
          SH1,41.0000,29.0000,1,0\nSH1,41.0090,29.0000,2,1.0\n",
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => assert!(has(&vr, "STM_021"), "{:?}", vr.notices),
        other => panic!("ValidateResult::Ok expected, got: {other:?}"),
    }
}

/// Two stops at one coordinate are a stops.txt problem: `STM_021` needs no travel time, so rows
/// without times, with one shared time or with times running backwards still give the finding.
#[test]
fn stm021_does_not_depend_on_the_times_of_the_two_rows() {
    for (case, a, b) in [
        ("timed", "08:00:00,08:00:00", "08:01:00,08:01:00"),
        ("first row untimed", ",", "08:01:00,08:01:00"),
        ("second row untimed", "08:00:00,08:00:00", ","),
        ("both rows untimed", ",", ","),
        ("same minute", "08:01:00,08:01:00", "08:01:00,08:01:00"),
        ("same second", "08:01:07,08:01:07", "08:01:07,08:01:07"),
        ("backwards", "08:05:00,08:05:00", "08:04:00,08:04:00"),
    ] {
        let times = format!(
            "trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
             T1,07:50:00,07:50:00,S0,1\nT1,{a},A,2\nT1,{b},B,3\nT1,08:20:00,08:20:00,S3,4\n"
        );
        let mut files = base_files();
        files[1] = (
            "stops.txt",
            b"stop_id,stop_name,stop_lat,stop_lon\nS0,Start,40.95,28.95\nA,A,41.0,29.0\n\
              B,B,41.0,29.0\nS3,End,41.05,29.05\n",
        );
        files[4] = ("stop_times.txt", times.as_bytes());
        let ValidateResult::Ok(vr) = run(&files) else {
            panic!("ValidateResult::Ok expected: {case}");
        };
        let found = vr.notices.iter().filter(|n| n.rule_id == "STM_021").count();
        assert_eq!(found, 1, "{case}");
    }
}

/// A U-turn between the two sides of a divided road (MK81A, Antalya): the stops are 34 m apart
/// but the shape runs 1.2 km south and back, 2.48 km, in 55 s (≈162 km/h). The guessed
/// projection is 75× the straight line, so the 4× guard drops it; the feed's own
/// `shape_dist_traveled`, checked against the stops' places, measures the driven road.
#[test]
fn stm014_uses_feed_shape_distance_across_a_u_turn() {
    let stops: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
        A,A,41.0000,29.0000\nB,B,41.0000,29.0004\n";
    let trips: &[u8] = b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\n";
    let run_case = |shapes: &'static [u8], stop_times: &'static [u8]| {
        let mut files = base_files();
        files[1] = ("stops.txt", stops);
        files[3] = ("trips.txt", trips);
        files[4] = ("stop_times.txt", stop_times);
        files.push(("shapes.txt", shapes));
        match run(&files) {
            ValidateResult::Ok(vr) => vr
                .notices
                .into_iter()
                .filter(|n| n.rule_id == "STM_014")
                .collect::<Vec<_>>(),
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    };
    let km_shape: &[u8] = b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
        SH1,41.0000,29.0000,1,0\nSH1,40.9890,29.0000,2,1.2232\n\
        SH1,40.9890,29.0004,3,1.2568\nSH1,41.0000,29.0004,4,2.4800\n";
    let km_times: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
        T1,08:00:00,08:00:05,A,1,0\nT1,08:01:00,08:01:00,B,2,2.48\n";
    let found = run_case(km_shape, km_times);
    assert_eq!(found.len(), 1, "km: U dönüşü görülmeli: {found:?}");
    let d = found[0].details.as_ref().expect("details");
    assert_eq!(d.get("distance_max_meters").map(String::as_str), Some("2480"), "{d:?}");

    let m_shape: &[u8] = b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
        SH1,41.0000,29.0000,1,0\nSH1,40.9890,29.0000,2,1223.2\n\
        SH1,40.9890,29.0004,3,1256.8\nSH1,41.0000,29.0004,4,2480\n";
    let m_times: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
        T1,08:00:00,08:00:05,A,1,0\nT1,08:01:00,08:01:00,B,2,2480\n";
    assert_eq!(run_case(m_shape, m_times).len(), 1, "metre: birim tahmin edilmeden görülmeli");

    // Without the feed's distance the guessed projection stays behind the 4× guard (unchanged).
    let plain_times: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
        T1,08:00:00,08:00:05,A,1\nT1,08:01:00,08:01:00,B,2\n";
    assert!(run_case(km_shape, plain_times).is_empty(), "shape_dist_traveled yoksa davranış aynı");

    // A value that names a place far from the stop (the bottom of the loop, 1.2 km from B) is
    // not used: the segment falls back to the guarded projection.
    let wrong_times: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
        T1,08:00:00,08:00:05,A,1,0\nT1,08:01:00,08:01:00,B,2,1.24\n";
    assert!(run_case(km_shape, wrong_times).is_empty(), "duraktan uzak değer kullanılmamalı");
}

/// AGN_021: one notice per agency only when phone, email and fare URL are all empty; a row
/// with any of them filled stays silent.
#[test]
fn agn021_lists_empty_contact_fields_per_agency() {
    let run_agency = |agency: &'static [u8]| {
        let mut files = base_files();
        files[0] = ("agency.txt", agency);
        match run(&files) {
            ValidateResult::Ok(vr) => vr
                .notices
                .into_iter()
                .filter(|n| n.rule_id == "AGN_021")
                .collect::<Vec<_>>(),
            other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
        }
    };
    let full = run_agency(b"agency_id,agency_name,agency_url,agency_timezone,agency_phone,agency_email,agency_fare_url\n\
        1,Test,http://test.example,UTC,+90 212 555 0101,info@test.example,https://test.example/fares\n");
    assert!(full.is_empty(), "dolu satır sessiz kalmalı: {full:?}");
    let email = run_agency(b"agency_id,agency_name,agency_url,agency_timezone,agency_phone,agency_email,agency_fare_url\n\
        1,Test,http://test.example,UTC,+90 212 555 0101, ,https://test.example/fares\n");
    assert!(email.is_empty(), "yalnız e-posta boşken sessiz kalmalı: {email:?}");
    let none = run_agency(AGENCY);
    assert_eq!(none.len(), 1, "{none:?}");
    assert_eq!(
        none[0].observed_value.as_deref(),
        Some("agency_phone, agency_email, agency_fare_url")
    );
}

/// TRP_038: a headsign whose first word is "To"/"Towards", one notice per route with the count;
/// "Toronto" and a lone "To" are not the word followed by a destination.
#[test]
fn trp038_flags_to_headsigns_once_per_route() {
    let trips: &[u8] = b"route_id,service_id,trip_id,trip_headsign\n\
        R1,SVC1,T1,To Airport\nR1,SVC1,T2,to Airport\nR1,SVC1,T3,Towards Centre\n\
        R1,SVC1,T4,Toronto Union\nR1,SVC1,T5,To\n\
        R2,SVC1,T6,To Kwa Wan\n";
    let stop_times: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
        T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n";
    // "To Kwa Wan" is a place: a stop name holds it (mdb-2933, Hong Kong).
    let stops: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
        S1,Stop1,41.0,29.0\nS2,To Kwa Wan Road,41.1,29.1\n";
    let routes: &[u8] = b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR2,1,102,3\n";
    let mut files = base_files();
    files[1] = ("stops.txt", stops);
    files[2] = ("routes.txt", routes);
    files[3] = ("trips.txt", trips);
    files[4] = ("stop_times.txt", stop_times);
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let found: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "TRP_038").collect();
            assert_eq!(found.len(), 1, "hat başına tek bulgu: {found:?}");
            assert_eq!(found[0].observed_value.as_deref(), Some("To Airport"));
            let d = found[0].details.as_ref().expect("details");
            assert_eq!(d.get("trip_count").map(String::as_str), Some("3"), "{d:?}");
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// TRP_039: a headsign that is only the route's own name, one notice per route. The short name
/// always counts; the long name only when both directions show it, because it may itself be the
/// destination ("Montecito", mdb-1246).
#[test]
fn trp039_flags_headsigns_that_repeat_the_route_name() {
    let routes: &[u8] = b"route_id,agency_id,route_short_name,route_long_name,route_type\n\
        R1,1,D10,Kota Bharu - Pengkalan Chepa,3\n\
        R2,1,M57,Barcelos - Abade,3\n\
        R3,1,14,Montecito,3\n\
        R4,1,7,Centre - Harbour,3\n";
    let trips: &[u8] = b"route_id,service_id,trip_id,trip_headsign,direction_id\n\
        R1,SVC1,T1,D10,0\nR1,SVC1,T2, d10 ,0\nR1,SVC1,T3,D10 Pengkalan Chepa,0\n\
        R2,SVC1,T4,Barcelos  - ABADE,0\nR2,SVC1,T5,Barcelos - Abade,1\n\
        R3,SVC1,T6,Montecito,0\nR3,SVC1,T7,Transit Center,1\n\
        R4,SVC1,T8,Centre - Harbour,\nR4,SVC1,T9,D10,1\n";
    let stop_times: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
        T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n";
    let mut files = base_files();
    files[2] = ("routes.txt", routes);
    files[3] = ("trips.txt", trips);
    files[4] = ("stop_times.txt", stop_times);
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let found: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "TRP_039")
                .map(|n| {
                    let d = n.details.as_ref().expect("details");
                    let get = |k: &str| d.get(k).map(String::as_str).unwrap_or("").to_string();
                    (n.entity_id.clone().unwrap_or_default(), get("trip_count"), get("matched_field"))
                })
                .collect();
            let want = |r: &str, c: &str, f: &str| (r.to_string(), c.to_string(), f.to_string());
            assert_eq!(
                found,
                vec![want("R1", "2", "route_short_name"), want("R2", "2", "route_long_name")]
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// If a color is padded with whitespace (`'FFFFFF    '`), the format provision uses the raw value
/// (under RTS_006/007 and `DQ_016`), but contrast is calculated from the trimmed color and remains
/// VISIBLE: yellow/white illegibility is a real finding independent of whitespace
/// (corpus mdb-1065/2653/465).
#[test]
fn rts008_measures_contrast_on_whitespace_padded_colours() {
    let mut files = base_files();
    files[2] = (
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_type,route_color,route_text_color\n\
          R1,1,101,3,FECB00    ,FFFFFF    \n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let rts008: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "RTS_008").collect();
            assert_eq!(rts008.len(), 1, "sarı/beyaz ≈1,5:1 görünür olmalı: {rts008:?}");
            assert!(vr.notices.iter().any(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some("routes.txt")));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// Spec: bikes_allowed *"0 or empty - No bike information for the trip."* Zero is not information;
/// it is the ABSENCE of information. TRP_021 counted it as populated (corpus mdb-1257: all ferry
/// trips were 0, MD reported `missing_bike_allowance` in 43 feeds, we reported 0). Only 1 and 2 carry information.
#[test]
fn trp021_counts_bikes_allowed_zero_as_no_information() {
    let trips = |rows: &'static [u8]| {
        let mut files = base_files();
        files[3] = ("trips.txt", rows);
        files
    };
    let trp021 = |files: &[(&str, &[u8])]| match run(files) {
        ValidateResult::Ok(vr) => vr
            .notices
            .iter()
            .find(|n| n.rule_id == "TRP_021")
            .map(|n| n.observed_value.clone().unwrap_or_default()),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    assert_eq!(
        trp021(&trips(b"route_id,service_id,trip_id,bikes_allowed\nR1,SVC1,T1,0\n")),
        Some("1/1".to_string()),
        "hepsi 0 → bilgi yok"
    );
    assert_eq!(
        trp021(&trips(b"route_id,service_id,trip_id,bikes_allowed\nR1,SVC1,T1,0\nR1,SVC1,T2,1\n")),
        Some("1/2".to_string()),
        "0 ile 1 karışık → 0'lı sefer eksik sayılır"
    );
    assert_eq!(
        trp021(&trips(b"route_id,service_id,trip_id,bikes_allowed\nR1,SVC1,T1,1\nR1,SVC1,T2,2\n")),
        None,
        "1/2 bilgi taşır"
    );
}

/// The same decision applies to `feed_info` dates: `" 20260301"` gets its format verdict
/// (`FIN_005`/`FIN_006`) from the raw value and is suppressed under `DQ_016`, but writing `None`
/// to the record loses the validity window and makes `CAL_014` silent. MD trims the value when
/// reading it (corpus `mdb-3155`, 2026-10-13).
#[test]
fn whitespace_padded_feed_info_dates_keep_the_validity_window() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date\n\
          Test,http://test.example,en, 20250101, 20261231\n",
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.notices.iter().any(|n| n.rule_id == "CAL_014"),
                "kırpılmış feed_end_date servisin taştığını göstermeli"
            );
            let root = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some("feed_info.txt"))
                .expect("feed_info.txt DQ_016 kökü");
            let rules = root
                .details
                .as_ref()
                .and_then(|d| d.get("suppressed_derivative_rules"))
                .expect("tarih hükmü kökte beyan edilmeli");
            assert!(rules.contains("FIN_005") && rules.contains("FIN_006"), "{rules}");
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// The ID join is broken only by whitespace (2b). Per #85 the ID remains RAW; what changes is
/// that the RESULT finding must be declared under the `DQ_016` root of the file carrying the whitespace.
fn join_run(
    files: &[(&str, &[u8])],
) -> (
    Vec<gtfs_core::Notice>,
    std::collections::BTreeMap<String, String>,
) {
    match run(files) {
        ValidateResult::Ok(vr) => {
            let declared = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "DQ_016")
                .filter_map(|n| {
                    let rules = n.details.as_ref()?.get("suppressed_derivative_rules")?;
                    Some((n.file.clone()?, rules.clone()))
                })
                .collect();
            (vr.notices, declared)
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

fn entities(notices: &[gtfs_core::Notice], rule: &str) -> Vec<String> {
    notices
        .iter()
        .filter(|n| n.rule_id == rule)
        .map(|n| n.entity_id.clone().unwrap_or_default())
        .collect()
}

/// `mdb-1065`: `routes.route_id = "10T0001C1  "`, while `trips.route_id` is clean → each of 113,649
/// trips received `TRP_011` for "missing route name". A genuinely unnamed route must remain visible.
#[test]
fn whitespace_join_route_id_padding_in_routes_is_declared_at_routes() {
    let mut files = base_files();
    files[2] = (
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_long_name,route_type\n\
          R1  ,1,101,Main,3\nR2  ,1,,,3\n",
    );
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id\nR1,SVC1,T1\nR2,SVC1,T2\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n\
          T2,09:00:00,09:00:00,S1,1\nT2,09:10:00,09:10:00,S2,2\n",
    );
    let (notices, declared) = join_run(&files);
    assert_eq!(
        entities(&notices, "TRP_011"),
        vec!["T2"],
        "yalnız adsız hattın seferi kalmalı"
    );
    assert!(
        declared
            .get("routes.txt")
            .is_some_and(|r| r.contains("TRP_011")),
        "boşluğu taşıyan routes.txt kökünde beyan edilmeli: {declared:?}"
    );
}

/// `trips.service_id = " SVC1"`, calendar clean: `OPR_011`/`CAL_011` are all derivatives.
/// A calendar defined nowhere remains a real error.
#[test]
fn whitespace_join_service_id_padding_in_trips_is_declared_at_trips() {
    let mut files = base_files();
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id\nR1, SVC1,T1\nR1,SVC9,T2\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n\
          T2,09:00:00,09:00:00,S1,1\nT2,09:10:00,09:10:00,S2,2\n",
    );
    let (notices, declared) = join_run(&files);
    assert_eq!(
        entities(&notices, "OPR_011"),
        vec!["SVC9"],
        "yalnız tanımsız SVC9 kalmalı"
    );
    assert!(
        entities(&notices, "CAL_011").is_empty(),
        "SVC1 kırpınca kullanılıyor"
    );
    assert!(entities(&notices, "TRP_003").contains(&"T2".to_string()));
    let trips = declared.get("trips.txt").cloned().unwrap_or_default();
    for rule in ["OPR_011", "CAL_011"] {
        assert!(
            trips.contains(rule),
            "{rule} trips.txt kökünde beyan edilmeli: {declared:?}"
        );
    }
}

/// `jbda-kitakyushucity-tashiro-kawachi`: `shapes.shape_id = "901002 "`, `trips.shape_id =
/// "901002"` → Critical `TRP_004`, although the shape exists. A shape missing even after
/// trimming stays a finding.
#[test]
fn whitespace_join_shape_id_padding_in_shapes_is_declared_at_shapes() {
    let mut files = base_files();
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\nR1,SVC1,T2,NOPE\n",
    );
    files.push((
        "shapes.txt",
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
          SH1 ,41.0,29.0,1\nSH1 ,41.1,29.1,2\n",
    ));
    let (notices, declared) = join_run(&files);
    assert_eq!(entities(&notices, "TRP_004"), vec!["NOPE".to_string()]);
    assert!(
        declared.get("shapes.txt").is_some_and(|r| r.contains("TRP_004")),
        "{declared:?}"
    );
}

/// `mdb-2137`: `calendar.service_id = " 1"`, `trips.service_id = "1"` → Kritik·Spec `TRP_003`
/// per trip. The whitespace is in calendar.txt, while the finding is in trips.txt — #134's old
/// "own file" requirement could never suppress this.
#[test]
fn whitespace_join_service_id_padding_in_calendar_is_declared_at_calendar() {
    let mut files = base_files();
    files[5] = (
        "calendar.txt",
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          \x20SVC1,1,1,1,1,1,0,0,20250101,20271231\n",
    );
    let (notices, declared) = join_run(&files);
    for rule in ["TRP_003", "OPR_011"] {
        assert!(
            entities(&notices, rule).is_empty(),
            "{rule} türev: {:?}",
            entities(&notices, rule)
        );
    }
    let cal = declared.get("calendar.txt").cloned().unwrap_or_default();
    assert!(
        cal.contains("TRP_003"),
        "calendar.txt kökünde beyan edilmeli: {declared:?}"
    );

    // `mdb-488`: the calendar is CLEAN but dateless in `calendar.txt`; `calendar_dates.txt`
    // adds date `" 6"`. The declaration belongs to the file with the WHITESPACE counterpart,
    // not to the clean definition.
    files[5] = (
        "calendar.txt",
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,0,0,0,0,0,0,0,20250101,20271231\n",
    );
    files.push((
        "calendar_dates.txt",
        b"service_id,date,exception_type\n SVC1,20260520,1\n",
    ));
    let (notices, declared) = join_run(&files);
    assert!(
        !entities(&notices, "OPR_011").contains(&"SVC1".to_string()),
        "tanımlı ama tarihsiz SVC1'in tarihi ' SVC1'den geliyor: {:?}",
        entities(&notices, "OPR_011")
    );
    let dates = declared
        .get("calendar_dates.txt")
        .cloned()
        .unwrap_or_default();
    assert!(
        dates.contains("OPR_011"),
        "calendar_dates.txt kökünde beyan edilmeli: {declared:?}"
    );
}

/// `stop_times.stop_id = " S2"` → `S2` appears unused (`STP_020`); `trips.trip_id =
/// " T1"` → the trip record appears missing (`XFL_002`) and its shape "has no trips" (`SHP_019`);
/// `trips.shape_id = " SH2"` → `SH2` appears unused (`SHP_018`).
/// Truly unused `S3` and truly unrecorded `T3` remain visible.
/// A stop_id padded in stops.txt (`" S1"`) or in stop_times.txt (`" S2"`) breaks the raw join
/// while the trimmed join holds: the Critical `STM_002` is a derivative of `DQ_016` and is
/// declared under the file carrying the whitespace. A genuinely undefined `S9` stays visible.
#[test]
fn whitespace_join_stop_id_padding_does_not_report_undefined_stops() {
    let mut files = base_files();
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon\n S1,Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00, S2,2\nT1,08:20:00,08:20:00,S9,3\n",
    );
    let (notices, declared) = join_run(&files);
    assert_eq!(entities(&notices, "STM_002"), vec!["S9"], "yalnız gerçekten tanımsız S9");
    for file in ["stops.txt", "stop_times.txt"] {
        assert!(
            declared.get(file).is_some_and(|r| r.contains("STM_002")),
            "{file}: {declared:?}"
        );
    }
}

#[test]
fn whitespace_join_stop_trip_and_shape_padding_is_declared_where_it_sits() {
    let mut files = base_files();
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\nS3,Stop3,41.2,29.2\n",
    );
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id,shape_id\nR1,SVC1, T1,SH1\nR1,SVC1,T2, SH2\nR1,SVC1,T3,SH3\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00, S2,2\n\
          T2,09:00:00,09:00:00,S1,1\nT2,09:10:00,09:10:00,S1,2\n",
    );
    files.push((
        "shapes.txt",
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
          SH1,41.0,29.0,1\nSH1,41.1,29.1,2\nSH2,41.0,29.0,1\nSH2,41.1,29.1,2\n\
          SH3,41.0,29.0,1\nSH3,41.1,29.1,2\n",
    ));
    let (notices, declared) = join_run(&files);
    assert_eq!(
        entities(&notices, "STP_020"),
        vec!["S3"],
        "yalnız gerçekten kullanılmayan S3"
    );
    assert_eq!(
        entities(&notices, "XFL_002"),
        vec!["T3"],
        "yalnız gerçekten kayıtsız T3"
    );
    assert_eq!(
        entities(&notices, "SHP_019"),
        vec!["SH3"],
        "yalnız gerçekten kayıtsız SH3"
    );
    assert!(
        entities(&notices, "SHP_018").is_empty(),
        "SH2 kırpınca kullanılıyor"
    );
    let st = declared.get("stop_times.txt").cloned().unwrap_or_default();
    let trips = declared.get("trips.txt").cloned().unwrap_or_default();
    assert!(st.contains("STP_020"), "{declared:?}");
    for rule in ["XFL_002", "SHP_019", "SHP_018"] {
        assert!(
            trips.contains(rule),
            "{rule} trips.txt kökünde: {declared:?}"
        );
    }
}

/// Route-level aggregators (2c). All are EXISTENTIAL: if trimming the combination of a SINGLE
/// trip on the route fixes it, the rule is silent in the trimmed world.
///   · `R1`: its only trip is `" T1"`, while `stop_times` uses `T1` → `XFL_012` (no recorded trip);
///     `T1` departs at 23:30 and, because the route cannot be found, `OPR_009` is emitted with
///     the TRIP ID instead of the route — this is REAL information and is not suppressed
///     (suppressing it would hide the route's night service).
///   · `R4`: its trip uses calendar `" WE"`, definition `WE` (weekend) → `RTS_016` + `OPR_004`.
/// The facts remain visible: `R3` has no trip record, `R5`'s calendar is defined nowhere,
/// and `R2` really has only weekday and night trips.
#[test]
fn whitespace_join_route_level_rules_are_declared_where_it_sits() {
    let mut files = base_files();
    files[2] = (
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_type\n\
          R1,1,101,3\nR2,1,102,3\nR3,1,103,3\nR4,1,104,3\nR5,1,105,3\n",
    );
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id\n\
          R1,SVC1, T1\nR2,SVC1,T2\nR3,SVC1,T3\nR4, WE,T4\nR5,NONE,T5\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,23:30:00,23:30:00,S1,1\nT1,23:40:00,23:40:00,S2,2\n\
          T2,23:30:00,23:30:00,S1,1\nT2,23:40:00,23:40:00,S2,2\n\
          T4,08:00:00,08:00:00,S1,1\nT4,08:10:00,08:10:00,S2,2\n\
          T5,08:00:00,08:00:00,S1,1\nT5,08:10:00,08:10:00,S2,2\n",
    );
    files[5] = (
        "calendar.txt",
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,0,0,20250101,20271231\n\
          WE,0,0,0,0,0,1,1,20250101,20271231\n",
    );
    let (notices, declared) = join_run(&files);
    assert_eq!(
        entities(&notices, "XFL_012"),
        vec!["R3"],
        "yalnız gerçekten kayıtsız R3"
    );
    assert_eq!(
        entities(&notices, "RTS_016"),
        vec!["R5"],
        "yalnız takvimi tanımsız R5"
    );
    assert!(
        !entities(&notices, "OPR_004").contains(&"R4".to_string()),
        "R4 kırpınca hafta sonu çalışıyor: {:?}",
        entities(&notices, "OPR_004")
    );
    assert!(
        entities(&notices, "OPR_004").contains(&"R2".to_string()),
        "R2 gerçekten hafta içi"
    );
    let opr009 = entities(&notices, "OPR_009");
    assert!(opr009.contains(&"R2".to_string()), "{opr009:?}");
    assert!(
        opr009.contains(&"T1".to_string()),
        "sefer kimlikli gece özeti gerçek bilgi, görünür kalmalı: {opr009:?}"
    );
    let trips = declared.get("trips.txt").cloned().unwrap_or_default();
    for rule in ["XFL_012", "RTS_016", "OPR_004"] {
        assert!(
            trips.contains(rule),
            "{rule} trips.txt kökünde: {declared:?}"
        );
    }
}

/// `mdb-1065`: all 243 routes are rail and their `route_id`s are padded. When the route cannot
/// be found, K6 falls back to bus `route_type` (`unwrap_or(3)`): a 167 km/h train becomes
/// "too fast" (`STM_014`, `OPR_008`), and a 410-minute gap becomes a "gap" (`OPR_001`).
/// Findings below the trimmed route's rail thresholds (300 km/h, 720 min) are derivatives;
/// those exceeding the rail thresholds are real and remain visible.
#[test]
fn whitespace_join_lost_route_type_keeps_only_findings_above_the_rail_threshold() {
    let mut files = base_files();
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,A,41.00,29.0\nS2,B,41.10,29.0\nS3,C,41.20,29.0\nS4,D,41.30,29.0\nS5,E,41.40,29.0\n",
    );
    files[2] = (
        "routes.txt",
        b"route_id,agency_id,route_short_name,route_type\nR1  ,1,IC1,2\nR2  ,1,IC2,2\n",
    );
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id\n\
          R1,SVC1,T1\nR1,SVC1,T2\nR1,SVC1,T3\nR1,SVC1,T9\nR2,SVC1,T5\nR2,SVC1,T6\nR2,SVC1,T7\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,06:00:00,06:00:00,S1,1\nT1,06:04:00,06:04:00,S2,2\nT1,06:08:00,06:08:00,S3,3\n\
          T2,06:10:00,06:10:00,S3,1\nT2,06:11:30,06:11:30,S4,2\nT2,06:13:00,06:13:00,S5,3\n\
          T3,13:00:00,13:00:00,S1,1\nT3,13:10:00,13:10:00,S2,2\n\
          T9,06:20:00,06:20:00,S3,1\nT9,06:24:00,06:24:00,S4,2\n\
          T5,06:00:00,06:00:00,S1,1\nT5,06:10:00,06:10:00,S2,2\n\
          T6,06:10:00,06:10:00,S1,1\nT6,06:20:00,06:20:00,S2,2\n\
          T7,19:00:00,19:00:00,S1,1\nT7,19:10:00,19:10:00,S2,2\n",
    );
    let (notices, declared) = join_run(&files);
    let stm014 = entities(&notices, "STM_014");
    assert!(
        !stm014
            .iter()
            .any(|e| e.contains("S1→S2") || e.contains("S2→S3")),
        "167 km/h tren ray eşiğinin altında: {stm014:?}"
    );
    // T9 passes S3→S4 at 167 km/h (derivative) and T2 at 444 km/h (real): the segment remains.
    assert!(
        stm014.iter().any(|e| e.contains("S3→S4")),
        "444 km/h gerçek: {stm014:?}"
    );
    assert_eq!(
        entities(&notices, "OPR_008"),
        vec!["T2"],
        "yalnız ray eşiğini aşan sefer"
    );
    let opr001 = entities(&notices, "OPR_001");
    assert!(
        !opr001.contains(&"R1".to_string()),
        "410 dk ray için normal: {opr001:?}"
    );
    assert!(
        opr001.contains(&"R2".to_string()),
        "770 dk ray eşiğini de aşıyor: {opr001:?}"
    );
    let routes = declared.get("routes.txt").cloned().unwrap_or_default();
    for rule in ["STM_014", "OPR_008", "OPR_001"] {
        assert!(
            routes.contains(rule),
            "{rule} routes.txt kökünde: {declared:?}"
        );
    }
}

/// `mdb-1309`/`tfs-109`: all 340 trips had `block_id = " "`. Treating one space as a block ID
/// assigned every trip to the SAME vehicle and produced 286 `TRP_022` "overlapping block" findings.
/// #85: IDs are compared raw BUT a whitespace-only value DOES NOT EXIST — the optional field is empty.
/// A real block conflict remains visible.
#[test]
fn whitespace_only_optional_trip_ids_are_absent() {
    let mut files = base_files();
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id,block_id,shape_id\n\
          R1,SVC1,T1, , \nR1,SVC1,T2, , \nR1,SVC1,T3,B1,\nR1,SVC1,T4,B1,\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,09:00:00,09:00:00,S2,2\n\
          T2,08:30:00,08:30:00,S1,1\nT2,09:30:00,09:30:00,S2,2\n\
          T3,10:00:00,10:00:00,S1,1\nT3,11:00:00,11:00:00,S2,2\n\
          T4,10:30:00,10:30:00,S1,1\nT4,11:30:00,11:30:00,S2,2\n",
    );
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let trp022: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "TRP_022")
                .map(|n| n.observed_value.clone().unwrap_or_default())
                .collect();
            assert_eq!(trp022.len(), 1, "yalnız gerçek B1 bloğu: {trp022:?}");
            assert!(trp022[0].contains("T3"), "{trp022:?}");
            for rule in ["TRP_004", "SHP_019"] {
                let found: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == rule).collect();
                assert!(
                    found.is_empty(),
                    "' ' şekil kimliği yok sayılmalı: {found:?}"
                );
            }
            assert!(
                vr.notices
                    .iter()
                    .any(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some("trips.txt")),
                "boşluk DQ_016 ile raporlanmaya devam etmeli"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn whitespace112_pathway_semantics_survive_when_trimmed_value_is_invalid() {
    let mut files = base_files();
    files.push((
        "pathways.txt",
        b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional,length,traversal_time,min_width,max_slope\n\
          P1,S1,S2, 9,0,1,30,1\n\
          P2,S1,S2,1, 9,1,30,1\n\
          P3,S1,S2,1,0, -5,30,1\n\
          P4,S1,S2,3,0,1, 0,1\n\
          P5,S1,S2,1,0,1,30, 0\n\
          P6,S1,S2, 3,0,1,30,1\n\
          P7,S1,S2, 7, 1,1,30,1,\n" as &[u8],
    ));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                has(&vr, "DQ_016"),
                "pathways.txt whitespace kök bulgusu korunmalı"
            );
            for rule in ["PTH_004", "PTH_005", "PTH_006", "PTH_007", "PTH_010"] {
                assert_eq!(
                    vr.notices.iter().filter(|n| n.rule_id == rule).count(),
                    1,
                    "{rule} bağımsız semantik hata olarak korunmalı"
                );
            }
            assert_eq!(
                vr.notices.iter().filter(|n| n.rule_id == "PTH_004").count(),
                1,
                "pathway_mode= 3 yalnızca DQ_016 türevi olmalı; PTH_004'e dönüşmemeli"
            );
            assert_eq!(
                vr.notices.iter().filter(|n| n.rule_id == "PTH_016").count(),
                1,
                "trim sonrası geçerli ama birlikte yasak pathway değerleri korunmalı"
            );
            // Planner context (shared step, also on the PTH_007 summary): ends and row values.
            let d = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "PTH_007")
                .and_then(|n| n.details.as_ref())
                .expect("PTH_007 details");
            assert_eq!(d.get("from_stop_id").map(String::as_str), Some("S1"));
            assert_eq!(d.get("to_stop_id").map(String::as_str), Some("S2"));
            assert_eq!(d.get("traversal_time").map(String::as_str), Some("0"));
            assert_eq!(d.get("pathway_mode").map(String::as_str), Some("3"));
            assert!(d.contains_key("affected_rows"), "toplama anahtarı korunmalı");
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// #126: the `suppressed_derivative_*` counter describes the READER MODE, not the feed —
/// `trips.txt` is read with `get_col`, which trims it; no derivative arises there and no key
/// is written. The missing key could be read as "nothing was hidden here".
/// `typed_whitespace_fields` is produced in both modes and names where whitespace hid a typed value.
#[test]
fn dq016_reports_typed_whitespace_in_both_reader_regimes() {
    let mut files = base_files();
    for slot in files.iter_mut() {
        // RowMap path: read raw, derivative arises, K7 suppresses it.
        // `route_long_name` also contains whitespace but is TEXT: trimming it does not make it a number,
        // so it must not enter the list — otherwise the key would mean "every whitespace field".
        if slot.0 == "routes.txt" {
            slot.1 = b"route_id,agency_id,route_short_name,route_long_name,route_type\n\
                       R1,1,101, Ana Hat , 3\n" as &[u8];
        }
        // get_col path: trimmed, so NO derivative arises.
        if slot.0 == "trips.txt" {
            slot.1 =
                b"route_id,service_id,trip_id,wheelchair_accessible\nR1,SV1,T1, 1 \n" as &[u8];
        }
    }

    match run(&files) {
        ValidateResult::Ok(vr) => {
            let details = |file: &str| {
                vr.notices
                    .iter()
                    .find(|n| n.rule_id == "DQ_016" && n.file.as_deref() == Some(file))
                    .unwrap_or_else(|| panic!("{file} için DQ_016 kök bulgusu"))
                    .details
                    .as_ref()
                    .unwrap_or_else(|| panic!("{file} DQ_016 kanıt taşımalı"))
                    .clone()
            };

            let routes = details("routes.txt");
            let trips = details("trips.txt");

            // The asymmetry still EXISTS and is correct: the derivative arises only on the raw-reading path.
            assert!(
                routes.contains_key("suppressed_derivative_rules"),
                "ham okuyan yolda bastırılan türev kaydedilmeli: {routes:?}"
            );
            assert!(
                !trips.contains_key("suppressed_derivative_rules"),
                "trim eden yolda bastırılacak türev yok: {trips:?}"
            );

            // The evidence now exists in BOTH modes — this prevents misreading the asymmetry.
            assert_eq!(
                routes.get("typed_whitespace_fields").map(String::as_str),
                Some("route_type"),
                "{routes:?}"
            );
            assert_eq!(
                trips.get("typed_whitespace_fields").map(String::as_str),
                Some("wheelchair_accessible"),
                "{trips:?}"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// Anchors the BASIS for the K7 branch removed in #125. That branch assumed whitespace would
/// appear in the observed value of a parse rejection on the stream path; but `stop_times`/`shapes`
/// emitters read the value with `get_col`, which applies `.trim()`, so such a notice never arises.
/// If `get_col` ever stops trimming, this test must fail and the removal decision must be revisited
/// — it must not silently become wrong.
#[test]
fn streaming_files_never_report_a_value_with_surrounding_whitespace() {
    let mut files = base_files();
    for slot in files.iter_mut() {
        if slot.0 == "stop_times.txt" {
            slot.1 =
                b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
                       T1, 08:00:00 ,08:00:00,S1, 1 , 0.0 \n\
                       T1,08:10:00, 08:10:00 ,S2,2,100.0\n" as &[u8];
        }
    }
    files.push((
        "shapes.txt",
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
          SH1, 41.0 ,29.0, 1 \n\
          SH1,41.1, 29.1 ,2\n" as &[u8],
    ));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(has(&vr, "DQ_016"), "boşluk kök bulgusu görünür kalmalı");
            for n in vr.notices.iter().filter(|n| {
                matches!(
                    n.file.as_deref(),
                    Some("stop_times.txt") | Some("shapes.txt")
                )
            }) {
                let Some(observed) = n.observed_value.as_deref() else {
                    continue;
                };
                assert_eq!(
                    observed,
                    observed.trim(),
                    "{} akış yolunda çevresi boşluklu değer raporladı: {observed:?}",
                    n.rule_id
                );
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

// ── issue #84: unclosed quote in a stream file BODY ────────────────────────────
//
// K1 never opens the bodies of these four files; the branch leading to K1's body scanner was DEAD
// (removed), and K2 readers silently tolerated an unclosed quote. A single stray quote could therefore
// swallow the rest of the file and the validator would say NOTHING.
// ⚠️ The finding is CRITICAL but NOT FATAL — rationale is in the `common::arc013_unclosed_stream` doc.

fn stream_quote_feed(stop_times: &'static str) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    for slot in files.iter_mut() {
        if slot.0 == "stop_times.txt" {
            slot.1 = stop_times.as_bytes();
        }
    }
    files
}

#[test]
fn arc013_stream_body_unclosed_quote_is_reported() {
    assert!(
        match run(&stream_quote_feed(
            "trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n\
         T1,08:00:00,08:00:00,S1,1,\"Kapanmamis\n\
         T1,08:10:00,08:10:00,S2,2,Normal\n"
        )) {
            ValidateResult::Ok(vr) => has(&vr, "ARC_013"),
            other => panic!("Ok beklendi: {other:?}"),
        },
        "akış gövdesindeki kapanmamış tırnak ARC_013 üretmeli"
    );
}

#[test]
fn arc013_stream_silent_on_valid_quoted_comma() {
    assert!(
        match run(&stream_quote_feed(
            "trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n\
         T1,08:00:00,08:00:00,S1,1,\"Merkez, Kuzey\"\n\
         T1,08:10:00,08:10:00,S2,2,Normal\n"
        )) {
            ValidateResult::Ok(vr) => !has(&vr, "ARC_013") && !has(&vr, "ARC_033"),
            other => panic!("Ok beklendi: {other:?}"),
        },
        "tırnaklanmış virgül GEÇERLİDİR"
    );
}

#[test]
fn arc013_stream_silent_on_valid_doubled_quote() {
    assert!(
        match run(&stream_quote_feed(
            "trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n\
         T1,08:00:00,08:00:00,S1,1,\"5\"\" Hat\"\n\
         T1,08:10:00,08:10:00,S2,2,Normal\n"
        )) {
            ValidateResult::Ok(vr) => !has(&vr, "ARC_013") && !has(&vr, "ARC_033"),
            other => panic!("Ok beklendi: {other:?}"),
        },
        "doğru kaçırılmış tırnak GEÇERLİDİR"
    );
}

#[test]
fn arc013_stream_silent_when_quoted_final_field_ends_at_eof() {
    static SHAPES_WITH_QUOTED_EOF: &[u8] =
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
          \"S1\",\"41.0\",\"29.0\",\"1\"";
    let mut files = base_files();
    files.push(("shapes.txt", SHAPES_WITH_QUOTED_EOF));

    match run(&files) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.notices.iter().any(|n| n.rule_id == "ARC_013" && n.file.as_deref() == Some("shapes.txt")),
                "kapanış tırnağından sonra EOF geçerli CSV olduğundan shapes.txt ARC_013 üretmemeli"
            );
            assert!(
                !vr.notices
                    .iter()
                    .any(|n| n.rule_id == "ARC_033" && n.file.as_deref() == Some("shapes.txt")),
                "doğru kapanan/kaçırılan tırnaklar shapes.txt ARC_033 üretmemeli"
            );
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn arc013_stream_reports_unclosed_final_quoted_field() {
    static SHAPES_WITH_UNCLOSED_EOF: &[u8] =
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
          \"S1\",\"41.0\",\"29.0\",\"1";
    let mut files = base_files();
    files.push(("shapes.txt", SHAPES_WITH_UNCLOSED_EOF));

    match run(&files) {
        ValidateResult::Ok(vr) => assert!(
            vr.notices
                .iter()
                .any(|n| n.rule_id == "ARC_013" && n.file.as_deref() == Some("shapes.txt")),
            "kapanış tırnağı olmadan EOF shapes.txt ARC_013 üretmeli"
        ),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn arc013_stream_bare_quote_is_arc033_not_arc013() {
    // The two cases are DISTINCT: a quote-escaping violation does not corrupt data (ARC_033),
    // while an unclosed quote swallows the rest of the file (ARC_013). Reporting them through
    // the same channel would conflate them.
    match run(&stream_quote_feed(
        "trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n\
         T1,08:00:00,08:00:00,S1,1,5\" Hat\n\
         T1,08:10:00,08:10:00,S2,2,Normal\n",
    )) {
        ValidateResult::Ok(vr) => {
            assert!(has(&vr, "ARC_033"), "çıplak tırnak ARC_033");
            assert!(
                !has(&vr, "ARC_013"),
                "çıplak tırnak tokenization HATASI değildir"
            );
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

// ── issue #92: STRICT type predicates must see the RAW value ──────────────────
//
// `#85` made IDs raw; this is the corresponding change for type predicates. `" https://example.com "`
// carries unescaped whitespace in raw form — the Spec says "special characters must be escaped correctly" —
// but the predicate saw a trimmed proxy and the strict rule stayed SILENT. Only the `DQ_016`
// quality signal remained, so a Spec provision (`P5f72fb5a` KANITLI) was being asserted over a normalized value.

fn agency_url_feed(agency: &'static str) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    for slot in files.iter_mut() {
        if slot.0 == "agency.txt" {
            slot.1 = agency.as_bytes();
        }
    }
    files
}

#[test]
fn url92_padded_url_does_not_satisfy_the_hard_predicate() {
    assert!(
        match run(&agency_url_feed(
            "agency_id,agency_name,agency_url,agency_timezone\n1,T,\" https://example.com \",UTC\n"
        )) {
            ValidateResult::Ok(vr) => has(&vr, "AGN_003"),
            other => panic!("Ok beklendi: {other:?}"),
        },
        "kırpılınca geçerli olan URL sert predikatı KARŞILAMAMALI"
    );
}

#[test]
fn url92_clean_url_stays_valid() {
    assert!(
        match run(&agency_url_feed(
            "agency_id,agency_name,agency_url,agency_timezone\n1,T,https://example.com,UTC\n"
        )) {
            ValidateResult::Ok(vr) => !has(&vr, "AGN_003"),
            other => panic!("Ok beklendi: {other:?}"),
        },
        "zaten kaçırılmış URL geçerli kalmalı"
    );
}

#[test]
fn url92_whitespace_only_url_is_missing_not_invalid() {
    // 🔴 BOUNDARY: `"   "` is a MISSING field, not an "invalid URL". Presence diagnosis trims,
    // while validity sees the raw value — reducing this to one read would erase the distinction.
    match run(&agency_url_feed(
        "agency_id,agency_name,agency_url,agency_timezone\n1,T,\"   \",UTC\n",
    )) {
        ValidateResult::Ok(vr) => {
            let msg = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "AGN_003")
                .map(|n| n.message.clone())
                .unwrap_or_default();
            assert!(
                msg.contains("is required"),
                "boşluk-yalnız değer EKSİK alan olarak bildirilmeli, gelen: {msg}"
            );
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

// ── issue #94: SHP_005 exact monotonicity comparison ───────────────────────────
// The old predicate was `d < prev - 1e-6`: a REAL decrease smaller than 1e-6 was silently
// accepted. This test passes through CSV — only the K5 unit test shows that decimal→f64 parsing
// preserves the producer's order.

fn shp005_feed(shapes: &'static str) -> Vec<(&'static str, &'static [u8])> {
    let mut files = base_files();
    files.push(("shapes.txt", shapes.as_bytes()));
    files
}

#[test]
fn shp005_detects_decrease_smaller_than_old_epsilon() {
    // Exact counterexample from issue #94: decrease of 5e-7.
    match run(&shp005_feed(
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
        S1,41.0,29.0,1,1.0000005\nS1,41.1,29.1,2,1.0000000\n",
    )) {
        ValidateResult::Ok(vr) => assert!(
            has(&vr, "SHP_005"),
            "1e-6'dan küçük azalma SHP_005 üretmeli (#94)"
        ),
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn shp005_counts_shapes_not_decreasing_points() {
    // S1 decreases three times, S2 once: the summary says 2 shapes.
    match run(&shp005_feed(
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
        S1,41.0,29.0,1,9\nS1,41.1,29.1,2,8\nS1,41.2,29.2,3,7\nS1,41.3,29.3,4,6\n\
        S2,41.0,29.0,1,5\nS2,41.1,29.1,2,4\n",
    )) {
        ValidateResult::Ok(vr) => {
            let n: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "SHP_005").collect();
            assert_eq!(n.len(), 1);
            assert_eq!(n[0].observed_value.as_deref(), Some("2"), "{}", n[0].message);
            assert!(n[0].message.contains(" 2 shapes"), "{}", n[0].message);
        }
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn shp005_silent_on_tiny_increase_from_csv() {
    // Same number of decimal places, reverse direction → silent (removing tolerance must not create an FP).
    match run(&shp005_feed(
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
        S1,41.0,29.0,1,1.0000000\nS1,41.1,29.1,2,1.0000005\n",
    )) {
        ValidateResult::Ok(vr) => assert!(
            !has(&vr, "SHP_005"),
            "artan shape_dist_traveled SHP_005 üretmemeli"
        ),
        other => panic!("Ok beklendi: {other:?}"),
    }
}

#[test]
fn shp005_silent_on_equal_values_from_csv() {
    // Equality is a SEPARATE case (#94): the rule is only for `previous > current`.
    match run(&shp005_feed(
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
        S1,41.0,29.0,1,1.0000000\nS1,41.1,29.1,2,1.0000000\n",
    )) {
        ValidateResult::Ok(vr) => assert!(
            !has(&vr, "SHP_005"),
            "eşit shape_dist_traveled SHP_005 üretmemeli"
        ),
        other => panic!("Ok beklendi: {other:?}"),
    }
}

/// When ATR_010/011/012 deduped as `Entity`, every row with an empty `attribution_id` used the same
/// dedup key, so any number of broken references in a feed collapsed to ONE finding. The Spec makes
/// `attributions.attribution_id` **Optional**, so an identity-free file is valid — basing dedup on
/// an optional field silently suppressed the rule. Measurement (`tdg-80245`): 26 dangling `trip_id`
/// → 1 finding; MobilityData reported all 26 in the same feed with `foreign_key_violation`.
#[test]
fn attribution_fk_violations_are_reported_per_row_without_attribution_id() {
    const ATTRIBUTIONS: &[u8] = b"organization_name,is_producer,trip_id\n\
          Org,1,T8\nOrg,1,T9\n";

    let mut files = base_files();
    files.push(("attributions.txt", ATTRIBUTIONS));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let hits: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "ATR_012")
                .collect();
            assert_eq!(
                hits.len(),
                2,
                "kimlik yokken her bozuk trip_id ayrı raporlanmalı: {hits:?}"
            );
            let seen: Vec<&str> = hits
                .iter()
                .filter_map(|n| n.observed_value.as_deref())
                .collect();
            assert!(
                seen.contains(&"T8") && seen.contains(&"T9"),
                "iki farklı trip_id de görünmeli: {seen:?}"
            );
        }
        other => panic!("ValidateResult::Ok beklendi: {other:?}"),
    }
}

/// When ATR_001/ATR_003 deduped as `Entity`, an identity-free file collapsed to one finding and
/// the message did not say how many records were affected. Both violations arise from ONE systemic
/// cause (the column is never written, or role columns are never populated), so per-row emission
/// repeats the same sentence: measurement across 124 feeds meant 391,871 notices for ATR_001 and
/// 6,472 for ATR_003. One file-level summary plus a count in `observed_value` prevents repetition
/// while preserving the affected-record count (FAR_013/DQ_016 pattern).
#[test]
fn attribution_systemic_violations_are_summarized_once_with_a_count() {
    const ATTRIBUTIONS: &[u8] = b"organization_name\nOrg A\nOrg B\nOrg C\n";

    let mut files = base_files();
    files.push(("attributions.txt", ATTRIBUTIONS));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            for rule in ["ATR_001", "ATR_003"] {
                let hits: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == rule).collect();
                assert_eq!(
                    hits.len(),
                    1,
                    "{rule}: dosya başına tek özet beklenir: {hits:?}"
                );
                assert_eq!(
                    hits[0].observed_value.as_deref(),
                    Some("3 rows"),
                    "{rule}: etkilenen kayıt sayısı observed_value'da taşınmalı",
                );
                assert!(
                    hits[0].message.contains('3'),
                    "{rule}: mesaj sayıyı içermeli: {}",
                    hits[0].message,
                );
            }
        }
        other => panic!("ValidateResult::Ok beklendi: {other:?}"),
    }
}

/// ATR_009 belongs to the same class as ATR_001/ATR_003: measured violations equaled the ROW
/// count in every feed (`tdg-82555` 12,240/12,240, `tld-4477` 3,379/3,379), meaning the producer
/// wrote the same two reference fields together on every row. `Entity` dedup reduced this to
/// one per ID, yielding 93 notices in 5 feeds, none saying how many rows were affected.
/// One file-level summary plus a count both avoids repetition and preserves volume.
#[test]
fn attribution_mutually_exclusive_refs_are_summarized_once_with_a_count() {
    const ATTRIBUTIONS: &[u8] =
        b"attribution_id,organization_name,is_producer,agency_id,route_id\n\
          A1,Org A,1,A1,R1\nA2,Org B,1,A1,R1\n";

    let mut files = base_files();
    files.push(("attributions.txt", ATTRIBUTIONS));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let hits: Vec<_> = vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "ATR_009")
                .collect();
            assert_eq!(hits.len(), 1, "dosya başına tek özet beklenir: {hits:?}");
            assert_eq!(
                hits[0].observed_value.as_deref(),
                Some("2 rows"),
                "etkilenen kayıt sayısı observed_value'da taşınmalı",
            );
        }
        other => panic!("ValidateResult::Ok beklendi: {other:?}"),
    }
}

#[test]
fn japanese_text_signal_opens_jp_validation_when_metadata_is_wrong() {
    let mut files = base_files();
    files[0] = (
        "agency.txt",
        b"agency_id,agency_name,agency_url,agency_timezone,agency_lang\n1,\xE6\x9D\xB1\xE4\xBA\xAC\xE3\x83\x90\xE3\x82\xB9,http://test.example,Europe/London,en\n",
    );
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,\xE6\x9D\xB1\xE4\xBA\xAC\xE3\x81\x88\xE3\x81\x8D,41.0,29.0\nS2,London,41.1,29.1\n",
    );
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,en\n",
    ));
    files.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers\nF1,1.00,USD,0,0\n",
    ));

    match run_with_profile(&files, GtfsJpProfile::V4) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.metrics.is_gtfs_jp,
                "Japonca kana metni, bozuk JP metadata'sından bağımsız tespiti açmalı"
            );
            for rule in ["JPN_023", "JPN_024", "JPN_025", "JPN_026"] {
                assert!(has(&vr, rule), "{rule} Japonca metin sinyaliyle çalışmalı");
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn stop_name_kana_signal_opens_jp_validation_when_agency_metadata_is_wrong() {
    let mut files = base_files();
    files[0] = (
        "agency.txt",
        b"agency_id,agency_name,agency_url,agency_timezone,agency_lang\n1,London Bus,http://test.example,Europe/London,en\n",
    );
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,\xE6\x9D\xb1\xE4\xbA\xac\xE3\x81\x88\xE3\x81\x8D,41.0,29.0\nS2,London,41.1,29.1\n",
    );
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,en\n",
    ));
    files.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers\nF1,1.00,USD,0,0\n",
    ));

    match run_with_profile(&files, GtfsJpProfile::V4) {
        ValidateResult::Ok(vr) => {
            assert!(
                vr.metrics.is_gtfs_jp,
                "stop_name kana, independent of agency metadata, should open JP validation"
            );
            for rule in ["JPN_023", "JPN_024", "JPN_025", "JPN_026"] {
                assert!(has(&vr, rule), "{rule} should run from stop_name kana");
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn kanji_only_text_does_not_open_jp_validation() {
    let mut files = base_files();
    files[0] = (
        "agency.txt",
        b"agency_id,agency_name,agency_url,agency_timezone,agency_lang\n1,\xE8\x87\xBA\xE5\x8C\x97\xE5\xB8\x82,http://test.example,UTC,en\n",
    );
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,\xE8\x87\xBA\xE5\x8C\x97\xE8\xBB\x8A\xE7\xAB\x99,41.0,29.0\nS2,Central Station,41.1,29.1\n",
    );
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,en\n",
    ));
    files.push((
        "fare_attributes.txt",
        b"fare_id,price,currency_type,payment_method,transfers\nF1,1.00,USD,0,0\n",
    ));

    match run_with_profile(&files, GtfsJpProfile::V4) {
        ValidateResult::Ok(vr) => {
            assert!(
                !vr.metrics.is_gtfs_jp,
                "Kanji tek başına JP sinyali sayılmamalı"
            );
            for rule in ["JPN_023", "JPN_024", "JPN_025", "JPN_026"] {
                assert!(!has(&vr, rule), "{rule} yalnız Kanji metinle çalışmamalı");
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// Goshogawara demand-responsive taxi pattern (2026-09-19): within one stop group, pickup-only
/// and drop-off-only rows share the same window. The overlap forbidden by the Spec exists when
/// the ROLE also overlaps; a trip without a fixed route is not subject to the shape rule.
#[test]
fn zone_only_flex_trip_is_not_an_overlap_or_shape_gap() {
    fn flex_files(stop_times: &'static [u8]) -> Vec<(&'static str, &'static [u8])> {
        let mut files = base_files();
        files.push((
            "location_groups.txt",
            b"location_group_id,location_group_name\nC1,Area\n",
        ));
        files.push((
            "location_group_stops.txt",
            b"location_group_id,stop_id\nC1,S1\nC1,S2\n",
        ));
        files.push((
            "booking_rules.txt",
            b"booking_rule_id,booking_type,prior_notice_duration_min\nBR1,1,30\n",
        ));
        files[4] = ("stop_times.txt", stop_times);
        files
    }
    let split_roles = flex_files(
        b"trip_id,stop_sequence,location_group_id,pickup_type,drop_off_type,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_booking_rule_id,drop_off_booking_rule_id\n\
          T1,1,C1,2,1,09:00:00,18:00:00,BR1,BR1\n\
          T1,2,C1,1,2,09:00:00,18:00:00,BR1,BR1\n",
    );
    match run(&split_roles) {
        ValidateResult::Ok(vr) => {
            for rule in ["PDW_006", "DQ_006", "RTS_017"] {
                assert!(!has(&vr, rule), "zone-only Flex sefer {rule} üretmemeli");
            }
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }

    // Proof of the gate: when both rows allow pickup, the overlap is real.
    let same_role = flex_files(
        b"trip_id,stop_sequence,location_group_id,pickup_type,drop_off_type,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_booking_rule_id,drop_off_booking_rule_id\n\
          T1,1,C1,2,2,09:00:00,18:00:00,BR1,BR1\n\
          T1,2,C1,2,2,09:00:00,18:00:00,BR1,BR1\n",
    );
    match run(&same_role) {
        ValidateResult::Ok(vr) => assert!(has(&vr, "PDW_006"), "aynı rolde örtüşme PDW_006 üretmeli"),
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

#[test]
fn feed_summary_carries_trimmed_agency_and_feed_info_fields() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang,feed_version,feed_contact_email\n Pub ,https://pub.example,en,,ops@pub.example\n",
    ));
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    let s = &vr.feed_summary;
    assert_eq!(s.agency_count, 1);
    assert_eq!(s.agencies[0].agency_id.as_deref(), Some("1"));
    assert_eq!(s.agencies[0].agency_name, "Test");
    assert_eq!(s.agencies[0].agency_url.as_deref(), Some("http://test.example"));
    assert_eq!(s.agencies[0].agency_phone, None);
    let fi = s.feed_info.as_ref().expect("feed_info özeti olmalı");
    assert_eq!(fi.feed_publisher_name.as_deref(), Some("Pub"));
    assert_eq!(fi.feed_version, None, "boş alan None olmalı");
    assert_eq!(fi.feed_contact_email.as_deref(), Some("ops@pub.example"));

    let vr = match run(&base_files()) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    assert!(vr.feed_summary.feed_info.is_none(), "feed_info.txt yoksa özet de yok");
}

#[test]
fn cal_014_reports_future_only_service_like_mobilitydata() {
    // MD `service_window_outside_feed_period` checks only the active window; a service entirely
    // in the future is not an exception. CAL_014 behaves the same because it is Interop.
    let mut files = base_files();
    files.retain(|(name, _)| *name != "calendar.txt");
    files.push((
        "calendar.txt",
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,1,1,20300101,20300630\n",
    ));
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date\n\
          Pub,https://pub.example,en,20300101,20300331\n",
    ));
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    };
    let n = vr
        .notices
        .iter()
        .find(|n| n.rule_id == "CAL_014")
        .expect("gelecekteki servis feed döneminin dışına taşıyor → CAL_014");
    let d = n.details.as_ref().unwrap();
    assert_eq!(d.get("days_before").map(String::as_str), Some("0"));
    assert_eq!(d.get("days_after").map(String::as_str), Some("91"));
}

#[test]
fn invalid_timepoint_summary_carries_row_examples_and_values() {
    // STM_022 stays one feed summary; it now carries up to 50 row examples (one per trip
    // before a second row from the same trip) with the stop and its times, plus the
    // distribution of the invalid values that were written.
    static TRIPS2: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\n";
    static TIMEPOINTS: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,timepoint\n\
          T1,08:00:00,08:00:00,S1,1,2\nT1,08:10:00,08:10:00,S2,2,2\n\
          T2,09:00:00,09:00:00,S1,1,abc\nT2,09:10:00,09:10:00,S2,2,1\n";
    let mut files = base_files();
    files[3] = ("trips.txt", TRIPS2);
    files[4] = ("stop_times.txt", TIMEPOINTS);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let stm022: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_022")
        .collect();
    assert_eq!(stm022.len(), 1, "STM_022 tek feed özeti olmalı");
    assert_eq!(stm022[0].observed_value.as_deref(), Some("3"));
    let d = stm022[0].details.as_ref().expect("STM_022 özet ayrıntısı");
    let get = |k: &str| d.get(k).map(String::as_str);
    assert_eq!(get("affected_rows"), Some("3"));
    // Round robin: T1's first row, T2's row, then T1's second row.
    assert_eq!(get("example_0_trip"), Some("T1"));
    assert_eq!(get("example_0_stop_id"), Some("S1"));
    assert_eq!(get("example_0_stop_sequence"), Some("1"));
    assert_eq!(get("example_0_arrival"), Some("08:00:00"));
    assert_eq!(get("example_0_observed"), Some("2"));
    assert_eq!(get("example_1_trip"), Some("T2"));
    assert_eq!(get("example_1_observed"), Some("abc"));
    assert_eq!(get("example_2_trip"), Some("T1"));
    assert_eq!(get("example_2_stop_id"), Some("S2"));
    assert_eq!(get("example_3_trip"), None);
    assert_eq!(get("value_0"), Some("2"));
    assert_eq!(get("value_0_count"), Some("2"));
    assert_eq!(get("value_1"), Some("abc"));
    assert_eq!(get("value_1_count"), Some("1"));
}

#[test]
fn invalid_timepoint_summary_caps_examples_at_fifty() {
    let mut trips = String::from("route_id,service_id,trip_id\n");
    let mut times =
        String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence,timepoint\n");
    for i in 0..60 {
        trips.push_str(&format!("R1,SVC1,T{i:02}\n"));
        times.push_str(&format!(
            "T{i:02},08:00:00,08:00:00,S1,1,7\nT{i:02},08:10:00,08:10:00,S2,2,1\n"
        ));
    }
    let trips: &'static [u8] = Box::leak(trips.into_bytes().into_boxed_slice());
    let times: &'static [u8] = Box::leak(times.into_bytes().into_boxed_slice());
    let mut files = base_files();
    files[3] = ("trips.txt", trips);
    files[4] = ("stop_times.txt", times);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let n = vr
        .notices
        .iter()
        .find(|n| n.rule_id == "STM_022")
        .expect("STM_022");
    let d = n.details.as_ref().expect("ayrıntı");
    assert_eq!(d.get("affected_rows").map(String::as_str), Some("60"));
    assert!(d.get("example_49_trip").is_some());
    assert!(d.get("example_50_trip").is_none(), "en fazla 50 örnek");
}

#[test]
fn unit_mismatch_on_one_shape_is_a_trip_finding_with_the_drawn_length() {
    // shapes.txt in metres, stop_times in kilometres: ratio 0.001. The finding carries the drawn
    // shape length in metres so the planner card can show which side uses the other unit.
    static TRIPS1: &[u8] = b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\n";
    static SHAPES1: &[u8] =
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
          SH1,41.0,29.0,1,0\nSH1,41.1,29.1,2,13900\n";
    static TIMES1: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
          T1,08:00:00,08:00:00,S1,1,0\nT1,08:10:00,08:10:00,S2,2,13.9\n";
    let mut files = base_files();
    files[3] = ("trips.txt", TRIPS1);
    files[4] = ("stop_times.txt", TIMES1);
    files.push(("shapes.txt", SHAPES1));
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let found: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_024")
        .collect();
    assert_eq!(found.len(), 1);
    let n = found[0];
    assert_eq!(n.entity_type, gtfs_core::EntityType::Trip);
    assert_eq!(n.entity_id.as_deref(), Some("T1"));
    assert_eq!(n.observed_value.as_deref(), Some("13.90"));
    assert_eq!(n.expected_value.as_deref(), Some("13900.00"));
    let d = n.details.as_ref().expect("STM_024 ayrıntısı");
    let get = |k: &str| d.get(k).map(String::as_str);
    assert_eq!(get("shape_id"), Some("SH1"));
    assert_eq!(get("stop_times_max"), Some("13.90"));
    assert_eq!(get("shape_max"), Some("13900.00"));
    assert_eq!(get("stop_id"), Some("S2"));
    assert_eq!(get("stop_sequence"), Some("2"));
    assert_eq!(get("affected_trips"), Some("1"));
    let length: f64 = get("shape_length_m")
        .expect("çizim uzunluğu")
        .parse()
        .unwrap();
    assert!((13_000.0..15_000.0).contains(&length), "{length}");
}

#[test]
fn a_distance_gap_that_fits_no_unit_is_not_called_a_unit_mismatch() {
    // mdb-2065: the ratio is 0.17, which no pair of units gives. The finding stays; its text
    // must not send the producer after a unit setting.
    let found = |shapes: usize, last: &str| {
        let mut trips = String::from("route_id,service_id,trip_id,shape_id\n");
        let mut pts =
            String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n");
        let mut times = String::from(
            "trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n",
        );
        for i in 0..shapes {
            // The first shape carries the ratio under test, any other one is in kilometres.
            let last = if i == 0 { last } else { "13.9" };
            trips.push_str(&format!("R1,SVC1,T{i},SH{i}\n"));
            pts.push_str(&format!("SH{i},41.0,29.0,1,0\nSH{i},41.1,29.1,2,13900\n"));
            times.push_str(&format!(
                "T{i},08:00:00,08:00:00,S1,1,0\nT{i},08:10:00,08:10:00,S2,2,{last}\n"
            ));
        }
        let leak = |s: String| -> &'static [u8] { Box::leak(s.into_bytes().into_boxed_slice()) };
        let mut n = findings_with(
            &[("trips.txt", leak(trips)), ("stop_times.txt", leak(times)), ("shapes.txt", leak(pts))],
            "STM_024",
        );
        assert_eq!(n.len(), 1, "{n:?}");
        n.pop().unwrap()
    };
    let one = found(1, "2363");
    assert_eq!(detail(&one, "message_variant").as_deref(), Some("mismatch"));
    assert!(!format!("{} {}", one.message, one.remediation).contains("different units"), "{one:?}");
    // Kilometres and miles for metres keep the unit text.
    for unit in ["13.9", "8.637"] {
        let n = found(1, unit);
        assert_eq!(detail(&n, "message_variant"), None);
        assert!(n.message.contains("different units"), "{n:?}");
    }
    // One shape without a unit reason is enough to drop the claim for the feed.
    assert_eq!(detail(&found(2, "2363"), "message_variant").as_deref(), Some("feed_mismatch"));
    assert_eq!(detail(&found(2, "13.9"), "message_variant").as_deref(), Some("feed_summary"));
}

#[test]
fn unit_mismatch_on_several_shapes_is_one_feed_summary_with_shape_examples() {
    // Two flagged shapes used by three trips. Before, Row-level dedup (no line) silently kept one
    // trip finding; now the feed gets one summary that names every shape.
    static TRIPS3: &[u8] =
        b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\nR1,SVC1,T2,SH2\nR1,SVC1,T3,SH1\n";
    static SHAPES2: &[u8] =
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
          SH1,41.0,29.0,1,0\nSH1,41.1,29.1,2,13900\n\
          SH2,41.1,29.1,1,0\nSH2,41.0,29.0,2,13900\n";
    static TIMES3: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
          T1,08:00:00,08:00:00,S1,1,0\nT1,08:10:00,08:10:00,S2,2,13.9\n\
          T2,09:00:00,09:00:00,S2,1,0\nT2,09:10:00,09:10:00,S1,2,13.9\n\
          T3,10:00:00,10:00:00,S1,1,0\nT3,10:10:00,10:10:00,S2,2,13.9\n";
    let mut files = base_files();
    files[3] = ("trips.txt", TRIPS3);
    files[4] = ("stop_times.txt", TIMES3);
    files.push(("shapes.txt", SHAPES2));
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let found: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_024")
        .collect();
    assert_eq!(found.len(), 1, "birden çok shape tek feed özeti olmalı");
    let n = found[0];
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!(n.observed_value.as_deref(), Some("2"));
    let d = n.details.as_ref().expect("özet ayrıntısı");
    let get = |k: &str| d.get(k).map(String::as_str);
    assert_eq!(get("message_variant"), Some("feed_summary"));
    assert_eq!(get("affected_shapes"), Some("2"));
    assert_eq!(get("affected_trips"), Some("3"));
    assert_eq!(get("example_0_shape_id"), Some("SH1"));
    assert_eq!(get("example_0_trip"), Some("T1"));
    assert_eq!(get("example_1_shape_id"), Some("SH2"));
    assert_eq!(get("example_1_trip"), Some("T2"));
    assert_eq!(get("example_1_stop_id"), Some("S1"));
    assert!(get("example_1_shape_length_m").is_some());
    assert_eq!(get("example_2_trip"), None);
}

#[test]
fn unit_mismatch_compares_distances_at_the_stops_places() {
    // A 20 km line with a point every km; the trip runs km 2 to km 8 only.
    let found = |shapes: usize, stop_unit: f64, loop_line: bool| {
        let mut shp = String::from(
            "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n",
        );
        let mut trips = String::from("route_id,service_id,trip_id,shape_id\n");
        let mut times = String::from(
            "trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n",
        );
        for s in 0..shapes {
            for i in 0..=20 {
                // The loop goes 10 km out and comes back over the same road.
                let at = if loop_line && i > 10 { 20 - i } else { i };
                shp += &format!("H{s},{:.6},29.0,{i},{}\n", 41.0 + at as f64 * 0.0089932, i * 1000);
            }
            trips += &format!("R1,SVC1,T{s},H{s}\n");
            for (n, km) in [2, 5, 8].into_iter().enumerate() {
                let dist = km as f64 * 1000.0 * stop_unit;
                times += &format!("T{s},08:{0:02}:00,08:{0:02}:00,K{km},{n},{dist}\n", n * 10);
            }
        }
        let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
        for km in [2, 5, 8] {
            stops += &format!("K{km},Stop {km},{:.6},29.0\n", 41.0 + km as f64 * 0.0089932);
        }
        let mut files = base_files();
        files[1] = ("stops.txt", stops.as_bytes());
        files[3] = ("trips.txt", trips.as_bytes());
        files[4] = ("stop_times.txt", times.as_bytes());
        files.push(("shapes.txt", shp.as_bytes()));
        let ValidateResult::Ok(vr) = run(&files) else {
            panic!("ValidateResult::Ok expected");
        };
        vr.notices.iter().filter(|n| n.rule_id == "STM_024").count()
    };
    assert_eq!(found(1, 1.0, false), 0, "a part of the line, same unit");
    assert_eq!(found(1, 1.0, true), 0, "a line that passes each stop twice, same unit");
    assert_eq!(found(1, 0.621371, false), 1, "miles for kilometres");
    assert_eq!(found(1, 1000.0, false), 1, "millimetres for metres");
    assert_eq!(found(1, 1.093613, false), 0, "yards on one shape are too close to call");
    assert_eq!(found(6, 1.093613, false), 1, "yards on the whole feed");
    assert_eq!(found(6, 1.0, false), 0);
}

/// With kilometres in stop_times.txt and metres in shapes.txt every stop is off its place: 2,424
/// SHP_024 findings of one feed repeated its one STM_024.
#[test]
fn shp024_leaves_shapes_in_another_unit_to_stm024() {
    // One 20 km line in metres per entry, with a trip past km 2, 5, 5.03 and 8 and its distances.
    let found = |trips_dists: &[[f64; 4]]| -> (Vec<String>, Vec<String>) {
        let at = |km: f64| 41.0 + km * 0.0089932;
        let mut shp = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n");
        let mut trips = String::from("route_id,service_id,trip_id,shape_id\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n");
        for (s, dists) in trips_dists.iter().enumerate() {
            for km in 0..=20 {
                shp += &format!("H{s},{:.6},29.0,{km},{}\n", at(f64::from(km)), km * 1000);
            }
            trips += &format!("R1,SVC1,T{s},H{s}\n");
            for (n, dist) in dists.iter().enumerate() {
                times += &format!("T{s},08:{0:02}:00,08:{0:02}:00,K{n},{n},{dist}\n", n * 10);
            }
        }
        let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
        for (n, km) in [2.0, 5.0, 5.03, 8.0].into_iter().enumerate() {
            stops += &format!("K{n},Stop {n},{:.6},29.0\n", at(km));
        }
        let mut files = base_files();
        files[1] = ("stops.txt", stops.as_bytes());
        files[3] = ("trips.txt", trips.as_bytes());
        files[4] = ("stop_times.txt", times.as_bytes());
        files.push(("shapes.txt", shp.as_bytes()));
        let ValidateResult::Ok(vr) = run(&files) else { panic!("ValidateResult::Ok expected") };
        let of = |rule: &str| vr.notices.iter().filter(|n| n.rule_id == rule).cloned().collect::<Vec<_>>();
        let unit = of("STM_024").iter().map(|n| detail(n, "message_variant").unwrap_or("units".into())).collect();
        let place = of("SHP_024")
            .iter()
            .map(|n| format!("{} {}", detail(n, "shape_id").unwrap(), n.entity_id.as_deref().unwrap()))
            .collect();
        (unit, place)
    };
    let words = |list: &[&str]| -> Vec<String> { list.iter().map(|w| w.to_string()).collect() };
    let all = words(&["H0 K0", "H0 K1", "H0 K2", "H0 K3"]);

    assert_eq!(found(&[[2000.0, 5000.0, 5030.0, 8000.0]]), (vec![], vec![]), "one unit");
    assert_eq!(found(&[[2.0, 5.0, 5.03, 8.0]]), (words(&["units"]), vec![]), "kilometres");
    // Rounded distances give two stops one value: the unit is still told.
    assert_eq!(found(&[[2.0, 5.0, 5.0, 8.0]]), (words(&["units"]), vec![]), "equal neighbours");
    // A distance that falls, or never grows, tells no unit: the stops are listed.
    assert_eq!(found(&[[2.0, 5.0, 4.9, 8.0]]), (vec![], all.clone()), "falls");
    assert_eq!(found(&[[5.0; 4]]), (vec![], all.clone()), "never grows");
    // 1.4 is no unit: the stops still show where the two files part.
    assert_eq!(found(&[[2800.0, 7000.0, 7042.0, 11200.0]]), (words(&["mismatch"]), all), "no unit");
    // Only the shape in the other unit is left out.
    assert_eq!(
        found(&[[2.0, 5.0, 5.03, 8.0], [2000.0, 5000.0, 7000.0, 8000.0]]),
        (words(&["units"]), words(&["H1 K2"]))
    );
}

#[test]
fn unit_mismatch_on_a_short_line_and_its_trip_count() {
    // A 300 m line in km, the trip's distances in miles: each stop is under 100 m from the place its
    // own distance names, and the unit is still wrong. T2 runs the shape without distances.
    let mut files = base_files();
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon\nA,A,41.0,29.0\nB,B,41.001349,29.0\nC,C,41.002698,29.0\n",
    );
    files[3] = (
        "trips.txt",
        b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,H\nR1,SVC1,T2,H\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
          T1,08:00:00,08:00:00,A,1,0\nT1,08:02:00,08:02:00,B,2,0.0932\nT1,08:04:00,08:04:00,C,3,0.1864\n\
          T2,09:00:00,09:00:00,A,1,\nT2,09:02:00,09:02:00,B,2,\nT2,09:04:00,09:04:00,C,3,\n",
    );
    files.push((
        "shapes.txt",
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
          H,41.0,29.0,1,0\nH,41.001349,29.0,2,0.15\nH,41.002698,29.0,3,0.3\n",
    ));
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok expected");
    };
    let found: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "STM_024").collect();
    assert_eq!(found.len(), 1);
    let d = found[0].details.as_ref().unwrap();
    assert_eq!(d.get("affected_trips").map(String::as_str), Some("1"));
}

#[test]
fn unit_mismatch_is_found_when_only_a_later_trip_of_each_shape_has_it() {
    // Six 4 km lines in metres. On each, the first trip agrees and the second writes yards.
    let mut shp =
        String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n");
    let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
    let mut trips = String::from("route_id,service_id,trip_id,shape_id\n");
    let mut times = String::from(
        "trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n",
    );
    for s in 0..6 {
        for km in 0..=4 {
            let lat = 41.0 + km as f64 * 0.0089932;
            shp += &format!("H{s},{lat:.6},{},{km},{}\n", 29 + s, km * 1000);
            stops += &format!("K{s}_{km},Stop,{lat:.6},{}\n", 29 + s);
        }
        for (name, unit) in [("a", 1.0), ("b", 1.093613)] {
            trips += &format!("R1,SVC1,T{s}{name},H{s}\n");
            for km in 0..=4 {
                let (at, dist) = (km * 5, km as f64 * 1000.0 * unit);
                times += &format!("T{s}{name},08:{at:02}:00,08:{at:02}:00,K{s}_{km},{km},{dist}\n");
            }
        }
    }
    let mut files = base_files();
    files[1] = ("stops.txt", stops.as_bytes());
    files[3] = ("trips.txt", trips.as_bytes());
    files[4] = ("stop_times.txt", times.as_bytes());
    files.push(("shapes.txt", shp.as_bytes()));
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok expected");
    };
    let found: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "STM_024").collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].observed_value.as_deref(), Some("6"));
}

#[test]
fn extra_fields_name_their_cause_only_when_the_row_shows_it() {
    let cause = |stops: &str| {
        let mut files = base_files();
        files[1] = ("stops.txt", stops.as_bytes());
        let ValidateResult::Ok(vr) = run(&files) else {
            panic!("ValidateResult::Ok expected");
        };
        let n = vr.notices.iter().find(|n| n.rule_id == "ARC_012").expect("ARC_012");
        let get = |k: &str| n.details.as_ref().and_then(|d| d.get(k)).map(|v| v.to_string());
        (get("message_variant"), get("cause_column"), get("cause_value"))
    };
    let some = |a: &str, b: &str, c: &str| (Some(a.into()), Some(b.into()), Some(c.into()));
    const H: &str = "stop_id,stop_name,stop_lat,stop_lon\n";
    // ntd-60097 and tld-4310.
    assert_eq!(
        cause(&format!("{H}S1,Bed, Bath & Beyond,41.0,29.0\nS2,B,41.1,29.1\n")),
        some("unquoted_comma", "stop_name", "Bed, Bath & Beyond")
    );
    assert_eq!(
        cause(&format!("{H}S1,Konak,38,4186111,27,1258333\nS2,B,41.1,29.1\n")),
        some("decimal_comma", "stop_lat", "38,4186111")
    );
    // A long text is shown around its comma (ntd-20223).
    let long = "x".repeat(200);
    let (_, _, value) = cause(&format!("{H}S1,{long} cars, trucks,41.0,29.0\nS2,B,41.1,29.1\n"));
    assert!(value.unwrap().ends_with("x cars, trucks"));
    // mdb-2013 ends every row with a comma.
    assert_eq!(cause(&format!("{H}S1,A,41.0,29.0,\nS2,B,41.1,29.1,\n")), some("trailing_comma", "", ""));
    // The shifted row ends with its own empty fields, which are not extra commas.
    const D: &str = "stop_id,stop_lat,stop_lon,stop_name,stop_desc\n";
    assert_eq!(
        cause(&format!("{D}S1,41.0,29.0,Otogar, Merkez,\nS2,41.1,29.1,B,\n")),
        some("unquoted_comma", "stop_name", "Otogar, Merkez")
    );
    assert_eq!(
        cause(&format!("{D}S1,38,4186111,27,1258333,,\nS2,41.1,29.1,B,\n")),
        some("decimal_comma", "stop_lat", "38,4186111")
    );
    // An extra field and a file that puts a space after every comma.
    // i32::MIN has no absolute value.
    for row in ["S1,A,Z1,41.0,29.0", "S1, A, B, 41.0, 29.0", "S1,A,-2147483648,000,123,456"] {
        assert_eq!(cause(&format!("{H}{row}\nS2,B,41.1,29.1\n")), (None, None, None), "{row}");
    }
}

#[test]
fn same_place_stop_pair_is_one_finding_across_trips_and_directions() {
    // mdb-853 (FlixBus): one stop pair at one coordinate gave 18 findings, one per monthly trip
    // copy and direction. The record to fix is the pair, so A→B and B→A on any number of trips
    // give one finding that lists the trips.
    static STOPS5: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S0,Start,40.9,28.9\nS1,Ferry,41.0,29.0\nS2,Terminal,41.0,29.0\nS3,End,41.1,29.1\n\
          S4,Other1,42.0,30.0\nS5,Other2,42.0,30.0\n";
    static TRIPS4: &[u8] = b"route_id,service_id,trip_id\n\
          R1,SVC1,T1\nR1,SVC1,T2\nR1,SVC1,T3\nR1,SVC1,T4\n";
    static TIMES4: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S0,1\nT1,08:10:00,08:10:00,S1,2\nT1,08:11:00,08:11:00,S2,3\nT1,08:20:00,08:20:00,S3,4\n\
          T2,09:00:00,09:00:00,S0,1\nT2,09:10:00,09:10:00,S1,2\nT2,09:11:00,09:11:00,S2,3\nT2,09:20:00,09:20:00,S3,4\n\
          T3,10:00:00,10:00:00,S3,1\nT3,10:10:00,10:10:00,S2,2\nT3,10:11:00,10:11:00,S1,3\nT3,10:20:00,10:20:00,S0,4\n\
          T4,11:00:00,11:00:00,S4,1\nT4,11:10:00,11:10:00,S5,2\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS5);
    files[3] = ("trips.txt", TRIPS4);
    files[4] = ("stop_times.txt", TIMES4);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let found: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_021")
        .collect();
    assert_eq!(found.len(), 2, "iki farklı durak çifti, iki bulgu");
    let ferry = found
        .iter()
        .find(|n| n.entity_id.as_deref() == Some("T1"))
        .expect("Ferry/Terminal çifti T1 ile temsil edilmeli");
    let d = ferry.details.as_ref().expect("ayrıntı");
    let get = |k: &str| d.get(k).map(String::as_str);
    assert_eq!(get("affected_trips"), Some("3"));
    assert_eq!(
        get("prev_stop_id"),
        Some("S0"),
        "temsilci kendi satır bağlamını korur"
    );
    assert_eq!(get("example_0_trip"), Some("T1"));
    assert_eq!(get("example_1_trip"), Some("T2"));
    assert_eq!(get("example_2_trip"), Some("T3"));
    assert_eq!(
        get("example_2_stop_a"),
        Some("S2"),
        "ters yön kendi sırasıyla listelenir"
    );
    assert_eq!(get("example_2_stop_a_sequence"), Some("2"));
    assert_eq!(get("example_3_trip"), None);
    assert!(ferry.message.contains("on 3 trips"));
    let other = found
        .iter()
        .find(|n| n.entity_id.as_deref() == Some("T4"))
        .expect("ikinci çift");
    assert_eq!(
        other
            .details
            .as_ref()
            .and_then(|d| d.get("affected_trips"))
            .map(String::as_str),
        Some("1")
    );
}

#[test]
fn stm025_is_one_finding_per_route_direction_and_stop_pair() {
    // Three R1 trips run S1 -> S2 in 5, 5 and 3 s; one R2 trip runs the same pair in 4 s.
    // Before 2026-11-13 that was four findings; now one per (route, direction, pair): two.
    // segment_count adds back up to four and every trip is listed.
    static ROUTES2: &[u8] =
        b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR2,1,202,3\n";
    static TRIPS3: &[u8] =
        b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\nR1,SVC1,T3\nR2,SVC1,T4\n";
    static STOPS_NEAR: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,Near1,41.0,29.0\nS2,Near2,41.0005,29.0\n";
    static TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:00:05,08:00:05,S2,2\n\
          T2,09:00:00,09:00:00,S1,1\nT2,09:00:05,09:00:05,S2,2\n\
          T3,10:00:00,10:00:00,S1,1\nT3,10:00:03,10:00:03,S2,2\n\
          T4,11:00:00,11:00:00,S1,1\nT4,11:00:04,11:00:04,S2,2\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_NEAR);
    files[2] = ("routes.txt", ROUTES2);
    files[3] = ("trips.txt", TRIPS3);
    files[4] = ("stop_times.txt", TIMES);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let found: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_025")
        .collect();
    assert_eq!(found.len(), 2, "rota başına bir STM_025");
    let total: usize = found
        .iter()
        .map(|n| {
            n.details
                .as_ref()
                .unwrap()
                .get("segment_count")
                .unwrap()
                .parse::<usize>()
                .unwrap()
        })
        .sum();
    assert_eq!(total, 4, "segment_count eski bulgu sayısına toplanmalı");
    let r1 = found
        .iter()
        .find(|n| n.scope_key.as_deref() == Some("R1"))
        .expect("R1 bulgusu");
    let d = r1.details.as_ref().unwrap();
    let get = |k: &str| d.get(k).map(|v| v.to_string());
    assert_eq!(get("trip_count").as_deref(), Some("3"));
    assert_eq!(get("segment_count").as_deref(), Some("3"));
    assert_eq!(get("trips").as_deref(), Some("T1,T2,T3"));
    assert_eq!(get("trips_parts").as_deref(), Some("1"));
    assert_eq!(get("duration_min_seconds").as_deref(), Some("3"));
    assert_eq!(get("duration_max_seconds").as_deref(), Some("5"));
    // The example is the shortest trip, and its own rows travel with it.
    assert_eq!(get("example_trip_id").as_deref(), Some("T3"));
    assert_eq!(get("duration_seconds").as_deref(), Some("3"));
    assert_eq!(get("stop_b_arrival").as_deref(), Some("10:00:03"));
    assert_eq!(r1.observed_value.as_deref(), Some("3-5s"));
}

#[test]
fn stm025_is_one_feed_summary_when_most_segments_are_short() {
    // 101 stops `step` degrees apart (0.00018 = 20 m), one trip. `short` segments take 5 s, the
    // rest 20 s.
    let found = |short: usize, step: f64| {
        let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        let mut at = 8 * 3600;
        for i in 0..=100 {
            stops += &format!("S{i},Point {i},{:.6},29.0\n", 41.0 + i as f64 * step);
            if i > 0 {
                at += if i <= short { 5 } else { 20 };
            }
            let clock = format!("{:02}:{:02}:{:02}", at / 3600, at / 60 % 60, at % 60);
            times += &format!("T1,{clock},{clock},S{i},{i}\n");
        }
        let mut files = base_files();
        files[1] = ("stops.txt", stops.as_bytes());
        files[4] = ("stop_times.txt", times.as_bytes());
        let ValidateResult::Ok(vr) = run(&files) else {
            panic!("ValidateResult::Ok expected");
        };
        vr.notices
            .iter()
            .filter(|n| n.rule_id == "STM_025")
            .cloned()
            .collect::<Vec<_>>()
    };
    // Half of the segments is not "most": still one finding per stop pair.
    assert_eq!(found(50, 0.00018).len(), 50);
    // Stops 133 m apart are real stops with wrong times: the pairs say where.
    assert_eq!(found(60, 0.0012).len(), 60);

    let summary = found(60, 0.00018);
    assert_eq!(summary.len(), 1);
    let d = summary[0].details.as_ref().unwrap();
    let get = |k: &str| d.get(k).map(|v| v.to_string());
    assert_eq!(get("message_variant").as_deref(), Some("feed_summary"));
    assert_eq!(get("short_segments").as_deref(), Some("60"));
    assert_eq!(get("timed_segments").as_deref(), Some("100"));
    assert_eq!(get("share_pct").as_deref(), Some("60"));
    assert_eq!(get("median_distance_m").as_deref(), Some("20"));
    assert_eq!(get("example_trip_id").as_deref(), Some("T1"));
}

#[test]
fn short_time_and_long_distance_segments_carry_their_stops_and_measures() {
    // STM_025 (under 10 s) and STM_026 (over 50 km straight line) carry the segment context the
    // planner card lists: both stops' sequences and times, the neighbours, and the measured
    // duration or distance. STM_025 is one finding per route, direction and stop pair (2026-11-13).
    static STOPS_FAR: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,Near1,41.0,29.0\nS2,Near2,41.0005,29.0\nS3,Far,42.0,29.0\n";
    static TIMES_FAR: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:00:05,08:00:05,S2,2\nT1,09:30:00,09:30:00,S3,3\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS_FAR);
    files[4] = ("stop_times.txt", TIMES_FAR);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let details = |rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let d = details("STM_025");
    let get = |k: &str| d.get(k).cloned();
    assert_eq!(get("duration_seconds").as_deref(), Some("5"));
    assert_eq!(get("distance_meters").as_deref(), Some("56"));
    assert_eq!(get("stop_a_sequence").as_deref(), Some("1"));
    assert_eq!(get("stop_b_arrival").as_deref(), Some("08:00:05"));
    assert_eq!(get("next_stop_id").as_deref(), Some("S3"));

    let d = details("STM_026");
    let get = |k: &str| d.get(k).cloned();
    assert_eq!(get("threshold_km").as_deref(), Some("50"));
    assert_eq!(get("stop_a_sequence").as_deref(), Some("2"));
    assert_eq!(get("prev_stop_id").as_deref(), Some("S1"));
    let meters: f64 = get("distance_meters").expect("mesafe").parse().unwrap();
    assert!((100_000.0..120_000.0).contains(&meters), "{meters}");
}

#[test]
fn geo_002_does_not_trust_a_day_added_by_mistake() {
    // 00:10 → 00:05 is a wrong time; the day added for it gives 24 hours for 330 km.
    let far = |second: &str| -> bool {
        let times = format!("trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,00:10:00,00:10:00,S1,1\nT1,{second},{second},FAR,2\n");
        let mut files = base_files();
        files[1] = ("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\nS1,A,41.0,29.0\nS2,B,41.1,29.1\nS3,C,41.2,29.2\nFAR,D,44.0,29.0\n");
        files[4] = ("stop_times.txt", times.as_bytes());
        match run(&files) {
            ValidateResult::Ok(vr) => vr.notices.iter().any(|n| n.rule_id == "GEO_002"),
            other => panic!("ValidateResult::Ok expected, got: {other:?}"),
        }
    };
    assert!(far("00:05:00"), "a day added by mistake");
    assert!(!far("05:10:00"), "five hours are enough");
}

#[test]
fn geo_002_clears_the_station_of_a_stop_in_place() {
    // A trip reaches platform P1. Its station and the platform beside it have no trips; P3 has the
    // same station but lies 20 km away. X is a stop of its own that no trip uses: under 1,500 km.
    let mut files = base_files();
    files[1] = ("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\nS1,A,41.0,29.0,,\nS2,B,41.1,29.1,,\nS3,C,41.2,29.2,,\nS4,D,41.3,29.2,,\nS5,E,41.4,29.2,,\nS6,F,41.5,29.2,,\nS7,G,41.6,29.2,,\nP1,P,44.0,29.0,0,ST\nST,P,44.001,29.0,1,\nP2,P,44.002,29.0,0,ST\nP3,P,44.18,29.0,0,ST\nX,X,44.003,29.0,0,\n");
    let reported = |second: &str| -> Vec<String> {
        let times = format!("trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,{second},{second},P1,2\n");
        let mut files = files.clone();
        files[4] = ("stop_times.txt", times.as_bytes());
        match run(&files) {
            ValidateResult::Ok(vr) => {
                let far = vr.notices.iter().filter(|n| n.rule_id == "GEO_002");
                let mut ids: Vec<String> = far.filter_map(|n| n.entity_id.as_deref().map(String::from)).collect();
                ids.sort();
                ids
            }
            other => panic!("ValidateResult::Ok expected, got: {other:?}"),
        }
    };
    assert_eq!(reported("13:00:00"), ["P3"]);
    assert_eq!(reported("08:30:00"), ["P1", "P2", "P3", "ST"]);
}

#[test]
fn geo_002_gives_a_stop_that_no_trip_uses_a_larger_distance() {
    // NEAR lies about 330 km from the median, WRONG about 3,900 km; ENT is an entrance of the
    // station whose platform P has trips, all 330 km away and out of reach in ten minutes.
    let mut files = base_files();
    files[1] = ("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\nS1,A,41.0,29.0,,\nS2,B,41.1,29.1,,\nS3,C,41.2,29.2,,\nS4,D,41.3,29.2,,\nS5,E,41.4,29.2,,\nS6,F,41.5,29.2,,\nS7,G,41.6,29.2,,\nS8,H,41.6,29.3,,\nNEAR,N,44.2,29.0,,\nWRONG,W,6.0,29.0,,\nST,P,44.2,29.5,1,\nP,P,44.2,29.5,0,ST\nENT,P,44.2,29.5,2,ST\n");
    let reported = |files: &[(&'static str, &[u8])]| -> Vec<String> {
        match run(files) {
            ValidateResult::Ok(vr) => {
                let far = vr.notices.iter().filter(|n| n.rule_id == "GEO_002");
                let mut ids: Vec<String> = far.filter_map(|n| n.entity_id.as_deref().map(String::from)).collect();
                ids.sort();
                ids
            }
            other => panic!("ValidateResult::Ok expected, got: {other:?}"),
        }
    };
    files[4] = ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,P,2\n");
    assert_eq!(reported(&files), ["ENT", "P", "ST", "WRONG"]);
    // Without stop times nobody knows which stops are unused.
    files[4] = ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    assert_eq!(reported(&files), ["ENT", "NEAR", "P", "ST", "WRONG"]);
}

#[test]
fn stm_028_ignores_days_added_by_mistake() {
    // The midnight correction adds a day whenever an early time goes backwards. Where that is not
    // a real midnight, the days pile up and a half-hour trip read as hundreds of hours.
    let durations = |rows: &str| -> Vec<String> {
        let body = format!("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n{rows}");
        let mut files = base_files();
        files[4] = ("stop_times.txt", body.as_bytes());
        match run(&files) {
            ValidateResult::Ok(vr) => vr
                .notices
                .iter()
                .filter(|n| n.rule_id == "STM_028")
                .map(|n| n.observed_value.clone().unwrap_or_default())
                .collect(),
            other => panic!("ValidateResult::Ok expected, got: {other:?}"),
        }
    };
    let row = |time: &str, stop: &str, seq: u32| format!("T1,{time},{time},{stop},{seq}\n");
    let trip = |times: &[(&str, u32)]| -> String {
        times
            .iter()
            .enumerate()
            .map(|(i, (time, seq))| row(time, if i % 2 == 0 { "S1" } else { "S2" }, *seq))
            .collect()
    };

    // A small step back after midnight is a wrong time, not a new day.
    let small = trip(&[("00:10:00", 1), ("00:05:00", 2), ("00:30:00", 3)]);
    assert!(durations(&small).is_empty(), "small step back");
    let after_midnight = trip(&[("23:50:00", 1), ("00:30:00", 2), ("00:05:00", 3)]);
    assert!(durations(&after_midnight).is_empty(), "small step back after a real midnight");

    // Several departures under one trip_id: the same stop_sequence comes with many times.
    let repeated = trip(&[
        ("00:00:00", 1),
        ("23:00:00", 1),
        ("00:05:00", 2),
        ("23:05:00", 2),
        ("00:10:00", 3),
        ("23:10:00", 3),
    ]);
    assert!(durations(&repeated).is_empty(), "repeated stop_sequence");

    // Real midnights still count: two nights written as 00:xx make a 49-hour trip.
    let nights = trip(&[
        ("23:00:00", 1),
        ("00:30:00", 2),
        ("23:30:00", 3),
        ("00:30:00", 4),
        ("23:59:00", 5),
    ]);
    assert_eq!(durations(&nights), ["48:59:00"], "two real midnights");

    // No day was added: the times of the file themselves are over the limit.
    let written = trip(&[("08:00:00", 1), ("09:00:00", 1), ("33:00:00", 2)]);
    assert_eq!(durations(&written), ["25:00:00"], "written over 24:00");
}

#[test]
fn trip_duration_and_invalid_distance_findings_carry_planner_context() {
    // STM_028 names the longest step between timed stops (a day rolled over by mistake),
    // STM_029 the stop count and the straight-line distance between the end stops, and STM_030
    // the stop with the invalid cumulative distance between its neighbours' values.
    static STOPS3: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\nS3,Stop3,41.2,29.2\n";
    let details = |files: &[(&str, &[u8])], rule: &str| match run(files) {
        ValidateResult::Ok(vr) => vr
            .notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor")),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS3);

    static LONG: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:30:00,08:30:00,S2,2\nT1,33:00:00,33:00:00,S3,3\n";
    files[4] = ("stop_times.txt", LONG);
    let d = details(&files, "STM_028");
    let get = |k: &str| d.get(k).cloned();
    assert_eq!(get("gap_stop_a").as_deref(), Some("S2"));
    assert_eq!(get("gap_stop_b").as_deref(), Some("S3"));
    assert_eq!(get("gap_from").as_deref(), Some("08:30:00"));
    assert_eq!(get("gap_to").as_deref(), Some("33:00:00"));
    assert_eq!(get("gap_seconds").as_deref(), Some("88200"));
    assert_eq!(get("first_stop_sequence").as_deref(), Some("1"));
    assert_eq!(get("stop_count").as_deref(), Some("3"));

    static SHORT: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:00:00,08:00:00,S2,2\nT1,08:00:30,08:00:30,S3,3\n";
    files[4] = ("stop_times.txt", SHORT);
    let d = details(&files, "STM_029");
    let get = |k: &str| d.get(k).cloned();
    assert_eq!(get("stop_count").as_deref(), Some("3"));
    assert_eq!(get("duration_seconds").as_deref(), Some("30"));
    assert_eq!(get("last_stop_sequence").as_deref(), Some("3"));
    let meters: f64 = get("distance_meters").expect("mesafe").parse().unwrap();
    assert!((25_000.0..30_000.0).contains(&meters), "{meters}");

    static NEGATIVE: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
          T1,08:00:00,08:00:00,S1,1,0\nT1,08:10:00,08:10:00,S2,2,-5\nT1,08:20:00,08:20:00,S3,3,10\n";
    files[4] = ("stop_times.txt", NEGATIVE);
    let d = details(&files, "STM_030");
    let get = |k: &str| d.get(k).cloned();
    assert_eq!(get("stop_id").as_deref(), Some("S2"));
    assert_eq!(get("stop_sequence").as_deref(), Some("2"));
    assert_eq!(get("arrival").as_deref(), Some("08:10:00"));
    assert_eq!(get("prev_stop_id").as_deref(), Some("S1"));
    assert_eq!(get("prev_shape_dist_traveled").as_deref(), Some("0"));
    assert_eq!(get("next_stop_id").as_deref(), Some("S3"));
    assert_eq!(get("next_shape_dist_traveled").as_deref(), Some("10"));
}

#[test]
fn stop_time_findings_032_to_040_carry_planner_context() {
    // STM_032 names the two rows sharing a sequence, STM_033 the trip's only stop, STM_034 the
    // row's stop and times, STM_035 the repeated stop's segment, STM_037–040 the Flex zone, its
    // window and booking rules. Counts are unchanged; only details are added.
    let details = |files: &[(&str, &[u8])], rule: &str| match run(files) {
        ValidateResult::Ok(vr) => vr
            .notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor")),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let mut files = base_files();

    static DUP_SEQ: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,1\n";
    files[4] = ("stop_times.txt", DUP_SEQ);
    let d = details(&files, "STM_032");
    assert_eq!(d.get("first_stop_id").map(String::as_str), Some("S1"));
    assert_eq!(d.get("second_stop_id").map(String::as_str), Some("S2"));
    assert_eq!(
        d.get("second_arrival").map(String::as_str),
        Some("08:10:00")
    );

    static ONE_STOP: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S2,7\n";
    files[4] = ("stop_times.txt", ONE_STOP);
    let d = details(&files, "STM_033");
    assert_eq!(d.get("stop_id").map(String::as_str), Some("S2"));
    assert_eq!(d.get("stop_sequence").map(String::as_str), Some("7"));
    assert_eq!(d.get("departure").map(String::as_str), Some("08:00:00"));

    static HALF_TIME: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,,S2,2\nT1,08:20:00,08:20:00,S1,3\n";
    files[4] = ("stop_times.txt", HALF_TIME);
    let d = details(&files, "STM_034");
    assert_eq!(d.get("stop_id").map(String::as_str), Some("S2"));
    assert_eq!(d.get("stop_sequence").map(String::as_str), Some("2"));
    assert_eq!(d.get("arrival").map(String::as_str), Some("08:10:00"));

    static REPEAT: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT1,08:15:00,08:15:00,S2,3\n";
    files[4] = ("stop_times.txt", REPEAT);
    let d = details(&files, "STM_035");
    assert_eq!(d.get("stop_id").map(String::as_str), Some("S2"));
    assert_eq!(d.get("stop_a_sequence").map(String::as_str), Some("2"));
    assert_eq!(d.get("stop_b_sequence").map(String::as_str), Some("3"));
    assert_eq!(
        d.get("stop_b_arrival").map(String::as_str),
        Some("08:15:00")
    );
    assert_eq!(d.get("prev_stop_id").map(String::as_str), Some("S1"));

    static FLEX: &[u8] = b"trip_id,stop_id,location_id,stop_sequence,arrival_time,departure_time,\
start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_booking_rule_id,drop_off_booking_rule_id\n\
          T1,,Z1,1,08:00:00,08:00:00,10:00:00,09:00:00,,\n\
          T1,,Z2,2,,,11:00:00,,BR1,\n";
    files[4] = ("stop_times.txt", FLEX);
    for rule in ["STM_037", "STM_038", "STM_040"] {
        let d = details(&files, rule);
        assert_eq!(
            d.get("location_id").map(String::as_str),
            Some("Z1"),
            "{rule}"
        );
        assert_eq!(
            d.get("window_start").map(String::as_str),
            Some("10:00:00"),
            "{rule}"
        );
        assert_eq!(
            d.get("window_end").map(String::as_str),
            Some("09:00:00"),
            "{rule}"
        );
        assert_eq!(
            d.get("stop_sequence").map(String::as_str),
            Some("1"),
            "{rule}"
        );
    }
    assert_eq!(
        details(&files, "STM_037")
            .get("arrival")
            .map(String::as_str),
        Some("08:00:00")
    );
    let d = details(&files, "STM_039");
    assert_eq!(d.get("location_id").map(String::as_str), Some("Z2"));
    assert_eq!(d.get("window_start").map(String::as_str), Some("11:00:00"));
    assert_eq!(d.get("window_end"), None);
    assert_eq!(
        d.get("pickup_booking_rule_id").map(String::as_str),
        Some("BR1")
    );
}

#[test]
fn repeated_stop_is_one_finding_per_route_and_stop() {
    // STM_035: S2 twice in a row on two trips of R1 and one trip of R2. The record to fix is each
    // route's stop pattern, so R1 and R2 give one finding each; R1's lists both its trips.
    static ROUTES2: &[u8] =
        b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR2,1,102,3\n";
    static TRIPS3: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\nR2,SVC1,T3\n";
    static TIMES3: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT1,08:15:00,08:15:00,S2,3\n\
          T2,09:00:00,09:00:00,S1,1\nT2,09:10:00,09:10:00,S2,2\nT2,09:15:00,09:15:00,S2,3\n\
          T3,10:00:00,10:00:00,S1,1\nT3,10:10:00,10:10:00,S2,2\nT3,10:15:00,10:15:00,S2,3\n";
    let mut files = base_files();
    files[2] = ("routes.txt", ROUTES2);
    files[3] = ("trips.txt", TRIPS3);
    files[4] = ("stop_times.txt", TIMES3);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let found: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_035")
        .collect();
    assert_eq!(found.len(), 2, "hat + durak başına bir bulgu");
    let r1 = found
        .iter()
        .find(|n| n.entity_id.as_deref() == Some("T1"))
        .expect("R1 bulgusu T1 ile temsil edilmeli");
    let d = r1.details.as_ref().expect("ayrıntı");
    let get = |k: &str| d.get(k).map(String::as_str);
    assert_eq!(get("route_id"), Some("R1"));
    assert_eq!(get("affected_trips"), Some("2"));
    assert_eq!(get("example_0_trip"), Some("T1"));
    assert_eq!(get("example_1_trip"), Some("T2"));
    assert_eq!(get("example_1_stop_b_arrival"), Some("09:15:00"));
    assert_eq!(get("example_2_trip"), None);
    assert!(r1.message.contains("on 2 trips"));
    let r2 = found
        .iter()
        .find(|n| n.entity_id.as_deref() == Some("T3"))
        .expect("R2 bulgusu");
    assert_eq!(
        r2.details
            .as_ref()
            .and_then(|d| d.get("affected_trips"))
            .map(String::as_str),
        Some("1")
    );
}

#[test]
fn unsorted_stop_times_summary_names_each_trips_case_and_place() {
    // STM_036 stays one feed summary. T1 writes a stop after a later one (sequence 2 then 1),
    // T2's rows are spread over the file (T1's rows sit between them): each example says which.
    static TRIPS2: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\n";
    static UNSORTED: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T2,07:00:00,07:00:00,S1,1\n\
          T1,08:10:00,08:10:00,S2,2\nT1,08:00:00,08:00:00,S1,1\n\
          T2,07:10:00,07:10:00,S2,2\n";
    let mut files = base_files();
    files[3] = ("trips.txt", TRIPS2);
    files[4] = ("stop_times.txt", UNSORTED);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let found: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_036")
        .collect();
    assert_eq!(found.len(), 1, "STM_036 feed başına tek özet");
    let d = found[0].details.as_ref().expect("özet ayrıntısı");
    let get = |k: &str| d.get(k).map(String::as_str);
    assert_eq!(get("affected_trips"), Some("2"));
    assert_eq!(get("order_trips"), Some("1"));
    assert_eq!(get("scattered_trips"), Some("1"));
    assert_eq!(get("example_0_trip"), Some("T1"));
    assert_eq!(get("example_0_kind"), Some("order"));
    assert_eq!(get("example_0_curr_stop"), Some("S1"));
    assert_eq!(get("example_0_prev_stop"), Some("S2"));
    assert_eq!(get("example_1_trip"), Some("T2"));
    assert_eq!(get("example_1_kind"), Some("scattered"));
    assert_eq!(get("example_1_line_from"), Some("2"));
    assert_eq!(get("example_1_line_to"), Some("5"));
}

#[test]
fn blank_lines_between_rows_do_not_make_a_trip_scattered() {
    // mdb-1806/3494/501: blank lines between the rows of a trip moved the editor line numbers, and
    // STM_036 called a grouped trip scattered. A trip really spread over the file is still found,
    // with its editor lines.
    static TRIPS2: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\nR1,SVC1,T3\n";
    static BLANKS: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\r\n\r\n\
          T1,08:00:00,08:00:00,S1,1\r\n\r\nT1,08:10:00,08:10:00,S2,2\r\n\r\n\
          T2,07:00:00,07:00:00,S1,1\r\n\r\nT3,09:00:00,09:00:00,S1,1\r\n\r\n\
          T2,07:10:00,07:10:00,S2,2\r\n\r\nT3,09:10:00,09:10:00,S2,2\r\n";
    let mut files = base_files();
    files[3] = ("trips.txt", TRIPS2);
    files[4] = ("stop_times.txt", BLANKS);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let found: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_036")
        .collect();
    assert_eq!(found.len(), 1, "STM_036 feed başına tek özet");
    let d = found[0].details.as_ref().expect("özet ayrıntısı");
    let get = |k: &str| d.get(k).map(String::as_str);
    assert_eq!(get("affected_trips"), Some("2"), "T1 grouped; T2 and T3 scattered");
    assert_eq!(get("example_0_trip"), Some("T2"));
    assert_eq!(get("example_0_line_from"), Some("7"));
    assert_eq!(get("example_0_line_to"), Some("11"));
    assert_eq!(get("example_1_trip"), Some("T3"));
}

#[test]
fn stm017_ignores_on_demand_zone_rows_but_keeps_missing_fixed_stops() {
    // mdb-2447: fixed stops alternate with on-demand zone rows (location_id + window, no
    // stop_id). Every fixed stop carries a distance; the zone rows carry none, as they must
    // (MobilityData `forbidden_shape_dist_traveled`). That trip has no STM_017. A trip whose
    // FIXED stop lacks a distance still has one, counted over fixed stops only.
    static TRIPS2: &[u8] =
        b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\nR1,SVC1,T2,SH1\n";
    static SHAPES1: &[u8] =
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
          SH1,41.0,29.0,1,0\nSH1,41.1,29.1,2,13900\n";
    static TIMES_FLEX: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,location_id,stop_sequence,\
start_pickup_drop_off_window,end_pickup_drop_off_window,shape_dist_traveled\n\
          T1,08:00:00,08:00:00,S1,,1,,,0\n\
          T1,,,,Z1,2,08:00:00,08:10:00,\n\
          T1,08:10:00,08:10:00,S2,,3,,,13900\n\
          T2,09:00:00,09:00:00,S1,,1,,,0\n\
          T2,,,,Z1,2,09:00:00,09:10:00,\n\
          T2,09:10:00,09:10:00,S2,,3,,,\n";
    let mut files = base_files();
    files[3] = ("trips.txt", TRIPS2);
    files[4] = ("stop_times.txt", TIMES_FLEX);
    files.push(("shapes.txt", SHAPES1));
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let found: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_017")
        .collect();
    assert_eq!(
        found.len(),
        1,
        "yalnız sabit durağı eksik olan T2: {found:?}"
    );
    assert_eq!(found[0].entity_id.as_deref(), Some("T2"));
    let d = found[0].details.as_ref().expect("ayrıntı");
    let get = |k: &str| d.get(k).map(String::as_str);
    assert_eq!(get("stop_count"), Some("2"), "bölge satırı durak sayılmaz");
    assert_eq!(get("affected_stop_count"), Some("1"));
    assert_eq!(get("missing_0_stop_id"), Some("S2"));
    assert_eq!(get("missing_1_stop_id"), None);
}

#[test]
fn stop_time_findings_041_to_047_carry_planner_context() {
    // STM_041 names the row's stop and zone, STM_042 the stop and the headsign text, STM_043 the
    // trip's ends and distinct stops, STM_046 the stop and times of the row without a trip, and
    // STM_047 the rows of its trip summary. Counts are unchanged; only details are added.
    let details = |files: &[(&str, &[u8])], rule: &str| match run(files) {
        ValidateResult::Ok(vr) => vr
            .notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor")),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let mut files = base_files();
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static BOTH: &[u8] = b"trip_id,stop_id,location_id,stop_sequence,arrival_time,departure_time,\
start_pickup_drop_off_window,end_pickup_drop_off_window\n\
          T1,S1,Z1,1,08:00:00,08:00:00,,\n";
    files[4] = ("stop_times.txt", BOTH);
    let d = details(&files, "STM_041");
    assert_eq!(get(&d, "stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "location_id").as_deref(), Some("Z1"));
    assert_eq!(get(&d, "stop_sequence").as_deref(), Some("1"));

    static HEADSIGN: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n\
          T1,08:00:00,08:00:00,S1,1,Centre*\nT1,08:10:00,08:10:00,S2,2,\n";
    files[4] = ("stop_times.txt", HEADSIGN);
    let d = details(&files, "STM_042");
    assert_eq!(get(&d, "stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "stop_headsign").as_deref(), Some("Centre*"));
    assert_eq!(get(&d, "departure").as_deref(), Some("08:00:00"));

    let mut long = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n".to_vec();
    for i in 0..201u32 {
        let (h, m) = (6 + i / 60, i % 60);
        let stop = if i % 2 == 0 { "S1" } else { "S2" };
        long.extend_from_slice(
            format!("T1,{h:02}:{m:02}:00,{h:02}:{m:02}:00,{stop},{}\n", i + 1).as_bytes(),
        );
    }
    files[4] = ("stop_times.txt", &long);
    let d = details(&files, "STM_043");
    assert_eq!(get(&d, "first_stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "first_departure").as_deref(), Some("06:00:00"));
    assert_eq!(get(&d, "last_stop_sequence").as_deref(), Some("201"));
    assert_eq!(get(&d, "last_arrival").as_deref(), Some("09:20:00"));
    assert_eq!(get(&d, "stop_count").as_deref(), Some("201"));
    assert_eq!(get(&d, "distinct_stops").as_deref(), Some("2"));

    static NO_TRIP: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n,08:20:00,08:21:00,S3,4\n";
    files[4] = ("stop_times.txt", NO_TRIP);
    let d = details(&files, "STM_046");
    assert_eq!(get(&d, "stop_id").as_deref(), Some("S3"));
    assert_eq!(get(&d, "stop_sequence").as_deref(), Some("4"));
    assert_eq!(get(&d, "arrival").as_deref(), Some("08:20:00"));

    static TIMEPOINT: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,timepoint\n\
          T1,08:00:00,08:00:00,S1,1,1\nT1,,08:12:00,S3,3,1\nT1,,,S2,2,1\n";
    files[4] = ("stop_times.txt", TIMEPOINT);
    let d = details(&files, "STM_047");
    assert_eq!(get(&d, "affected_rows").as_deref(), Some("2"));
    // In stop order: sequence 2 (both missing) before sequence 3 (arrival missing).
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "example_0_missing").as_deref(), Some("both"));
    assert_eq!(get(&d, "example_1_stop_id").as_deref(), Some("S3"));
    assert_eq!(get(&d, "example_1_missing").as_deref(), Some("arrival"));
    assert_eq!(get(&d, "example_1_departure").as_deref(), Some("08:12:00"));
    assert_eq!(get(&d, "message_variant"), None);
}

#[test]
fn flex_and_repeated_time_findings_051_to_055_carry_planner_context() {
    // STM_051/052/054/055 name the Flex row's zone, window and sequence; STM_053 names the example
    // trip's longest same-time run with one row either side. Counts are unchanged.
    let details = |files: &[(&str, &[u8])], rule: &str| match run(files) {
        ValidateResult::Ok(vr) => vr
            .notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor")),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let mut files = base_files();
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static FLEX: &[u8] = b"trip_id,stop_id,location_id,stop_sequence,arrival_time,departure_time,\
start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type,\
continuous_pickup,continuous_drop_off\n\
          T1,,Z1,1,,,08:00:00,12:00:00,0,0,0,3\n";
    files[4] = ("stop_times.txt", FLEX);
    for rule in ["STM_051", "STM_052", "STM_054", "STM_055"] {
        let d = details(&files, rule);
        assert_eq!(get(&d, "location_id").as_deref(), Some("Z1"), "{rule}");
        assert_eq!(
            get(&d, "window_start").as_deref(),
            Some("08:00:00"),
            "{rule}"
        );
        assert_eq!(get(&d, "window_end").as_deref(), Some("12:00:00"), "{rule}");
        assert_eq!(get(&d, "stop_sequence").as_deref(), Some("1"), "{rule}");
    }

    static SAME: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT1,08:10:00,08:10:00,S3,3\n\
          T1,08:10:00,08:10:00,S1,4\nT1,08:20:00,08:20:00,S2,5\nT1,08:30:00,08:30:00,S3,6\n";
    files[4] = ("stop_times.txt", SAME);
    let d = details(&files, "STM_053");
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T1"));
    assert_eq!(get(&d, "run_length").as_deref(), Some("3"));
    // One row before the run, the three run rows, one row after; nothing further.
    let roles: Vec<_> = (0..6)
        .map(|i| get(&d, &format!("example_{i}_role")))
        .collect();
    assert_eq!(
        roles,
        [
            Some("before"),
            Some("run"),
            Some("run"),
            Some("run"),
            Some("after"),
            None
        ]
        .map(|r| r.map(str::to_string))
    );
    assert_eq!(get(&d, "example_0_stop_sequence").as_deref(), Some("1"));
    assert_eq!(get(&d, "example_1_stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "example_3_arrival").as_deref(), Some("08:10:00"));
    assert_eq!(get(&d, "example_4_stop_sequence").as_deref(), Some("5"));
}

#[test]
fn empty_timepoint_summary_carries_counts_and_first_rows() {
    // STM_050 is one feed summary with the file's row count and the first rows in file order.
    // GTFS asks for timepoint only on rows "with defined arrival or departure times", so the
    // row without a time (S2) is not counted.
    static ROWS: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,timepoint\n\
          T1,08:00:00,08:00:00,S1,1,1\nT1,,,S2,2,\nT1,08:10:00,08:10:00,S1,3,\nT1,08:20:00,08:20:00,S2,4,\n";
    let mut files = base_files();
    files[4] = ("stop_times.txt", ROWS);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi")
    };
    let hits: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_050")
        .collect();
    assert_eq!(hits.len(), 1, "tek feed özeti");
    assert_eq!(hits[0].observed_value.as_deref(), Some("2"));
    let d = hits[0]
        .details
        .clone()
        .expect("STM_050 ayrıntısı bekleniyor");
    let get = |key: &str| d.get(key).map(|v| v.to_string());
    assert_eq!(get("empty_rows").as_deref(), Some("2"));
    assert_eq!(get("empty_rows_with_time").as_deref(), Some("2"));
    assert_eq!(get("total_rows").as_deref(), Some("4"));
    assert_eq!(get("example_0_trip_id").as_deref(), Some("T1"));
    assert_eq!(get("example_0_stop_id").as_deref(), Some("S1"));
    assert_eq!(get("example_0_stop_sequence").as_deref(), Some("3"));
    assert_eq!(get("example_0_departure").as_deref(), Some("08:10:00"));
    assert_eq!(get("example_1_stop_sequence").as_deref(), Some("4"));
    assert_eq!(get("example_2_stop_id"), None);

    static UNTIMED: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,timepoint\n\
          T1,08:00:00,08:00:00,S1,1,1\nT1,,,S2,2,\nT1,08:10:00,08:10:00,S1,3,1\n";
    files[4] = ("stop_times.txt", UNTIMED);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi")
    };
    assert!(!has(&vr, "STM_050"), "saati olmayan satır STM_050 üretmemeli");
}

#[test]
fn findings_058_to_061_carry_planner_context() {
    // STM_058 names the Flex row's zone and window, STM_059 the stop row and both booking sides,
    // STM_060 the two overlapping records with their zone rings, and STM_061 the stop pair's
    // sequences and the fastest trip's times. Counts are unchanged.
    let details = |files: &[(&str, &[u8])], rule: &str| match run(files) {
        ValidateResult::Ok(vr) => vr
            .notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor")),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());
    let mut files = base_files();

    static BAD_WINDOW: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,\
end_pickup_drop_off_window,pickup_type,drop_off_type\n\
          T1,Z1,1,9am,12:00:00,2,2\n";
    files[4] = ("stop_times.txt", BAD_WINDOW);
    let d = details(&files, "STM_058");
    assert_eq!(get(&d, "location_id").as_deref(), Some("Z1"));
    assert_eq!(get(&d, "window_start").as_deref(), Some("9am"));
    assert_eq!(get(&d, "window_end").as_deref(), Some("12:00:00"));

    static PHONE: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,\
pickup_type,drop_off_type,pickup_booking_rule_id\n\
          T1,08:00:00,08:00:00,S1,1,2,0,\nT1,08:10:00,08:10:00,S2,2,0,0,\n";
    let mut phone = files.clone();
    phone[4] = ("stop_times.txt", PHONE);
    phone.push((
        "booking_rules.txt",
        b"booking_rule_id,booking_type,prior_notice_duration_min\nBR1,1,30\n",
    ));
    let d = details(&phone, "STM_059");
    assert_eq!(get(&d, "stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "stop_sequence").as_deref(), Some("1"));
    assert_eq!(get(&d, "pickup_type").as_deref(), Some("2"));
    assert_eq!(get(&d, "drop_off_type").as_deref(), Some("0"));
    assert_eq!(get(&d, "pickup_booking_rule_id"), None);

    static OVERLAP: &[u8] = b"trip_id,location_id,stop_sequence,start_pickup_drop_off_window,\
end_pickup_drop_off_window,pickup_type,drop_off_type\n\
        T1,Z1,1,08:00:00,10:00:00,2,1\nT1,Z2,2,09:00:00,11:00:00,2,2\n";
    let d = details(&flex_overlap_feed(ZONES, OVERLAP), "STM_060");
    assert_eq!(get(&d, "zone_a_id").as_deref(), Some("Z1"));
    assert_eq!(get(&d, "zone_b_id").as_deref(), Some("Z2"));
    assert_eq!(get(&d, "zone_b_stop_sequence").as_deref(), Some("2"));
    assert_eq!(get(&d, "zone_a_window_end").as_deref(), Some("10:00:00"));
    assert_eq!(get(&d, "zone_a_drop_off").as_deref(), Some("false"));
    assert_eq!(get(&d, "overlap").as_deref(), Some("pickup"));
    assert_eq!(get(&d, "window_overlap_start").as_deref(), Some("09:00:00"));
    assert_eq!(get(&d, "window_overlap_end").as_deref(), Some("10:00:00"));
    // The ring is lat,lon (GeoJSON stores lon,lat).
    assert_eq!(
        get(&d, "zone_b_ring").as_deref(),
        Some("5.00000,5.00000;15.00000,5.00000;15.00000,15.00000;5.00000,15.00000;5.00000,5.00000")
    );

    static FAR_STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,Stop1,41.0,29.0\nSM,Mid,41.0,29.01\nS2,Stop2,41.2,29.2\n";
    static FAR_TRIPS: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\n";
    // The faster trip (4 minutes against 5) is the example, and the card's sequences must come
    // from it with its times. The two trips write different sequences (1/3 and 10/30), and the
    // check runs both ways round, so whichever trip `by_trip` meets first, one case would mix
    // the first trip's sequences with the faster trip's times.
    static FAR_T2_FAST: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:01:00,08:01:00,SM,2\nT1,08:05:00,08:05:00,S2,3\n\
          T2,09:00:00,09:00:00,S1,10\nT2,09:01:00,09:01:00,SM,20\nT2,09:04:00,09:04:00,S2,30\n";
    static FAR_T1_FAST: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:01:00,08:01:00,SM,2\nT1,08:04:00,08:04:00,S2,3\n\
          T2,09:00:00,09:00:00,S1,10\nT2,09:01:00,09:01:00,SM,20\nT2,09:05:00,09:05:00,S2,30\n";
    let mut far = files.clone();
    far[1] = ("stops.txt", FAR_STOPS);
    far[3] = ("trips.txt", FAR_TRIPS);
    for (times, trip, a, b, dep, arr) in [
        (FAR_T2_FAST, "T2", "10", "30", "09:00:00", "09:04:00"),
        (FAR_T1_FAST, "T1", "1", "3", "08:00:00", "08:04:00"),
    ] {
        far[4] = ("stop_times.txt", times);
        let d = details(&far, "STM_061");
        assert_eq!(get(&d, "example_trip_id").as_deref(), Some(trip));
        assert_eq!(get(&d, "stop_a_sequence").as_deref(), Some(a), "{trip}");
        assert_eq!(get(&d, "stop_b_sequence").as_deref(), Some(b), "{trip}");
        assert_eq!(get(&d, "stop_a_departure").as_deref(), Some(dep));
        assert_eq!(get(&d, "stop_b_arrival").as_deref(), Some(arr));
        assert_eq!(get(&d, "between_stops").as_deref(), Some("1"));
        assert_eq!(get(&d, "threshold_kmh").as_deref(), Some("120"));
    }
}

#[test]
fn stm061_measures_distance_stop_by_stop() {
    // A out 6 km to B and back to C beside A: the endpoints are 0.08 km apart as the crow
    // flies, so the old straight-line measure saw no distant pair. Measured stop by stop
    // (MobilityData's method) the trip covers 12 km in 5 minutes, 144 km/h over the
    // 120 km/h bus limit.
    let mut files = base_files();
    files[1] = (
        "stops.txt",
        b"stop_id,stop_name,stop_lat,stop_lon\nA,A,41.000,29.000\nB,B,41.054,29.000\nC,C,41.000,29.001\n",
    );
    files[4] = (
        "stop_times.txt",
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,A,1\nT1,08:03:00,08:03:00,B,2\nT1,08:05:00,08:05:00,C,3\n",
    );
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("ValidateResult::Ok beklendi");
    };
    let hits: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_061")
        .collect();
    assert_eq!(hits.len(), 1, "STM_061 bekleniyor");
    let dist = hits[0]
        .details
        .as_ref()
        .and_then(|d| d.get("dist_km"))
        .map(|v| v.to_string());
    assert_eq!(dist.as_deref(), Some("12.0"));
}

#[test]
fn midnight_and_service_day_findings_carry_neighbour_rows() {
    // STM_045, STM_048 and STM_049 name the faulty row's sequence and times and the previous
    // and next row, so the planner card can show previous / faulty / next. Counts unchanged.
    let details = |files: &[(&str, &[u8])], rule: &str| match run(files) {
        ValidateResult::Ok(vr) => vr
            .notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor")),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());
    let mut files = base_files();

    static LATE: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,26:50:00,26:50:00,S1,1\nT1,27:20:00,27:30:00,S2,2\nT1,27:40:00,27:40:00,S3,3\n";
    files[4] = ("stop_times.txt", LATE);
    let d = details(&files, "STM_045");
    assert_eq!(get(&d, "stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "stop_sequence").as_deref(), Some("2"));
    assert_eq!(get(&d, "arrival").as_deref(), Some("27:20:00"));
    assert_eq!(get(&d, "departure").as_deref(), Some("27:30:00"));
    assert_eq!(get(&d, "prev_stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "prev_departure").as_deref(), Some("26:50:00"));
    assert_eq!(get(&d, "next_stop_id").as_deref(), Some("S3"));
    assert_eq!(get(&d, "next_stop_sequence").as_deref(), Some("3"));

    static WRAP: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,23:40:00,23:40:00,S1,1\nT1,00:10:00,00:10:00,S2,2\nT1,00:20:00,00:20:00,S3,3\n";
    files[4] = ("stop_times.txt", WRAP);
    let d = details(&files, "STM_048");
    assert_eq!(get(&d, "stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "stop_sequence").as_deref(), Some("2"));
    assert_eq!(get(&d, "arrival").as_deref(), Some("00:10:00"));
    assert_eq!(get(&d, "expected_time").as_deref(), Some("24:10:00"));
    assert_eq!(get(&d, "prev_stop_sequence").as_deref(), Some("1"));
    assert_eq!(get(&d, "prev_arrival").as_deref(), Some("23:40:00"));
    assert_eq!(get(&d, "next_stop_id").as_deref(), Some("S3"));

    static SAME_ROW: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,23:30:00,23:30:00,S1,1\nT1,23:58:00,00:02:00,S2,2\nT1,24:10:00,24:10:00,S3,3\n";
    files[4] = ("stop_times.txt", SAME_ROW);
    let d = details(&files, "STM_049");
    assert_eq!(get(&d, "stop_sequence").as_deref(), Some("2"));
    assert_eq!(get(&d, "arrival").as_deref(), Some("23:58:00"));
    assert_eq!(get(&d, "departure").as_deref(), Some("00:02:00"));
    assert_eq!(get(&d, "prev_stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "next_arrival").as_deref(), Some("24:10:00"));

    // STM_003/004 (add_malformed_time_context) name the stop sequences too.
    static MALFORMED: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,8:6O,08:10:00,S2,2\nT1,08:20:00,08:20:00,S3,3\n";
    files[4] = ("stop_times.txt", MALFORMED);
    let d = details(&files, "STM_003");
    assert_eq!(get(&d, "stop_sequence").as_deref(), Some("2"));
    assert_eq!(get(&d, "prev_stop_sequence").as_deref(), Some("1"));
    assert_eq!(get(&d, "next_stop_sequence").as_deref(), Some("3"));
}

#[test]
fn data_quality_findings_003_to_011_carry_planner_context() {
    // DQ_005 names the last day any calendar runs, DQ_005b/009 the trip count and first trips,
    // DQ_005c the stops without a position, DQ_006 the routes without shapes and an example trip,
    // DQ_010 the agencies routes do use, DQ_011 the one stop. Counts are unchanged.
    let details = |files: &[(&str, &[u8])], rule: &str| match run(files) {
        ValidateResult::Ok(vr) => {
            let hits: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == rule).collect();
            assert_eq!(hits.len(), 1, "{rule} tek bulgu");
            hits[0]
                .details
                .clone()
                .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
        }
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    // DQ_006: the base trip has no shape.
    let d = details(&base_files(), "DQ_006");
    assert_eq!(get(&d, "shapeless_trips").as_deref(), Some("1"));
    assert_eq!(get(&d, "fixed_trips").as_deref(), Some("1"));
    assert_eq!(get(&d, "route_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "route_0_route_id").as_deref(), Some("R1"));
    assert_eq!(get(&d, "route_0_trips").as_deref(), Some("1"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T1"));

    // DQ_005: both calendars ended; the later one is shown.
    static OLD_CALENDAR: &[u8] =
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,0,0,20250101,20250630\nSVC2,1,1,1,1,1,0,0,20250101,20250331\n";
    let mut files = base_files();
    files[5] = ("calendar.txt", OLD_CALENDAR);
    let d = details(&files, "DQ_005");
    assert_eq!(get(&d, "service_count").as_deref(), Some("2"));
    assert_eq!(get(&d, "last_active_date").as_deref(), Some("20250630"));
    assert_eq!(get(&d, "last_service_id").as_deref(), Some("SVC1"));
    assert_eq!(get(&d, "today").as_deref(), Some("20260515"));

    // DQ_005b / DQ_009: stop_times.txt has only its header.
    static NO_TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n";
    let mut files = base_files();
    files[4] = ("stop_times.txt", NO_TIMES);
    for rule in ["DQ_005b", "DQ_009"] {
        let d = details(&files, rule);
        assert_eq!(get(&d, "trip_count").as_deref(), Some("1"), "{rule}");
        assert_eq!(
            get(&d, "example_0_trip_id").as_deref(),
            Some("T1"),
            "{rule}"
        );
        assert_eq!(
            get(&d, "example_0_route_id").as_deref(),
            Some("R1"),
            "{rule}"
        );
        assert_eq!(
            get(&d, "example_0_service_id").as_deref(),
            Some("SVC1"),
            "{rule}"
        );
    }

    // DQ_005c: two of three stops have no position.
    static NO_COORDS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,Stop1,41.0,29.0,1,\nS2,Stop2,,,0,S1\nS3,Stop3,,,,\n";
    let mut files = base_files();
    files[1] = ("stops.txt", NO_COORDS);
    let d = details(&files, "DQ_005c");
    assert_eq!(get(&d, "missing_count").as_deref(), Some("2"));
    assert_eq!(get(&d, "stop_count").as_deref(), Some("3"));
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "example_0_stop_name").as_deref(), Some("Stop2"));
    assert_eq!(get(&d, "example_0_location_type").as_deref(), Some("0"));
    assert_eq!(get(&d, "example_0_parent_station").as_deref(), Some("S1"));
    assert_eq!(get(&d, "example_1_stop_id").as_deref(), Some("S3"));
    assert_eq!(get(&d, "example_1_parent_station"), None);

    // DQ_010: agency 2 has no route; routes point at agency 1.
    static TWO_AGENCIES: &[u8] = b"agency_id,agency_name,agency_url,agency_timezone\n\
          1,Test,http://test.example,UTC\n2,Spare,http://spare.example,UTC\n";
    let mut files = base_files();
    files[0] = ("agency.txt", TWO_AGENCIES);
    let d = details(&files, "DQ_010");
    assert_eq!(get(&d, "agency_name").as_deref(), Some("Spare"));
    assert_eq!(
        get(&d, "agency_url").as_deref(),
        Some("http://spare.example")
    );
    assert_eq!(get(&d, "route_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "used_0_agency_id").as_deref(), Some("1"));
    assert_eq!(get(&d, "used_0_routes").as_deref(), Some("1"));

    // DQ_011: the feed has one stop.
    static ONE_STOP: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\n";
    let mut files = base_files();
    files[1] = ("stops.txt", ONE_STOP);
    let d = details(&files, "DQ_011");
    assert_eq!(get(&d, "stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "stop_name").as_deref(), Some("Stop1"));
    assert_eq!(get(&d, "stop_lat").as_deref(), Some("41"));
    assert_eq!(get(&d, "stop_lon").as_deref(), Some("29"));
}

#[test]
fn data_quality_findings_012_to_022_carry_planner_context() {
    // DQ_012 lists the agencies, DQ_013 the trips, DQ_016 one raw sample per column, DQ_017 the
    // stops near (0, 0), DQ_018/019 a stop_headsign row's trip and stop, DQ_020 the routes without
    // headsigns, DQ_021 each repeated key's lines, DQ_022 the shared name and its stops.
    // Counts are unchanged.
    let run_ok = |files: &[(&str, &[u8])]| match run(files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let details = |files: &[(&str, &[u8])], rule: &str| {
        let vr = run_ok(files);
        let hits: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == rule).collect();
        assert_eq!(hits.len(), 1, "{rule} tek bulgu");
        hits[0]
            .details
            .clone()
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    // DQ_013 and DQ_020: the base feed has one trip without a headsign.
    let d = details(&base_files(), "DQ_013");
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "example_0_trip_id").as_deref(), Some("T1"));
    let d = details(&base_files(), "DQ_020");
    assert_eq!(get(&d, "missing_trips").as_deref(), Some("1"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "route_0_route_id").as_deref(), Some("R1"));
    assert_eq!(get(&d, "route_0_missing").as_deref(), Some("1"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T1"));

    // DQ_012: six agencies, no route names one.
    static SIX_AGENCIES: &[u8] = b"agency_id,agency_name,agency_url,agency_timezone\n\
          A1,Bir,http://a.example,UTC\nA2,Iki,http://a.example,UTC\nA3,Uc,http://a.example,UTC\n\
          A4,Dort,http://a.example,UTC\nA5,Bes,http://a.example,UTC\nA6,Alti,http://a.example,UTC\n";
    static NO_AGENCY_ROUTES: &[u8] = b"route_id,route_short_name,route_type\nR1,101,3\n";
    let mut files = base_files();
    files[0] = ("agency.txt", SIX_AGENCIES);
    files[2] = ("routes.txt", NO_AGENCY_ROUTES);
    let d = details(&files, "DQ_012");
    assert_eq!(get(&d, "agency_count").as_deref(), Some("6"));
    assert_eq!(get(&d, "route_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "example_0_agency_id").as_deref(), Some("A1"));
    assert_eq!(get(&d, "example_5_agency_name").as_deref(), Some("Alti"));

    // DQ_016: a stop name with a leading space.
    static SPACED: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon\nS1, Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\n";
    let mut files = base_files();
    files[1] = ("stops.txt", SPACED);
    let d = details(&files, "DQ_016");
    assert_eq!(get(&d, "sample_0_field").as_deref(), Some("stop_name"));
    assert_eq!(get(&d, "sample_0_value").as_deref(), Some(" Stop1"));

    // DQ_017: one stop near (0, 0).
    static ZERO: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\nS2,Stop2,0.1,0.2\n";
    let mut files = base_files();
    files[1] = ("stops.txt", ZERO);
    let d = details(&files, "DQ_017");
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "example_0_stop_name").as_deref(), Some("Stop2"));
    assert_eq!(get(&d, "example_0_stop_lat").as_deref(), Some("0.1"));
    assert_eq!(get(&d, "example_0_stop_lon").as_deref(), Some("0.2"));

    // DQ_018 / DQ_019: a stop_headsign row names its trip and stop.
    static HEADSIGNS: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n\
          T1,08:00:00,08:00:00,S1,1,MERKEZ ISTASYON\nT1,08:10:00,08:10:00,S2,2,liman meydani\n";
    let mut files = base_files();
    files[4] = ("stop_times.txt", HEADSIGNS);
    let vr = run_ok(&files);
    for (rule, stop, seq) in [("DQ_018", "S1", "1"), ("DQ_019", "S2", "2")] {
        let n = vr
            .notices
            .iter()
            .find(|n| n.rule_id == rule && n.field.as_deref() == Some("stop_headsign"))
            .unwrap_or_else(|| panic!("{rule} stop_headsign bulgusu bekleniyor"));
        let d = n.details.clone().expect("ayrıntı bekleniyor");
        assert_eq!(get(&d, "trip_id").as_deref(), Some("T1"), "{rule}");
        assert_eq!(get(&d, "stop_id").as_deref(), Some(stop), "{rule}");
        assert_eq!(get(&d, "stop_sequence").as_deref(), Some(seq), "{rule}");
    }

    // DQ_021: S1 written on lines 2 and 3.
    static DUP_STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,Stop1,41.0,29.0\nS1,Stop1b,41.0,29.0\nS2,Stop2,41.1,29.1\n";
    let mut files = base_files();
    files[1] = ("stops.txt", DUP_STOPS);
    let d = details(&files, "DQ_021");
    assert_eq!(get(&d, "example_0_key").as_deref(), Some("S1"));
    assert_eq!(get(&d, "example_0_lines").as_deref(), Some("2, 3"));

    // DQ_022: five stops share one name.
    static SAME_NAME: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,Durak,41.0,29.0\nS2,Durak,41.1,29.1\nS3,Durak,41.2,29.2\nS4,Durak,41.3,29.3\n\
          S5,Durak,41.4,29.4\n";
    let mut files = base_files();
    files[1] = ("stops.txt", SAME_NAME);
    let d = details(&files, "DQ_022");
    assert_eq!(get(&d, "common_name").as_deref(), Some("Durak"));
    assert_eq!(get(&d, "common_count").as_deref(), Some("5"));
    assert_eq!(get(&d, "named_count").as_deref(), Some("5"));
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "example_4_stop_id").as_deref(), Some("S5"));
}

#[test]
fn calendar_findings_001_to_013_name_the_trips_and_routes_on_their_calendars() {
    // CAL_001–013 planner context: the trips and routes running on the calendar(s) a finding is
    // about, most trips first, with one example trip per route for the map. Plus each rule's own
    // context (CAL_001 first line, CAL_008 days left and full calendar list, CAL_010 active days).
    // Counts are unchanged.
    static CAL_STOPS: &[u8] =
        b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\n";
    static CAL_ROUTES: &[u8] =
        b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR2,1,202,3\nR3,1,303,3\n";
    static CAL_TRIPS: &[u8] = b"route_id,service_id,trip_id\n\
          R1,EXP,T1\nR1,EXP,T2\nR2,EXP,T3\nR2,LIVE,T4\nR2,SOON,T5\nR3,SHORT,T6\n";
    static CAL_STOP_TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n\
          T2,09:00:00,09:00:00,S1,1\nT2,09:10:00,09:10:00,S2,2\n\
          T3,10:00:00,10:00:00,S1,1\nT3,10:10:00,10:10:00,S2,2\n\
          T4,11:00:00,11:00:00,S1,1\nT4,11:10:00,11:10:00,S2,2\n\
          T5,12:00:00,12:00:00,S1,1\nT5,12:10:00,12:10:00,S2,2\n\
          T6,13:00:00,13:00:00,S1,1\nT6,13:10:00,13:10:00,S2,2\n";
    static CAL_CALENDAR: &[u8] =
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          LIVE,1,1,1,1,1,1,1,20250101,20271231\n\
          EXP,1,1,1,1,1,1,1,20250101,20250301\n\
          SOON,1,1,1,1,1,1,1,20250101,20260520\n\
          SHORT,1,1,1,1,1,1,1,20260601,20260603\n\
          UNUSED,1,1,1,1,1,1,1,20250101,20271231\n\
          LIVE,1,1,1,1,1,1,1,20250101,20271231\n";
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", CAL_STOPS),
        ("routes.txt", CAL_ROUTES),
        ("trips.txt", CAL_TRIPS),
        ("stop_times.txt", CAL_STOP_TIMES),
        ("calendar.txt", CAL_CALENDAR),
    ];
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let details = |rule: &str| {
        let hits: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == rule).collect();
        assert_eq!(hits.len(), 1, "{rule} tek bulgu");
        hits[0]
            .details
            .clone()
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    // CAL_013: the expired calendar runs two R1 trips and one R2 trip.
    let d = details("CAL_013");
    assert_eq!(get(&d, "services").as_deref(), Some("EXP"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("3"));
    assert_eq!(get(&d, "route_count").as_deref(), Some("2"));
    assert_eq!(get(&d, "route_0_route_id").as_deref(), Some("R1"));
    assert_eq!(get(&d, "route_0_trips").as_deref(), Some("2"));
    assert_eq!(get(&d, "route_0_example_trip_id").as_deref(), Some("T1"));
    assert_eq!(get(&d, "route_1_route_id").as_deref(), Some("R2"));
    assert_eq!(get(&d, "route_1_example_trip_id").as_deref(), Some("T3"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T1"));

    // CAL_008: ends in five days; the summary keeps every calendar and the days left.
    let d = details("CAL_008");
    assert_eq!(get(&d, "services").as_deref(), Some("SOON"));
    assert_eq!(get(&d, "days_left").as_deref(), Some("5"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "route_0_route_id").as_deref(), Some("R2"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T5"));

    // CAL_001: the repeated calendar's first line and its trip.
    let d = details("CAL_001");
    assert_eq!(get(&d, "first_line").as_deref(), Some("2"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T4"));

    // CAL_010: three active days and their range.
    let d = details("CAL_010");
    assert_eq!(get(&d, "active_days").as_deref(), Some("3"));
    assert_eq!(get(&d, "first_active").as_deref(), Some("20260601"));
    assert_eq!(get(&d, "last_active").as_deref(), Some("20260603"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T6"));

    // CAL_011: an unused calendar has no trips.
    let d = details("CAL_011");
    assert_eq!(get(&d, "trip_count").as_deref(), Some("0"));
    assert_eq!(get(&d, "route_count").as_deref(), Some("0"));
    assert_eq!(get(&d, "example_trip_id"), None);
}

#[test]
fn all_expired_calendars_name_the_latest_end_date_and_every_trip() {
    // CAL_009: every calendar has ended; the planner context names the latest end date and the
    // trips on all calendars. Counts are unchanged.
    static OLD_CALENDAR: &[u8] =
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,0,0,20240101,20250301\n";
    let mut files = base_files();
    files[5] = ("calendar.txt", OLD_CALENDAR);
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let hits: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "CAL_009")
        .collect();
    assert_eq!(hits.len(), 1, "CAL_009 tek bulgu");
    let d = hits[0]
        .details
        .clone()
        .expect("CAL_009 ayrıntısı bekleniyor");
    let get = |key: &str| d.get(key).map(|v| v.to_string());
    assert_eq!(get("last_end_date").as_deref(), Some("20250301"));
    assert_eq!(get("trip_count").as_deref(), Some("1"));
    assert_eq!(get("example_trip_id").as_deref(), Some("T1"));
}

#[test]
fn calendar_findings_014_to_025_carry_planner_context() {
    // CAL_015 the first service date and days until it, CAL_016 the calendars running that far,
    // CAL_020 the validity window, CAL_021/024 the next service day; the calendar findings also
    // name their trips and routes. Counts are unchanged.
    let run_ok = |files: &[(&str, &[u8])]| match run(files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let one = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        let hits: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == rule).collect();
        assert_eq!(hits.len(), 1, "{rule} tek bulgu");
        hits[0]
            .details
            .clone()
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    // The whole feed starts on 1 June 2026, 17 days after today.
    static FUTURE: &[u8] =
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,1,1,20260601,20261231\n";
    let mut files = base_files();
    files[5] = ("calendar.txt", FUTURE);
    let vr = run_ok(&files);
    let d = one(&vr, "CAL_015");
    assert_eq!(get(&d, "first_service_date").as_deref(), Some("20260601"));
    assert_eq!(get(&d, "days_until").as_deref(), Some("17"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
    let d = one(&vr, "CAL_017");
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T1"));

    // A calendar running into 2029 and a dataset window of nine years.
    static FAR: &[u8] =
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,1,1,20250101,20290101\n";
    static LONG_INFO: &[u8] =
        b"feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date\n\
          Test,http://test.example,en,20200101,20290101\n";
    let mut files = base_files();
    files[5] = ("calendar.txt", FAR);
    files.push(("feed_info.txt", LONG_INFO));
    let vr = run_ok(&files);
    let d = one(&vr, "CAL_016");
    assert_eq!(get(&d, "services").as_deref(), Some("SVC1"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
    let d = one(&vr, "CAL_020");
    assert_eq!(get(&d, "feed_start_date").as_deref(), Some("20200101"));
    assert_eq!(get(&d, "feed_end_date").as_deref(), Some("20290101"));
    assert_eq!(get(&d, "span_days").as_deref(), Some("3288"));
    assert_eq!(get(&d, "service_first").as_deref(), Some("20250101"));
    assert_eq!(get(&d, "service_last").as_deref(), Some("20290101"));
    assert_eq!(get(&d, "service_last_calendar").as_deref(), Some("SVC1"));
    assert_eq!(get(&d, "trip_count"), None);

    // A calendar covering today with no service until 1 July.
    static DATES_ONLY: &[u8] =
        b"service_id,date,exception_type\nSVC1,20260501,1\nSVC1,20260701,1\n";
    let mut files = base_files();
    files.remove(5);
    files.push(("calendar_dates.txt", DATES_ONLY));
    let vr = run_ok(&files);
    let d = one(&vr, "CAL_021");
    assert_eq!(get(&d, "window_days").as_deref(), Some("7"));
    assert_eq!(get(&d, "next_active").as_deref(), Some("20260701"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T1"));
    let d = one(&vr, "CAL_024");
    assert_eq!(get(&d, "next_active").as_deref(), Some("20260701"));
    assert_eq!(get(&d, "route_0_route_id").as_deref(), Some("R1"));
}

#[test]
fn operational_findings_carry_planner_context() {
    // OPR_001/003 the trips around the gap, OPR_004 the route's calendars, OPR_009 the night trips,
    // OPR_010 the yes/no trips, OPR_014 the longest transfers, OPR_025 the shortest trips.
    // Counts are unchanged.
    let run_ok = |files: &[(&str, &[u8])]| match run(files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let one = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        let hits: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == rule).collect();
        assert_eq!(hits.len(), 1, "{rule} tek bulgu");
        hits[0]
            .details
            .clone()
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static OPR_TRIPS: &[u8] = b"route_id,service_id,trip_id,direction_id,wheelchair_accessible\n\
          R1,WK,T1,0,1\nR1,WK,T2,0,2\nR1,WK,T3,0,\nR1,WK,T4,0,\nR1,WK,T5,0,\nR1,WK,T6,0,\n";
    static OPR_STOP_TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,06:00:00,06:00:00,S1,1\nT1,06:10:00,06:10:00,S2,2\n\
          T2,06:01:00,06:01:00,S1,1\nT2,06:11:00,06:11:00,S2,2\n\
          T3,06:30:00,06:30:00,S1,1\nT3,06:40:00,06:40:00,S2,2\n\
          T4,12:00:00,12:00:00,S1,1\nT4,12:10:00,12:10:00,S2,2\n\
          T5,12:30:00,12:30:00,S1,1\nT5,12:40:00,12:40:00,S2,2\n\
          T6,23:30:00,23:30:00,S1,1\nT6,23:40:00,23:40:00,S2,2\n";
    static OPR_CALENDAR: &[u8] =
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          WK,1,1,1,1,1,0,0,20250101,20271231\n";
    static OPR_TRANSFERS: &[u8] = b"from_stop_id,to_stop_id,transfer_type,min_transfer_time\n\
          S1,S2,2,900\nS2,S1,2,1200\n";
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", ROUTES),
        ("trips.txt", OPR_TRIPS),
        ("stop_times.txt", OPR_STOP_TIMES),
        ("calendar.txt", OPR_CALENDAR),
        ("transfers.txt", OPR_TRANSFERS),
    ];
    let vr = run_ok(&files);

    // OPR_001: the largest gap is 12:30 → 23:30, between T5 and T6.
    let d = one(&vr, "OPR_001");
    assert_eq!(get(&d, "gap_from").as_deref(), Some("12:30"));
    assert_eq!(get(&d, "gap_to").as_deref(), Some("23:30"));
    assert_eq!(get(&d, "trip_before").as_deref(), Some("T5"));
    assert_eq!(get(&d, "trip_after").as_deref(), Some("T6"));
    assert_eq!(get(&d, "departures").as_deref(), Some("6"));
    assert_eq!(get(&d, "direction_id").as_deref(), Some("0"));
    // OPR_003: T1 and T2 leave S1 a minute apart.
    let d = one(&vr, "OPR_003");
    assert_eq!(get(&d, "gap_from").as_deref(), Some("06:00"));
    assert_eq!(get(&d, "trip_before").as_deref(), Some("T1"));
    assert_eq!(get(&d, "trip_after").as_deref(), Some("T2"));
    assert_eq!(get(&d, "stop_id").as_deref(), Some("S1"));
    // OPR_004: weekday-only calendar; OPR_009: the 23:30 night trip.
    let d = one(&vr, "OPR_004");
    assert_eq!(get(&d, "services").as_deref(), Some("WK"));
    let d = one(&vr, "OPR_009");
    assert_eq!(get(&d, "night_trips").as_deref(), Some("1"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T6"));
    // OPR_010: one accessible and one not.
    let d = one(&vr, "OPR_010");
    assert_eq!(get(&d, "yes_trips").as_deref(), Some("1"));
    assert_eq!(get(&d, "yes_trip_id").as_deref(), Some("T1"));
    assert_eq!(get(&d, "no_trip_id").as_deref(), Some("T2"));
    // OPR_014: the 20-minute transfer first.
    let d = one(&vr, "OPR_014");
    assert_eq!(get(&d, "transfer_count").as_deref(), Some("2"));
    assert_eq!(get(&d, "example_0_from_stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "example_0_seconds").as_deref(), Some("1200"));

    // OPR_025: five trips of 30 seconds.
    static SHORT_TRIPS: &[u8] =
        b"route_id,service_id,trip_id\nR1,SVC1,A1\nR1,SVC1,A2\nR1,SVC1,A3\nR1,SVC1,A4\nR1,SVC1,A5\n";
    static SHORT_TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          A1,08:00:00,08:00:00,S1,1\nA1,08:00:30,08:00:30,S2,2\n\
          A2,09:00:00,09:00:00,S1,1\nA2,09:00:20,09:00:20,S2,2\n\
          A3,10:00:00,10:00:00,S1,1\nA3,10:00:30,10:00:30,S2,2\n\
          A4,11:00:00,11:00:00,S1,1\nA4,11:00:30,11:00:30,S2,2\n\
          A5,12:00:00,12:00:00,S1,1\nA5,12:00:30,12:00:30,S2,2\n";
    let mut files = base_files();
    files[3] = ("trips.txt", SHORT_TRIPS);
    files[4] = ("stop_times.txt", SHORT_TIMES);
    let vr = run_ok(&files);
    let d = one(&vr, "OPR_025");
    assert_eq!(get(&d, "trip_count").as_deref(), Some("5"));
    assert_eq!(get(&d, "example_0_trip_id").as_deref(), Some("A2"));
    assert_eq!(get(&d, "example_0_seconds").as_deref(), Some("20"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("A2"));
}

#[test]
fn trip_findings_carry_planner_context() {
    // TRP_001 the first line of a repeated code and the row of a code-less trip, TRP_005 the
    // invalid values, TRP_012 the trips without a direction, TRP_013 the one trip, TRP_014 the
    // trip number, TRP_015 the block examples. Counts are unchanged.
    let run_ok = |files: &[(&str, &[u8])]| match run(files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str, entity: Option<&str>| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule && n.entity_id.as_deref() == entity)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} {entity:?} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static TRIPS: &[u8] =
        b"route_id,service_id,trip_id,direction_id,trip_headsign,trip_short_name,block_id\n\
          R1,SVC1,T1,0,Merkez,,B1\nR1,SVC1,T2,1,Liman,ABCDEFGHIJKLMNOPQRSTUVWXYZ,B2\n\
          R1,SVC1,T3,,Merkez,,B3\nR1,SVC1,T4,7,Merkez,,\nR1,SVC1,T1,0,Merkez,,\nR1,SVC1,,0,Park,,\n\
          R2,SVC1,T6,0,Park,,\n";
    static ROUTES2: &[u8] =
        b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR2,1,202,3\n";
    static TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n\
          T2,09:00:00,09:00:00,S2,1\nT2,09:10:00,09:10:00,S1,2\n\
          T3,10:00:00,10:00:00,S1,1\nT3,10:10:00,10:10:00,S2,2\n\
          T4,11:00:00,11:00:00,S1,1\nT4,11:10:00,11:10:00,S2,2\n\
          T6,12:00:00,12:00:00,S1,1\nT6,12:10:00,12:10:00,S2,2\n";
    let mut files = base_files();
    files[2] = ("routes.txt", ROUTES2);
    files[3] = ("trips.txt", TRIPS);
    files[4] = ("stop_times.txt", TIMES);
    let vr = run_ok(&files);

    let d = find(&vr, "TRP_001", Some("T1"));
    assert_eq!(get(&d, "first_line").as_deref(), Some("2"));
    let d = find(&vr, "TRP_001", None);
    assert_eq!(get(&d, "route_id").as_deref(), Some("R1"));
    assert_eq!(get(&d, "trip_headsign").as_deref(), Some("Park"));
    let d = find(&vr, "TRP_005", None);
    assert_eq!(get(&d, "example_values").as_deref(), Some("7"));
    let d = find(&vr, "TRP_012", Some("R1"));
    assert_eq!(get(&d, "example_trips").as_deref(), Some("T3"));
    let d = find(&vr, "TRP_013", Some("R2"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T6"));
    let d = find(&vr, "TRP_014", Some("T2"));
    assert_eq!(
        get(&d, "trip_short_name").as_deref(),
        Some("ABCDEFGHIJKLMNOPQRSTUVWXYZ")
    );
    let d = find(&vr, "TRP_015", None);
    assert_eq!(get(&d, "trips_with_block").as_deref(), Some("3"));
    assert_eq!(get(&d, "example_0_block").as_deref(), Some("B1"));
    assert_eq!(get(&d, "example_0_trip_id").as_deref(), Some("T1"));
}

#[test]
fn remaining_trip_findings_carry_planner_context() {
    // TRP_017 the frequency window, TRP_020 the intermediate stop and the last stop, TRP_021/028
    // counts and example trips, TRP_022 the other trip and both time ranges, TRP_023 the next
    // service day, TRP_031/035 the row's trip. Counts are unchanged.
    let run_ok = |files: &[(&str, &[u8])]| match run(files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static STOPS3: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\nS3,Stop3,41.2,29.2\n";
    static TRIPS: &[u8] =
        b"route_id,service_id,trip_id,trip_headsign,block_id,wheelchair_accessible,bikes_allowed\n\
          R1,SVC1,T1,Stop2,B1,1,1\nR1,SVC1,T2,Stop3,B1,,\nR1,SVC1,F1,Stop3,,1,\n\
          ,SVC1,T8,Stop3,,1,\nR1,,T9,Stop3,,1,\n";
    static TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT1,08:20:00,08:20:00,S3,3\n\
          T2,08:15:00,08:15:00,S1,1\nT2,08:30:00,08:30:00,S3,2\n";
    static FREQ: &[u8] = b"trip_id,start_time,end_time,headway_secs\nF1,06:00:00,09:00:00,600\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS3);
    files[3] = ("trips.txt", TRIPS);
    files[4] = ("stop_times.txt", TIMES);
    files.push(("frequencies.txt", FREQ));
    let vr = run_ok(&files);

    let d = find(&vr, "TRP_017");
    assert_eq!(get(&d, "start_time").as_deref(), Some("06:00"));
    assert_eq!(get(&d, "end_time").as_deref(), Some("09:00"));
    assert_eq!(get(&d, "headway_secs").as_deref(), Some("600"));
    let d = find(&vr, "TRP_020");
    assert_eq!(get(&d, "stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "stop_sequence").as_deref(), Some("2"));
    assert_eq!(get(&d, "last_stop_id").as_deref(), Some("S3"));
    let d = find(&vr, "TRP_021");
    assert_eq!(get(&d, "missing_trips").as_deref(), Some("4"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("5"));
    let d = find(&vr, "TRP_022");
    assert_eq!(get(&d, "block_id").as_deref(), Some("B1"));
    assert_eq!(get(&d, "start").as_deref(), Some("08:00"));
    assert_eq!(get(&d, "other_end").as_deref(), Some("08:30"));
    let d = find(&vr, "TRP_028");
    assert_eq!(get(&d, "missing_trips").as_deref(), Some("1"));
    assert_eq!(get(&d, "example_trips").as_deref(), Some("T2"));
    let d = find(&vr, "TRP_031");
    assert_eq!(get(&d, "trip_id").as_deref(), Some("T8"));
    let d = find(&vr, "TRP_035");
    assert_eq!(get(&d, "trip_id").as_deref(), Some("T9"));
    assert_eq!(get(&d, "route_id").as_deref(), Some("R1"));

    // TRP_023: no service in the next 7 days, the next day is 1 June.
    static LATER: &[u8] =
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,1,1,20260601,20261231\n";
    let mut files = base_files();
    files[5] = ("calendar.txt", LATER);
    let vr = run_ok(&files);
    let d = find(&vr, "TRP_023");
    assert_eq!(get(&d, "next_active").as_deref(), Some("20260601"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
}

#[test]
fn analytics_findings_carry_planner_context() {
    // VAT_001 the shared stops and the stops only one route serves, VAT_002/007 the nearby stop
    // a transfer could link, VAT_003 the duration against the same path's other trips, VAT_005
    // each detached cluster with its route, trip and the nearest main-network stop, VAT_006 the
    // next busiest routes, VAT_008 the routes drawn with the shape. Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    // A1..A7 on a line; B, C branches from A1; N1 50 m from A1 (route R5); Z far away (R6).
    let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
    for i in 1..=7 {
        stops += &format!("A{i},A{i},{:.3},29.0\n", 41.0 + 0.01 * i as f64);
    }
    stops += "B1,B1,41.0,29.02\nB2,B2,41.0,29.04\nC1,C1,40.99,29.0\nC2,C2,40.98,29.0\n\
              N1,N1,41.0104,29.0\nD1,D1,41.01,28.98\nD2,D2,41.01,28.96\n\
              Z1,Z1,42.0,30.0\nZ2,Z2,42.01,30.0\n";
    let routes = "route_id,agency_id,route_short_name,route_type\n\
                  R1,1,1,3\nR2,1,2,3\nR3,1,3,3\nR4,1,4,3\nR5,1,5,3\nR6,1,6,3\n";
    let mut trips = String::from("route_id,service_id,trip_id,shape_id\n");
    let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    let hms = |s: u32| format!("{:02}:{:02}:00", s / 3600, (s % 3600) / 60);
    let mut add = |trip: &str, route: &str, shape: &str, stops: &[&str], dep: u32, step: u32| {
        trips += &format!("{route},SVC1,{trip},{shape}\n");
        for (i, s) in stops.iter().enumerate() {
            let t = hms(dep + step * i as u32);
            times += &format!("{trip},{t},{t},{s},{}\n", i + 1);
        }
    };
    let line: Vec<String> = (1..=6).map(|i| format!("A{i}")).collect();
    let line: Vec<&str> = line.iter().map(String::as_str).collect();
    // R1: 50 trips of 10 minutes every 6 minutes from 10:00; R1-07 takes 40 minutes.
    for k in 0..50u32 {
        let step = if k == 7 { 480 } else { 120 };
        add(
            &format!("R1-{k:02}"),
            "R1",
            "",
            &line,
            36000 + k * 360,
            step,
        );
    }
    let mut line7 = line.clone();
    line7.push("A7");
    add("R2-1", "R2", "", &line7, 36000, 120);
    // The same trip as R1-00: only then are two similar routes a likely duplicate (VAT_001).
    add("R2-2", "R2", "", &line, 36000, 120);
    add("R3-1", "R3", "SH1", &["A1", "B1", "B2"], 36000, 120);
    add("R4-1", "R4", "SH1", &["A1", "C1", "C2"], 36000, 120);
    add("R5-1", "R5", "SH1", &["N1", "D1", "D2"], 36000, 120);
    add("R6-1", "R6", "", &["Z1", "Z2"], 36000, 120);
    let shapes =
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nSH1,41.0,29.0,1\nSH1,41.0,29.04,2\n";
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", stops.as_bytes()),
        ("routes.txt", routes.as_bytes()),
        ("trips.txt", trips.as_bytes()),
        ("stop_times.txt", times.as_bytes()),
        ("calendar.txt", CALENDAR),
        ("shapes.txt", shapes.as_bytes()),
    ];
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "VAT_001");
    assert_eq!(get(&d, "shared_stops").as_deref(), Some("6"));
    assert_eq!(get(&d, "stops_a").as_deref(), Some("6"));
    assert_eq!(get(&d, "only_b").as_deref(), Some("A7"));
    assert_eq!(get(&d, "only_a"), None);
    assert_eq!(get(&d, "identical_trips").as_deref(), Some("1"));
    for rule in ["VAT_002", "VAT_007"] {
        let d = find(&vr, rule);
        assert_eq!(get(&d, "nearby_stop_id").as_deref(), Some("N1"), "{rule}");
        assert_eq!(get(&d, "nearby_routes").as_deref(), Some("R5"), "{rule}");
        let m: f64 = get(&d, "nearby_distance_m").unwrap().parse().unwrap();
        assert!((40.0..60.0).contains(&m), "{rule}: {m}");
    }
    let d = find(&vr, "VAT_003");
    assert_eq!(get(&d, "duration_min").as_deref(), Some("40"));
    assert_eq!(get(&d, "expected_min").as_deref(), Some("10"));
    assert_eq!(get(&d, "departure").as_deref(), Some("10:42:00"));
    assert_eq!(get(&d, "pattern_trips").as_deref(), Some("50"));
    assert_eq!(get(&d, "example_0_minutes").as_deref(), Some("10"));
    assert!(get(&d, "example_4_trip_id").is_some());
    let d = find(&vr, "VAT_005");
    assert_eq!(get(&d, "cluster_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "cluster_0_stops").as_deref(), Some("2"));
    assert_eq!(get(&d, "cluster_0_trip_id").as_deref(), Some("R6-1"));
    assert_eq!(get(&d, "cluster_0_routes").as_deref(), Some("R6"));
    assert_eq!(get(&d, "cluster_0_nearest_stop_id").as_deref(), Some("A7"));
    let d = find(&vr, "VAT_006");
    assert_eq!(get(&d, "trips").as_deref(), Some("50"));
    assert_eq!(get(&d, "total_trips").as_deref(), Some("56"));
    assert_eq!(get(&d, "other_0_trips").as_deref(), Some("2"));
    assert_eq!(get(&d, "other_0_route_id").as_deref(), Some("R2"));
    let d = find(&vr, "VAT_008");
    assert_eq!(get(&d, "routes").as_deref(), Some("R3,R4,R5"));
    assert_eq!(get(&d, "total_routes").as_deref(), Some("6"));
}

#[test]
fn stop_findings_carry_planner_context() {
    // STP_001 both rows' names and positions, STP_002 the code-less row, STP_009 the nearest
    // station, STP_010 the stop it is attached to, and for stop findings the trips, routes and
    // the stops before and after the stop on an example trip (STP_004/005 per example stop).
    // Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
          S1,First,41.0,29.0,,\nS1,Second,41.5,29.5,,\n,Nameless,41.2,29.2,,\n\
          X3,,41.03,29.0,,\nX6,Six,,29.0,,\nX7,Seven,41.07,,,\nX4,Four,abc,29.0,,\n\
          X5,Five,41.05,xyz,,\nX8,Eight,41.08,29.0,9,\nX9,Nine,41.09,29.0,,PX\n\
          ST,Station,41.091,29.0,1,\nS2,Two,41.1,29.0,,\nX10,Ten,41.11,29.0,,S2\n";
    static TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:01:00,08:01:00,X3,2\nT1,08:02:00,08:02:00,X6,3\n\
          T1,08:03:00,08:03:00,X7,4\nT1,08:04:00,08:04:00,X4,5\nT1,08:05:00,08:05:00,X5,6\n\
          T1,08:06:00,08:06:00,X8,7\nT1,08:07:00,08:07:00,X9,8\nT1,08:08:00,08:08:00,X10,9\n\
          T1,08:09:00,08:09:00,S2,10\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files[4] = ("stop_times.txt", TIMES);
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "STP_001");
    assert_eq!(get(&d, "first_name").as_deref(), Some("First"));
    assert_eq!(get(&d, "name").as_deref(), Some("Second"));
    assert_eq!(get(&d, "lat").as_deref(), Some("41.5"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "next_stop_id").as_deref(), Some("X3"));
    let d = find(&vr, "STP_002");
    assert_eq!(get(&d, "stop_name").as_deref(), Some("Nameless"));
    assert_eq!(get(&d, "stop_lat").as_deref(), Some("41.2"));
    for (rule, prev, next) in [
        ("STP_003", "S1", "X6"),
        ("STP_006", "X3", "X7"),
        ("STP_007", "X6", "X4"),
        ("STP_008", "X5", "X9"),
    ] {
        let d = find(&vr, rule);
        assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T1"), "{rule}");
        assert_eq!(get(&d, "prev_stop_id").as_deref(), Some(prev), "{rule}");
        assert_eq!(get(&d, "next_stop_id").as_deref(), Some(next), "{rule}");
        assert_eq!(get(&d, "routes").as_deref(), Some("R1"), "{rule}");
    }
    let d = find(&vr, "STP_004");
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("X4"));
    assert_eq!(get(&d, "example_0_prev_stop_id").as_deref(), Some("X7"));
    assert_eq!(get(&d, "example_0_next_stop_id").as_deref(), Some("X5"));
    let d = find(&vr, "STP_005");
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("X5"));
    assert_eq!(get(&d, "example_0_stop_sequence").as_deref(), Some("6"));
    let d = find(&vr, "STP_009");
    assert_eq!(get(&d, "nearest_station_id").as_deref(), Some("ST"));
    assert_eq!(get(&d, "prev_stop_id").as_deref(), Some("X8"));
    let m: f64 = get(&d, "nearest_station_m").unwrap().parse().unwrap();
    assert!((100.0..120.0).contains(&m), "{m}");
    let d = find(&vr, "STP_010");
    assert_eq!(get(&d, "parent_station").as_deref(), Some("S2"));
    assert_eq!(get(&d, "next_stop_id").as_deref(), Some("S2"));
}

#[test]
fn more_stop_findings_carry_planner_context() {
    // STP_011 the record's type and the nearest station, STP_012 the station's platforms, STP_013
    // and STP_019 the trips using the stop, STP_014 the feed's timezone, STP_015 the defined
    // levels, STP_016/017 the other stop (with its own trips), STP_020 the used stop nearby.
    // Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station,wheelchair_boarding,stop_timezone,level_id\n\
          ST,Gar,41.0,29.0,1,,,,\nP1,Gar Peron 1,41.0001,29.0,0,ST,,,\nE1,Gar Giris,41.0003,29.0003,2,,,,\n\
          S1,Okul,41.01,29.0,,,5,Europe/Istambul,L9\nS2,Okul B,41.01,29.0,,,,,\nS3,Park,41.0201,29.0,,,,,\n\
          S4,Parkx,41.02013,29.0,,,,,\nU1,Eski Durak,41.0301,29.0,,,,,\nS5,Liman,41.03,29.0,,,,,\n";
    static LEVELS: &[u8] = b"level_id,level_index,level_name\nL0,0,Zemin\nL1,1,Ust\n";
    static TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,ST,1\nT1,08:05:00,08:05:00,S1,2\nT1,08:10:00,08:10:00,S3,3\n\
          T1,08:15:00,08:15:00,S5,4\nT1,08:20:00,08:20:00,S2,5\nT1,08:25:00,08:25:00,S4,6\n";
    static AGENCY_TZ: &[u8] =
        b"agency_id,agency_name,agency_url,agency_timezone\n1,Test,http://test.example,Europe/Istanbul\n";
    let mut files = base_files();
    files[0] = ("agency.txt", AGENCY_TZ);
    files[1] = ("stops.txt", STOPS);
    files[4] = ("stop_times.txt", TIMES);
    files.push(("levels.txt", LEVELS));
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "STP_011");
    assert_eq!(get(&d, "location_type").as_deref(), Some("2"));
    assert_eq!(get(&d, "nearest_station_id").as_deref(), Some("ST"));
    let d = find(&vr, "STP_012");
    assert_eq!(get(&d, "platforms").as_deref(), Some("P1"));
    assert_eq!(get(&d, "next_stop_id").as_deref(), Some("S1"));
    let d = find(&vr, "STP_013");
    assert_eq!(get(&d, "prev_stop_id").as_deref(), Some("ST"));
    let d = find(&vr, "STP_014");
    assert_eq!(
        get(&d, "agency_timezone").as_deref(),
        Some("Europe/Istanbul")
    );
    let d = find(&vr, "STP_015");
    assert_eq!(get(&d, "known_levels").as_deref(), Some("L0=Zemin|L1=Ust"));
    let d = find(&vr, "STP_016");
    assert_eq!(get(&d, "other_stop_id").as_deref(), Some("S2"));
    assert_eq!(get(&d, "other_prev_stop_id").as_deref(), Some("S5"));
    let d = find(&vr, "STP_017");
    assert_eq!(get(&d, "other_stop_id").as_deref(), Some("S4"));
    let m: f64 = get(&d, "distance_m").unwrap().parse().unwrap();
    assert!((1.0..5.0).contains(&m), "{m}");
    let d = vr
        .notices
        .iter()
        .find(|n| n.rule_id == "STP_020" && n.entity_id.as_deref() == Some("U1"))
        .and_then(|n| n.details.clone())
        .expect("STP_020 for U1");
    assert_eq!(get(&d, "nearest_used_stop_id").as_deref(), Some("S5"));
    assert_eq!(get(&d, "nearest_trip_count").as_deref(), Some("1"));
}

#[test]
fn station_and_value_stop_findings_carry_planner_context() {
    // STP_021 the record a boarding area is attached to, STP_028 the code, STP_029 a station
    // nearer than the parent, STP_030 the stops without a station around a platform-less station,
    // STP_032 per example platform the nearest station, and the stop context for the value rules.
    // Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static STOPS: &[u8] = b"stop_id,stop_name,stop_desc,stop_lat,stop_lon,location_type,parent_station,stop_code,tts_stop_name,stop_access\n\
          ST,Gar,,41.0,29.0,1,,,,\nST2,Yeni Gar,,41.02,29.0,1,,,,\nEMPTY,Bos Gar,,41.05,29.0,1,,,,\n\
          B1,Bekleme,,41.0001,29.0,4,ST,,,\nS1,Okul,Okul,41.0201,29.0,0,ST,0123456789012345678901234567890123456789012345678901,<b>Okul</b>,7\n\
          S2,Park,,41.0502,29.0,,,,,\nN1,Peron,,41.0,29.0002,0,,,,\nN2,Peron 2,,41.0,29.0003,0,,,,\n";
    static PATHWAYS: &[u8] =
        b"pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\nPW1,N1,N2,1,1\n";
    static TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S2,1\nT1,08:05:00,08:05:00,S1,2\nT1,08:10:00,08:10:00,N1,3\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files[4] = ("stop_times.txt", TIMES);
    files.push(("pathways.txt", PATHWAYS));
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "STP_021");
    assert_eq!(get(&d, "parent_station").as_deref(), Some("ST"));
    assert_eq!(get(&d, "parent_location_type").as_deref(), Some("1"));
    let d = find(&vr, "STP_028");
    assert_eq!(get(&d, "stop_code").map(|v| v.len()), Some(52));
    assert_eq!(get(&d, "next_stop_id").as_deref(), Some("N1"));
    for rule in ["STP_023", "STP_024", "STP_031"] {
        let d = find(&vr, rule);
        assert_eq!(get(&d, "prev_stop_id").as_deref(), Some("S2"), "{rule}");
    }
    let d = find(&vr, "STP_029");
    assert_eq!(get(&d, "parent_id").as_deref(), Some("ST"));
    assert_eq!(get(&d, "nearest_station_id").as_deref(), Some("ST2"));
    let d = find(&vr, "STP_030");
    assert_eq!(get(&d, "nearby_stops").as_deref(), Some("S2"));
    let d = find(&vr, "STP_032");
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("N1"));
    assert_eq!(
        get(&d, "example_0_nearest_station_id").as_deref(),
        Some("ST")
    );
}

#[test]
fn remaining_stop_findings_carry_planner_context() {
    // STP_033 the neighbours' fare zones, STP_035 the route sharing the address, STP_036 the
    // station's parent, STP_037 the busiest stops without wheelchair information, STP_039 the
    // stop already carrying the code (with its trips), STP_041 the station, STP_042 the written
    // address per example, STP_043 why the access value is out of place, STP_045 each example
    // stop's nearest station. Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station,zone_id,stop_code,stop_url,wheelchair_boarding,stop_access,platform_code\n\
          ST,Gar,41.0,29.0,1,,,,,,,\nST2,Ust Gar,41.0305,29.0,1,ST,,,,,,\nP1,Peron Bir,41.0001,29.0,0,ST,Z1,,,1,,\n\
          S1,Okul,41.01,29.0,0,,Z1,100,http://r.example/1,,,\nS2,Park,41.02,29.0,0,,,100,not a url,,1,\n\
          S3,Liman,41.03,29.0,0,,Z2,,,,,5\n";
    static ROUTES_URL: &[u8] =
        b"route_id,agency_id,route_short_name,route_type,route_url\nR1,1,101,3,http://r.example/1\n";
    static TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:05:00,08:05:00,S2,2\nT1,08:10:00,08:10:00,S3,3\n\
          T2,09:00:00,09:00:00,S2,1\nT2,09:05:00,09:05:00,S3,2\n";
    static TRIPS2: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files[2] = ("routes.txt", ROUTES_URL);
    files[3] = ("trips.txt", TRIPS2);
    files[4] = ("stop_times.txt", TIMES);
    // A zone-based fare keeps STP_033 in scope.
    static FARES: &[u8] = b"fare_id,price,currency_type,payment_method,transfers
F1,1.50,EUR,0,0
";
    static FARE_RULES: &[u8] = b"fare_id,origin_id,destination_id
F1,Z1,Z2
";
    files.push(("fare_attributes.txt", FARES));
    files.push(("fare_rules.txt", FARE_RULES));
    let config = ValidatorConfig {
        stop_name_best_practices: true,
        ..ValidatorConfig::default()
    };
    let vr = match validate_bytes(&make_zip(&files), &config, TODAY) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = vr
        .notices
        .iter()
        .find(|n| n.rule_id == "STP_033" && n.entity_id.as_deref() == Some("S2"))
        .and_then(|n| n.details.clone())
        .expect("STP_033 for S2");
    assert_eq!(get(&d, "prev_zone").as_deref(), Some("Z1"));
    assert_eq!(get(&d, "next_zone").as_deref(), Some("Z2"));
    let d = find(&vr, "STP_035");
    assert_eq!(get(&d, "route_ids").as_deref(), Some("R1"));
    let d = find(&vr, "STP_036");
    assert_eq!(get(&d, "parent_station").as_deref(), Some("ST"));
    let d = find(&vr, "STP_037");
    assert_eq!(
        get(&d, "example_stops").map(|v| v.starts_with("S2,S3")),
        Some(true)
    );
    assert_eq!(
        get(&d, "example_stop_calls").map(|v| v.starts_with("2,2")),
        Some(true)
    );
    let d = find(&vr, "STP_039");
    assert_eq!(get(&d, "other_stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "other_trip_count").as_deref(), Some("1"));
    let d = find(&vr, "STP_041");
    assert_eq!(get(&d, "parent_station").as_deref(), Some("ST"));
    let d = find(&vr, "STP_042");
    assert_eq!(get(&d, "example_0_url").as_deref(), Some("not a url"));
    let d = find(&vr, "STP_043");
    assert_eq!(get(&d, "location_type").as_deref(), Some("0"));
    let d = find(&vr, "STP_045");
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("S3"));
    assert_eq!(
        get(&d, "example_0_nearest_station_id").as_deref(),
        Some("ST2")
    );
}

#[test]
fn shape_findings_carry_planner_context() {
    // SHP_001–012: the routes drawn with the shape and an example trip; a point row its position
    // and the rows of the shape around it (SHP_001 the shape codes around it, SHP_008 the row that
    // first used the order number); SHP_005 the decreasing point; SHP_006 the one point; SHP_009 the
    // crossing; SHP_010 the repeated point; SHP_012 the far stops' distances. Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,One,41.0,29.0\nS2,Two,41.01,29.0\nS3,Three,41.02,29.5\n";
    static ROUTES4: &[u8] = b"route_id,agency_id,route_short_name,route_type\n\
          R1,1,10,3\nR2,1,20,3\nR3,1,30,3\nR4,1,40,3\n";
    static TRIPS4: &[u8] =
        b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SA\nR2,SVC1,T2,SB\nR3,SVC1,T3,SC\nR4,SVC1,T4,SD\n";
    static TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:05:00,08:05:00,S2,2\nT1,08:10:00,08:10:00,S3,3\n\
          T2,08:00:00,08:00:00,S1,1\nT2,08:05:00,08:05:00,S2,2\n\
          T3,08:00:00,08:00:00,S1,1\nT3,08:05:00,08:05:00,S2,2\n\
          T4,08:00:00,08:00:00,S1,1\nT4,08:05:00,08:05:00,S2,2\n";
    static SHAPES: &[u8] =
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
          SA,41.0,29.0,1,0\nSA,41.01,29.0,2,1000\nSA,41.02,29.0,3,900\n\
          SB,41.0,29.0,1,\nSB,41.02,29.02,2,\nSB,41.02,29.0,3,\nSB,41.0,29.02,4,\nSB,40.99,29.03,5,\n\
          SC,41.0,29.0,1,\nSC,41.0,29.0,2,\nSC,abc,29.0,3,\nSC,41.01,29.0,4,\nSC,41.02,29.0,4,\n\
          SC,41.025,29.0,x,\n,41.03,29.0,7,\nSD,41.0,29.0,1,\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files[2] = ("routes.txt", ROUTES4);
    files[3] = ("trips.txt", TRIPS4);
    files[4] = ("stop_times.txt", TIMES);
    files.push(("shapes.txt", SHAPES));
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "SHP_001");
    assert_eq!(get(&d, "prev_shape_id").as_deref(), Some("SC"));
    assert_eq!(get(&d, "shape_routes").as_deref(), Some("R3"));
    assert_eq!(get(&d, "lat").as_deref(), Some("41.03"));
    let d = find(&vr, "SHP_002");
    assert_eq!(get(&d, "routes").as_deref(), Some("R3"));
    assert_eq!(get(&d, "prev_lat").as_deref(), Some("41"));
    assert_eq!(get(&d, "next_lat").as_deref(), Some("41.01"));
    let d = find(&vr, "SHP_004");
    assert_eq!(get(&d, "lat").as_deref(), Some("41.025"));
    let d = find(&vr, "SHP_005");
    assert_eq!(get(&d, "example_0_shape_id").as_deref(), Some("SA"));
    assert_eq!(get(&d, "example_0_routes").as_deref(), Some("R1"));
    assert_eq!(get(&d, "example_0_prev_dist").as_deref(), Some("1000"));
    assert_eq!(get(&d, "example_0_prev_lat").as_deref(), Some("41.01"));
    let d = find(&vr, "SHP_006");
    assert_eq!(get(&d, "lat").as_deref(), Some("41"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T4"));
    let d = find(&vr, "SHP_008");
    assert_eq!(get(&d, "first_lat").as_deref(), Some("41.01"));
    assert_eq!(get(&d, "lat").as_deref(), Some("41.02"));
    let d = find(&vr, "SHP_009");
    assert_eq!(get(&d, "cross_lat").as_deref(), Some("41.010000"));
    assert_eq!(get(&d, "routes").as_deref(), Some("R2"));
    let d = find(&vr, "SHP_010");
    assert_eq!(get(&d, "lat").as_deref(), Some("41"));
    let d = find(&vr, "SHP_012");
    assert_eq!(get(&d, "far_stops").as_deref(), Some("S3"));
    let m: f64 = get(&d, "far_stop_m").unwrap().parse().unwrap();
    assert!(m > 30_000.0, "{m}");
}

#[test]
fn more_shape_findings_carry_planner_context() {
    // SHP_014–023: the shape's routes and example trip; SHP_015 points and length, SHP_019 the
    // trips without stop times, SHP_020/023 the repeated point, SHP_021 the rows around it.
    // Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,One,41.0,29.0\nS2,Two,41.01,29.0\nS3,Three,41.02,29.0\nS4,Four,41.2,29.0\n";
    static ROUTES5: &[u8] = b"route_id,agency_id,route_short_name,route_type\n\
          R1,1,10,3\nR2,1,20,3\nR3,1,30,3\nR4,1,40,3\nR5,1,50,3\n";
    static TRIPS5: &[u8] = b"route_id,service_id,trip_id,shape_id\n\
          R1,SVC1,T1,SE\nR2,SVC1,T2,SF\nR3,SVC1,T3,SG\nR4,SVC1,T4,SW\nR5,SVC1,T5,SV\n";
    static TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
          T1,08:00:00,08:00:00,S1,1\nT1,08:05:00,08:05:00,S2,2\nT1,08:10:00,08:10:00,S3,3\n\
          T2,08:00:00,08:00:00,S1,1\nT2,08:30:00,08:30:00,S4,2\n\
          T3,08:00:00,08:00:00,S1,1\nT3,08:05:00,08:05:00,S2,2\nT3,08:10:00,08:10:00,S3,3\n\
          T4,08:00:00,08:00:00,S1,1\nT4,08:05:00,08:05:00,S2,2\n";
    static SHAPES: &[u8] =
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
          SE,40.99,29.0,1,0\nSE,41.0,29.0,2,1100\nSE,41.0,29.0,3,1100\nSE,41.01,29.0,4,2200\nSE,41.02,29.0,5,3300\n\
          SF,41.0,29.0,1,\nSF,41.2,29.0,2,\n\
          SG,41.02,29.0,1,\nSG,41.01,29.0,2,\nSG,41.0,29.0,3,\n\
          SW,41.0,29.0,1,\nSW,41.01,29.0,2,\nSW,41.01,29.01,3,\nSW,41.0,29.0,4,\nSW,40.99,29.0,5,\n\
          SU,41.5,29.5,1,\nSU,41.6,29.5,2,\n\
          SV,41.0,29.0,1,0\nSV,41.01,29.0,2,-5\nSV,41.02,29.0,3,2000\n";
    let mut files = base_files();
    files[1] = ("stops.txt", STOPS);
    files[2] = ("routes.txt", ROUTES5);
    files[3] = ("trips.txt", TRIPS5);
    files[4] = ("stop_times.txt", TIMES);
    files.push(("shapes.txt", SHAPES));
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "SHP_014");
    assert_eq!(get(&d, "routes").as_deref(), Some("R1"));
    assert_eq!(get(&d, "problem_stop").as_deref(), Some("S1"));
    let d = find(&vr, "SHP_015");
    assert_eq!(get(&d, "point_count").as_deref(), Some("2"));
    assert_eq!(get(&d, "routes").as_deref(), Some("R2"));
    let d = find(&vr, "SHP_016");
    assert_eq!(get(&d, "routes").as_deref(), Some("R3"));
    // An unused shape has no trips, so nothing is added.
    let n018 = vr
        .notices
        .iter()
        .find(|n| n.rule_id == "SHP_018")
        .expect("SHP_018");
    assert!(n018
        .details
        .as_ref()
        .is_none_or(|d| d.get("routes").is_none()));
    let d = find(&vr, "SHP_019");
    assert_eq!(get(&d, "trip_ids").as_deref(), Some("T5"));
    assert_eq!(get(&d, "routes").as_deref(), Some("R5"));
    let d = find(&vr, "SHP_020");
    assert_eq!(get(&d, "lat").as_deref(), Some("41.000000"));
    assert_eq!(get(&d, "routes").as_deref(), Some("R4"));
    let d = find(&vr, "SHP_021");
    assert_eq!(get(&d, "prev_lat").as_deref(), Some("41"));
    assert_eq!(get(&d, "next_lat").as_deref(), Some("41.02"));
    let d = find(&vr, "SHP_023");
    assert_eq!(get(&d, "lat").as_deref(), Some("41.000000"));
    assert_eq!(get(&d, "routes").as_deref(), Some("R1"));
}

#[test]
fn last_shape_findings_carry_planner_context() {
    // SHP_024 the place the written distance points to, SHP_025 both largest distances, SHP_026
    // the point count, SHP_028/029 the two points sharing a distance, SHP_030 the shape's routes.
    // Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,One,41.0,29.0\nS2,Two,41.01,29.0\nS3,Three,41.02,29.0\n";
    static ROUTES4: &[u8] = b"route_id,agency_id,route_short_name,route_type\n\
          R1,1,10,3\nR2,1,20,3\nR3,1,30,3\nR4,1,40,3\n";
    static TRIPS4: &[u8] = b"route_id,service_id,trip_id,shape_id\n\
          R1,SVC1,T1,SA\nR2,SVC1,T2,SB\nR3,SVC1,T3,SC\nR4,SVC1,T4,SD\n";
    static TIMES: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
          T1,08:00:00,08:00:00,S1,1,0\nT1,08:05:00,08:05:00,S2,2,1500\nT1,08:10:00,08:10:00,S3,3,2500\n\
          T2,08:00:00,08:00:00,S1,1,\nT2,08:05:00,08:05:00,S2,2,\n\
          T3,08:00:00,08:00:00,S1,1,0\nT3,08:10:00,08:10:00,S3,2,2000\n\
          T4,08:00:00,08:00:00,S1,1,\nT4,08:05:00,08:05:00,S2,2,\n";
    let mut shapes = String::from(
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
         SA,41.0,29.0,1,0\nSA,41.01,29.0,2,1000\nSA,41.02,29.0,3,2000\n\
         SB,41.0,29.0,1,0\nSB,41.001,29.0,2,0\nSB,41.01,29.0,3,500\nSB,41.010005,29.0,4,500\n\
         SB,41.02,29.0,5,1000\n\
         SC,41.0,29.0,1,0\nSC,41.01,29.0,2,\nSC,41.02,29.0,3,2000\n",
    );
    for i in 0..5001 {
        shapes += &format!("SD,{:.6},29.0,{},\n", 41.0 + i as f64 * 0.000002, i + 1);
    }
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", ROUTES4),
        ("trips.txt", TRIPS4),
        ("stop_times.txt", TIMES),
        ("calendar.txt", CALENDAR),
        ("shapes.txt", shapes.as_bytes()),
    ];
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "SHP_024");
    assert_eq!(get(&d, "shape_id").as_deref(), Some("SA"));
    assert_eq!(get(&d, "trip_id").as_deref(), Some("T1"));
    assert_eq!(get(&d, "implied_lat").as_deref(), Some("41.015000"));
    assert_eq!(get(&d, "routes").as_deref(), Some("R1"));
    let d = find(&vr, "SHP_025");
    assert_eq!(get(&d, "trip_max").as_deref(), Some("2500"));
    assert_eq!(get(&d, "shape_max").as_deref(), Some("2000"));
    let d = find(&vr, "SHP_026");
    assert_eq!(get(&d, "point_count").as_deref(), Some("5001"));
    assert_eq!(get(&d, "routes").as_deref(), Some("R4"));
    let d = find(&vr, "SHP_028");
    assert_eq!(get(&d, "next_lat").as_deref(), Some("41.001000"));
    let d = find(&vr, "SHP_029");
    assert_eq!(get(&d, "lat").as_deref(), Some("41.010000"));
    let d = find(&vr, "SHP_030");
    assert_eq!(get(&d, "routes").as_deref(), Some("R3"));
}

#[test]
fn route_findings_carry_planner_context() {
    // RTS_001 both rows, RTS_002 the defined agencies, RTS_008 the two colours, RTS_010/011 the
    // name, and for route findings the trip count and an example trip. Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    let long = "L".repeat(101);
    let routes = format!(
        "route_id,agency_id,route_short_name,route_long_name,route_type,route_url,route_color,route_text_color\n\
         R1,1,10,First,3,,,\nR1,1,11,Second,0,,,\nR2,99,20,Two,3,,,\nR3,1,,,3,,,\nR4,1,40,Four,99,,,\n\
         R5,1,50,Five,3,not a url,,\nR6,1,60,Six,3,,GGHHII,\nR7,1,70,Seven,3,,FF0000,XYZ\n\
         R8,1,80,Eight,3,,FFFF00,FFFFFF\nR9,1,ABCDEFGHIJKLMN,Nine,3,,,\nRA,1,A,{long},3,,,\n"
    );
    let ids = ["R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "RA"];
    let mut trips = String::from("route_id,service_id,trip_id\n");
    let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    for r in ids {
        trips += &format!("{r},SVC1,T{r}\n");
        times += &format!("T{r},08:00:00,08:00:00,S1,1\nT{r},08:05:00,08:05:00,S2,2\n");
    }
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", routes.as_bytes()),
        ("trips.txt", trips.as_bytes()),
        ("stop_times.txt", times.as_bytes()),
        ("calendar.txt", CALENDAR),
    ];
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "RTS_001");
    assert_eq!(get(&d, "first_short_name").as_deref(), Some("10"));
    assert_eq!(get(&d, "short_name").as_deref(), Some("11"));
    assert_eq!(get(&d, "type").as_deref(), Some("0"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("TR1"));
    let d = find(&vr, "RTS_002");
    assert_eq!(get(&d, "known_agencies").as_deref(), Some("1=Test"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
    for (rule, trip) in [
        ("RTS_003", "TR3"),
        ("RTS_004", "TR4"),
        ("RTS_005", "TR5"),
        ("RTS_006", "TR6"),
        ("RTS_007", "TR7"),
    ] {
        let d = find(&vr, rule);
        assert_eq!(get(&d, "example_trip_id").as_deref(), Some(trip), "{rule}");
    }
    let d = find(&vr, "RTS_008");
    assert_eq!(get(&d, "color").as_deref(), Some("FFFF00"));
    assert_eq!(get(&d, "text_color").as_deref(), Some("FFFFFF"));
    let d = find(&vr, "RTS_010");
    assert_eq!(get(&d, "name").as_deref(), Some("ABCDEFGHIJKLMN"));
    let d = find(&vr, "RTS_011");
    assert_eq!(get(&d, "name").map(|v| v.len()), Some(101));
}

#[test]
fn more_route_findings_carry_planner_context() {
    // RTS_012 the routes with the same number that have trips, RTS_016 the calendars, RTS_019 each
    // route of the group, RTS_021 the name, and the trip context. Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static ROUTES: &[u8] =
        b"route_id,agency_id,route_short_name,route_long_name,route_type,route_url,route_desc,continuous_pickup\n\
          R1,1,10,Ten,3,,,\nR0,1,10,Unused,3,,,\nR2,1,20,Twenty,3,,,\nD1,1,30,Same,3,,,\nD2,1,30,Same,3,,,\n\
          R3,1,LONGNAME1,,3,,,\nR4,1,44,44 Merkez,3,,,\nR5,1,50,Fifty,3,,Fifty,\nR6,1,60,Sixty,3,http://test.example,,\n\
          R7,1,70,Seventy,3,,,9\n";
    static CAL: &[u8] =
        b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
          SVC1,1,1,1,1,1,0,0,20250101,20271231\nNONE,0,0,0,0,0,0,0,20250101,20271231\n";
    let ids = ["R1", "D1", "D2", "R3", "R4", "R5", "R6", "R7"];
    let mut trips = String::from("route_id,service_id,trip_id\nR2,NONE,TR2\n");
    let mut times = String::from(
        "trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
         TR2,08:00:00,08:00:00,S1,1\nTR2,08:05:00,08:05:00,S2,2\n",
    );
    for r in ids {
        trips += &format!("{r},SVC1,T{r}\n");
        times += &format!("T{r},08:00:00,08:00:00,S1,1\nT{r},08:05:00,08:05:00,S2,2\n");
    }
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", ROUTES),
        ("trips.txt", trips.as_bytes()),
        ("stop_times.txt", times.as_bytes()),
        ("calendar.txt", CAL),
    ];
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "RTS_012");
    assert_eq!(get(&d, "same_name_routes").as_deref(), Some("R1"));
    let d = find(&vr, "RTS_016");
    assert_eq!(get(&d, "services").as_deref(), Some("NONE"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("TR2"));
    let d = find(&vr, "RTS_019");
    assert_eq!(get(&d, "route_0_route_id").as_deref(), Some("D1"));
    assert_eq!(get(&d, "route_1_example_trip_id").as_deref(), Some("TD2"));
    let d = find(&vr, "RTS_021");
    assert_eq!(get(&d, "name").as_deref(), Some("LONGNAME1"));
    for (rule, trip) in [
        ("RTS_013", "TR7"),
        ("RTS_020", "TR6"),
        ("RTS_022", "TR4"),
        ("RTS_023", "TR5"),
    ] {
        let d = find(&vr, rule);
        assert_eq!(get(&d, "example_trip_id").as_deref(), Some(trip), "{rule}");
    }
    assert!(find(&vr, "RTS_017").get("trip_count").is_some());
}

#[test]
fn last_route_findings_carry_planner_context() {
    // RTS_025 the feed's one agency, RTS_026/027 each route of the group, RTS_031 the code-less
    // row's number and name, and the trip context. Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    static ROUTES: &[u8] =
        b"route_id,agency_id,route_short_name,route_long_name,route_type,route_sort_order,cemv_support\n\
          R1,,10,First,3,,\nA1,1,20,Alpha,3,,\nA2,1,20,Beta,3,,\nB1,1,31,Same Long,3,,\nB2,1,32,Same Long,3,,\n\
          R3,1,40,Bad Sort,3,-1,\nR4,1,50,Bad Cemv,3,,9\nR5,1,60,Extended,700,,\n,1,70,Nameless Row,3,,\n";
    let ids = ["R1", "A1", "A2", "B1", "B2", "R3", "R4", "R5"];
    let mut trips = String::from("route_id,service_id,trip_id\n");
    let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    for r in ids {
        trips += &format!("{r},SVC1,T{r}\n");
        times += &format!("T{r},08:00:00,08:00:00,S1,1\nT{r},08:05:00,08:05:00,S2,2\n");
    }
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", ROUTES),
        ("trips.txt", trips.as_bytes()),
        ("stop_times.txt", times.as_bytes()),
        ("calendar.txt", CALENDAR),
    ];
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "RTS_025");
    assert_eq!(get(&d, "agency_name").as_deref(), Some("Test"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("TR1"));
    let d = find(&vr, "RTS_026");
    assert_eq!(get(&d, "route_1_route_id").as_deref(), Some("A2"));
    assert_eq!(get(&d, "route_1_trips").as_deref(), Some("1"));
    let d = find(&vr, "RTS_027");
    assert_eq!(get(&d, "route_0_example_trip_id").as_deref(), Some("TB1"));
    let d = find(&vr, "RTS_031");
    assert_eq!(get(&d, "route_short_name").as_deref(), Some("70"));
    assert_eq!(get(&d, "route_long_name").as_deref(), Some("Nameless Row"));
    for (rule, trip) in [("RTS_024", "TR4"), ("RTS_029", "TR3"), ("RTS_030", "TR5")] {
        let d = find(&vr, rule);
        assert_eq!(get(&d, "example_trip_id").as_deref(), Some(trip), "{rule}");
    }
}

#[test]
fn geo_findings_carry_planner_context() {
    // GEO_002/009/012/015/016 the stop's trips and routes, GEO_012/014 their listed stops,
    // GEO_006/007 the two points of the long stretch, GEO_017 the 0,0 point and its
    // neighbours, GEO_013/014 the extent. Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str, entity: Option<&str>| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule && (entity.is_none() || n.entity_id.as_deref() == entity))
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());

    // GEO_012 looks around the first eligible stop of each 0.5° cell: the cluster comes first.
    static STOPS_GEO: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
        C1,Cluster A,35.630000,139.700000\nC2,Cluster B,35.630010,139.700010\nC3,Cluster C,35.630020,139.700000\n\
        S1,One,35.600000,139.700000\nS2,Two,35.610000,139.702000\nS3,Three,35.620000,139.700000\n\
        FAR,Far,-35.600000,139.700000\nZ,Zero,0,0\n";
    static TRIPS_GEO: &[u8] =
        b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\nR1,SVC1,T2,SH2\nR1,SVC1,T3,\n";
    static TIMES_GEO: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
        T1,08:00:00,08:00:00,S1,1\nT1,08:05:00,08:05:00,S2,2\nT1,08:10:00,08:10:00,S3,3\n\
        T2,09:00:00,09:00:00,S1,1\nT2,09:05:00,09:05:00,Z,2\nT2,09:10:00,09:10:00,S3,3\n\
        T3,10:00:00,10:00:00,S3,1\nT3,23:00:00,23:00:00,FAR,2\n";
    static SHAPES_GEO: &[u8] = b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
        SH1,35.600000,139.700000,1\nSH1,35.610000,139.700000,2\nSH1,35.620000,139.700000,3\n\
        SH1,35.800000,139.700000,4\nSH1,36.500000,139.700000,5\n\
        SH2,35.600000,139.700000,1\nSH2,0,0,2\nSH2,35.610000,139.700000,3\n";
    static FEED_INFO_JA: &[u8] =
        b"feed_publisher_name,feed_publisher_url,feed_lang\nTest,http://test.example,ja\n";
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS_GEO),
        ("routes.txt", ROUTES),
        ("trips.txt", TRIPS_GEO),
        ("stop_times.txt", TIMES_GEO),
        ("shapes.txt", SHAPES_GEO),
        ("calendar.txt", CALENDAR),
        ("feed_info.txt", FEED_INFO_JA),
    ];
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    let d = find(&vr, "GEO_002", Some("FAR"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T3"));
    assert!(get(&d, "med_lat").is_some());
    let d = find(&vr, "GEO_015", Some("FAR"));
    assert_eq!(get(&d, "prev_stop_id").as_deref(), Some("S3"));
    let d = find(&vr, "GEO_016", Some("Z"));
    assert_eq!(get(&d, "prev_stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "next_stop_id").as_deref(), Some("S3"));
    let d = find(&vr, "GEO_009", Some("S2"));
    assert_eq!(get(&d, "trip_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "shape_id").as_deref(), Some("SH1"));
    let d = find(&vr, "GEO_012", Some("C1"));
    assert_eq!(get(&d, "example_stop_ids").as_deref(), Some("C2,C3"));
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("C2"));
    assert_eq!(get(&d, "cluster_m").as_deref(), Some("5"));
    let d = find(&vr, "GEO_006", Some("SH1"));
    assert_eq!(get(&d, "from_seq").as_deref(), Some("3"));
    assert_eq!(get(&d, "to_seq").as_deref(), Some("4"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T1"));
    let d = find(&vr, "GEO_007", Some("SH1"));
    assert_eq!(get(&d, "from_seq").as_deref(), Some("4"));
    assert_eq!(get(&d, "to_lat").as_deref(), Some("36.5"));
    let d = find(&vr, "GEO_017", Some("SH2"));
    assert_eq!(get(&d, "shape_pt_sequence").as_deref(), Some("2"));
    assert_eq!(get(&d, "null_point_count").as_deref(), Some("1"));
    assert_eq!(get(&d, "prev_lat").as_deref(), Some("35.6"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T2"));
    let d = find(&vr, "GEO_013", None);
    assert!(get(&d, "ns_km").is_some());
    let d = find(&vr, "GEO_014", None);
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("FAR"));
    assert_eq!(get(&d, "example_0_example_trip_id").as_deref(), Some("T3"));
    assert!(
        !get(&d, "example_stop_ids")
            .unwrap_or_default()
            .contains('Z'),
        "0,0 is GEO_016's"
    );
    assert!(get(&d, "ew_km").is_some());
}

#[test]
fn geo_feed_and_point_findings_carry_planner_context() {
    // GEO_018/021 the stops and shared positions, GEO_019/022 the stop's trip context, GEO_020
    // the drawing's point count and position. Counts are unchanged.
    let find = |vr: &gtfs_pipeline::ValidationResult, rule: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} ayrıntısı bekleniyor"))
    };
    let get = |d: &gtfs_core::NoticeDetails, key: &str| d.get(key).map(|v| v.to_string());
    let ok = |files: &[(&str, &[u8])]| match run(files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };

    // All stops within a few metres, four of five sharing two positions.
    static STOPS_TINY: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
        A,A,35.600000,139.700000\nB,B,35.600000,139.700000\nC,C,35.600100,139.700100\n\
        D,D,35.600100,139.700100\nE,E,35.600200,139.700000\n";
    static TIMES_TINY: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
        T1,08:00:00,08:00:00,A,1\nT1,08:05:00,08:05:00,C,2\nT1,08:10:00,08:10:00,E,3\n";
    let vr = ok(&[
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS_TINY),
        ("routes.txt", ROUTES),
        ("trips.txt", TRIPS),
        ("stop_times.txt", TIMES_TINY),
        ("calendar.txt", CALENDAR),
    ]);
    let d = find(&vr, "GEO_018");
    assert_eq!(get(&d, "stop_count").as_deref(), Some("5"));
    assert_eq!(get(&d, "example_0_stop_id").as_deref(), Some("A"));
    assert_eq!(get(&d, "example_0_example_trip_id").as_deref(), Some("T1"));
    assert!(get(&d, "mid_lat").is_some());
    let d = find(&vr, "GEO_021");
    assert_eq!(get(&d, "shared_stops").as_deref(), Some("4"));
    assert_eq!(get(&d, "group_0_count").as_deref(), Some("2"));
    assert_eq!(get(&d, "group_0_stops").as_deref(), Some("A,B"));

    // A rounded stop, a stop near the pole and a drawing whose points all coincide.
    static STOPS_PTS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
        S1,One,35.600000,139.700000\nS2,Two,35.610000,139.700000\nI,Round,36,140\nP,Pole,89.500000,139.700000\n";
    static TRIPS_PTS: &[u8] =
        b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SHD\nR1,SVC1,T2,\n";
    static TIMES_PTS: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
        T1,08:00:00,08:00:00,S1,1\nT1,08:05:00,08:05:00,I,2\nT1,08:10:00,08:10:00,S2,3\n\
        T2,09:00:00,09:00:00,S1,1\nT2,09:05:00,09:05:00,P,2\nT2,09:10:00,09:10:00,S2,3\n";
    static SHAPES_PTS: &[u8] = b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
        SHD,35.600000,139.700000,1\nSHD,35.600000,139.700000,2\nSHD,35.600000,139.700000,3\n";
    let vr = ok(&[
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS_PTS),
        ("routes.txt", ROUTES),
        ("trips.txt", TRIPS_PTS),
        ("stop_times.txt", TIMES_PTS),
        ("shapes.txt", SHAPES_PTS),
        ("calendar.txt", CALENDAR),
    ]);
    let d = find(&vr, "GEO_019");
    assert_eq!(get(&d, "prev_stop_id").as_deref(), Some("S1"));
    assert_eq!(get(&d, "next_stop_id").as_deref(), Some("S2"));
    let d = find(&vr, "GEO_022");
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T2"));
    let d = find(&vr, "GEO_020");
    assert_eq!(get(&d, "point_count").as_deref(), Some("3"));
    assert_eq!(get(&d, "lat").as_deref(), Some("35.6"));
    assert_eq!(get(&d, "example_trip_id").as_deref(), Some("T1"));
}

/// CLD findings join the shared calendar-usage step: the planner card names the trips and routes
/// that run on the calendar (details only; CLD_006 itself is unchanged).
#[test]
fn cld_006_carries_the_calendars_trip_and_route_usage() {
    let mut rows = String::from("service_id,date,exception_type\n");
    for day in 1..=61u32 {
        let date = 20260101 + (day - 1) % 28 + ((day - 1) / 28) * 100;
        rows.push_str(&format!("SVC1,{date},1\n"));
    }
    let mut files = base_files();
    files.push((
        "calendar_dates.txt",
        Box::leak(rows.into_bytes().into_boxed_slice()),
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let d = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "CLD_006")
                .and_then(|n| n.details.as_ref())
                .expect("CLD_006 details");
            assert_eq!(d.get("trip_count").map(String::as_str), Some("1"));
            assert_eq!(d.get("example_trip_id").map(String::as_str), Some("T1"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// CLD_006/CLD_007: up to 100 calendars each get their own finding; above that the feed gets one
/// summary per rule (mdb-2898: 112,450 findings, 110 MB of JSON).
#[test]
fn cld_006_and_cld_007_are_one_summary_above_a_hundred_calendars() {
    let run_with = |services: usize| {
        let mut calendar = String::from(
            "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
             SVC1,1,1,1,1,1,1,1,20260101,20261231\n",
        );
        let mut dates = String::from("service_id,date,exception_type\n");
        for i in 0..services {
            calendar.push_str(&format!("X{i:03},1,1,1,1,1,1,1,20260301,20260331\n"));
            // X007 has the most.
            let days = if i == 7 { 80 } else { 61 };
            for day in 0..days {
                let date = 20260401 + day % 28 + (day / 28) * 100;
                dates.push_str(&format!("X{i:03},{date},1\n"));
            }
        }
        let mut files: Vec<(&str, &[u8])> =
            base_files().into_iter().filter(|(n, _)| *n != "calendar.txt").collect();
        files.push(("calendar.txt", Box::leak(calendar.into_bytes().into_boxed_slice())));
        files.push(("calendar_dates.txt", Box::leak(dates.into_bytes().into_boxed_slice())));
        match run(&files) {
            ValidateResult::Ok(vr) => vr,
            other => panic!("ValidateResult::Ok expected, got: {other:?}"),
        }
    };
    let at_limit = run_with(100);
    let above = run_with(101);
    for rule in ["CLD_006", "CLD_007"] {
        let of = |vr: &gtfs_core::ValidationResult| -> Vec<gtfs_core::Notice> {
            vr.notices.iter().filter(|n| n.rule_id == rule).cloned().collect()
        };
        let each = of(&at_limit);
        assert_eq!(each.len(), 100, "{rule}: one per calendar up to the limit");
        assert!(each.iter().all(|n| n.entity_id.is_some()), "{rule}");

        let all = of(&above);
        assert_eq!(all.len(), 1, "{rule}: one summary above the limit");
        let summary = &all[0];
        assert_eq!(summary.entity_type, gtfs_core::EntityType::Feed, "{rule}");
        assert_eq!(summary.entity_id, None, "{rule}");
        assert_eq!(summary.observed_value.as_deref(), Some("101"), "{rule}");
        let d = summary.details.as_ref().expect("details");
        let get = |k: &str| d.get(k).map(String::as_str);
        assert_eq!(get("affected_services"), Some("101"), "{rule}");
        assert_eq!(get("instance_count"), Some("101"), "{rule}");
        assert_eq!(get("max_exceptions"), Some("80"), "{rule}");
        assert_eq!(get("example_services"), Some("X007, X000, X001, X002, X003"), "{rule}");
        assert_eq!(get("trip_count"), Some("0"), "{rule}: no trip runs on them");
        assert_eq!(get("services"), None, "{rule}: the full list stays out of the report");
        assert!(summary.message.contains("101") && summary.message.contains("'X007'"), "{rule}: {}", summary.message);
    }
    assert_eq!(at_limit.reports.r5.score, above.reports.r5.score);
}

/// DQ_003/DQ_004: where nearly every route lacks the text, one finding says so, listed under each
/// agency concerned; a few routes left out are named one by one.
#[test]
fn missing_route_texts_are_one_finding_when_nearly_every_route_lacks_them() {
    // Each route: (agency, description, web page). The last row has no route_id.
    let run_with = |rows: &[(u32, &str, &str)]| {
        let mut routes = String::from("route_id,agency_id,route_short_name,route_type,route_desc,route_url\n");
        for (i, (agency, desc, url)) in rows.iter().enumerate() {
            routes.push_str(&format!("R{},{agency},{i},3,{desc},{url}\n", i + 1));
        }
        routes.push_str(",1,none,3,,\n");
        let files: Vec<(&str, &[u8])> = vec![
            ("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n\
              1,One,http://one.example,UTC\n2,Two,http://two.example,UTC\n3,Three,http://three.example,UTC\n"),
            ("stops.txt", STOPS),
            ("routes.txt", routes.as_bytes()),
            ("trips.txt", b"route_id,service_id,trip_id\nR1,SVC1,T1\n"),
            ("stop_times.txt", STOP_TIMES),
            ("calendar.txt", CALENDAR),
        ];
        match run(&files) {
            ValidateResult::Ok(vr) => vr,
            other => panic!("ValidateResult::Ok expected, got: {other:?}"),
        }
    };
    let of = |vr: &gtfs_core::ValidationResult, rule: &str| -> Vec<gtfs_core::Notice> {
        vr.notices.iter().filter(|n| n.rule_id == rule).cloned().collect()
    };
    const URL: &str = "http://one.example/r";

    // 18 of 20 routes have no description, 17 of 20 no web page: 90% is the limit.
    let mut rows = vec![(1, "", ""); 20];
    rows[0] = (3, "To the port", URL);
    rows[1] = (3, "To the lake", URL);
    rows[2] = (2, "", URL);
    let vr = run_with(&rows);
    let desc = of(&vr, "DQ_003");
    assert_eq!(desc.len(), 1);
    assert_eq!(desc[0].entity_type, gtfs_core::EntityType::Feed);
    assert_eq!((desc[0].entity_id.as_deref(), desc[0].line), (None, None));
    assert_eq!(desc[0].observed_value.as_deref(), Some("18"));
    assert!(desc[0].message.starts_with("route_desc is empty on 18 of 20 routes"), "{}", desc[0].message);
    let d = desc[0].details.as_ref().expect("details");
    let get = |key: &str| d.get(key).map(String::as_str);
    assert_eq!(get("message_variant"), Some("feed_summary"));
    assert_eq!((get("affected_routes"), get("total_routes")), (Some("18"), Some("20")));
    assert_eq!(get("instance_count"), Some("18"));
    assert_eq!(get("example_routes"), Some("R3,R4,R5,R6,R7"));
    let url = of(&vr, "DQ_004");
    assert_eq!(url.len(), 17);
    assert!(url.iter().all(|n| n.entity_id.is_some()));

    // Agencies 1 and 2 have routes without a description, agency 3 has none.
    let at = vr.notices.iter().position(|n| n.rule_id == "DQ_003").unwrap() as u32;
    let breakdown = &vr.agency_breakdown;
    let listed: Vec<bool> =
        breakdown.agency_notice_indices.iter().map(|indices| indices.contains(&at)).collect();
    assert_eq!(breakdown.agencies, ["1", "2", "3"]);
    assert_eq!(listed, [true, true, false]);

    // Five routes are few enough to be named, six are not.
    let five = run_with(&[(1, "", URL); 5]);
    assert_eq!((of(&five, "DQ_003").len(), of(&five, "DQ_004").len()), (5, 0));
    let six = run_with(&[(1, "To the port", ""); 6]);
    let url = of(&six, "DQ_004");
    assert_eq!((of(&six, "DQ_003").len(), url.len()), (0, 1));
    assert!(url[0].message.starts_with("route_url is empty on 6 of 6 routes"), "{}", url[0].message);
}

/// RTS_022: where nearly every long name repeats the short name, one finding says so.
#[test]
fn rts022_is_one_finding_when_nearly_every_route_repeats_its_name() {
    // Each route: (agency, short name, long name). The last row has no route_id.
    let run_with = |rows: &[(u32, &str, &str)]| {
        let mut routes = String::from("route_id,agency_id,route_short_name,route_long_name,route_type\n");
        for (i, (agency, short, long)) in rows.iter().enumerate() {
            routes.push_str(&format!("R{},{agency},{short},{long},3\n", i + 1));
        }
        routes.push_str(",1,none,Other,3\n");
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "agency.txt" | "routes.txt"));
        files.push(("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n\
            1,One,http://one.example,UTC\n2,Two,http://two.example,UTC\n3,Three,http://three.example,UTC\n"));
        files.push(("routes.txt", routes.as_bytes()));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r
    };
    let of = |r: &gtfs_core::ValidationResult| -> Vec<gtfs_core::Notice> {
        r.notices.iter().filter(|n| n.rule_id == "RTS_022").cloned().collect()
    };

    // 18 of 20 long names repeat the short name: 90% is the limit. 16 pairs are the same but for
    // the case of the letters.
    let mut rows = vec![(1, "Port", "PORT"); 20];
    (rows[0], rows[1]) = ((3, "10", "Lake"), (3, "11", "Hill"));
    (rows[2], rows[3]) = ((2, "12", "12 Harbour"), (1, "13", "Line 13"));
    let r = run_with(&rows);
    let found = of(&r);
    assert_eq!(found.len(), 1);
    let n = &found[0];
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!((n.entity_id.as_deref(), n.scope_key.as_deref(), n.line), (None, None, None));
    assert_eq!(n.observed_value.as_deref(), Some("18"));
    assert_eq!(
        n.message.to_string(),
        "The long name of 18 of 20 routes contains the short name; on 16 of them the two names \
         are the same (e.g. route 'R3': '12' / '12 Harbour')."
    );
    assert!(n.remediation.starts_with("Describe the route in route_long_name"), "{}", n.remediation);
    for (key, value) in [
        ("message_variant", "feed_summary"), ("affected_routes", "18"), ("total_routes", "20"),
        ("same_names", "16"), ("instance_count", "18"), ("example_route_id", "R3"),
        ("example_short_name", "12"), ("example_long_name", "12 Harbour"),
        ("example_routes", "R3,R4,R5,R6,R7"),
    ] {
        assert_eq!(detail(n, key).as_deref(), Some(value), "{key}");
    }
    // Listed under the two agencies with such routes, not under the third.
    let at = r.notices.iter().position(|n| n.rule_id == "RTS_022").unwrap() as u32;
    let breakdown = &r.agency_breakdown;
    let listed: Vec<bool> =
        breakdown.agency_notice_indices.iter().map(|indices| indices.contains(&at)).collect();
    assert_eq!((breakdown.agencies.len(), listed), (3, vec![true, true, false]));

    // 17 of 20, and five routes, are listed one by one; six are not.
    rows[2] = (2, "12", "Harbour");
    let found = of(&run_with(&rows));
    assert_eq!(found.len(), 17);
    assert!(found.iter().all(|n| n.entity_id.is_some()));
    assert_eq!(of(&run_with(&[(1, "Port", "Port"); 5])).len(), 5);
    assert_eq!(of(&run_with(&[(1, "Port", "Port"); 6])).len(), 1);
}

/// CAL_011: more than 100 calendars without a trip are one finding. A calendar that padding in
/// trips.txt keeps from its trips is not one of them.
#[test]
fn cal011_is_one_finding_when_many_calendars_have_no_trip() {
    let run_with = |unused: usize, trips: &[u8]| {
        let mut calendar = String::from_utf8(CALENDAR.to_vec()).unwrap();
        // The last one in the alphabet comes first in the file.
        for i in (0..unused).rev() {
            calendar.push_str(&format!("U{i:03},1,1,1,1,1,1,1,20260301,20261231\n"));
        }
        calendar.push_str(",1,1,1,1,1,1,1,20260301,20261231\n");
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "calendar.txt" | "trips.txt"));
        files.push(("calendar.txt", calendar.as_bytes()));
        files.push(("trips.txt", trips));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r
    };
    let of = |r: &gtfs_core::ValidationResult| -> Vec<gtfs_core::Notice> {
        r.notices.iter().filter(|n| n.rule_id == "CAL_011").cloned().collect()
    };
    let r = run_with(101, TRIPS);
    let found = of(&r);
    assert_eq!(found.len(), 1);
    let n = &found[0];
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!((n.entity_id.as_deref(), n.scope_key.as_deref(), n.service_id.as_deref(), n.line), (None, None, None, None));
    assert_eq!(n.observed_value.as_deref(), Some("101"));
    assert_eq!(n.message.to_string(), "101 of 102 calendars are not used by any trip (e.g. 'U100').");
    assert_eq!(&*n.remediation, "Export only the calendars that trips use.");
    for (key, value) in [
        ("message_variant", "feed_summary"), ("affected_services", "101"), ("total_services", "102"),
        ("instance_count", "101"), ("example_service", "U100"), ("example_services", "U100, U099, U098, U097, U096"),
    ] {
        assert_eq!(detail(n, key).as_deref(), Some(value), "{key}");
    }
    // 100 are listed one by one.
    let found = of(&run_with(100, TRIPS));
    assert_eq!(found.len(), 100);
    assert!(found.iter().all(|n| n.entity_id.is_some()));
    // SVC1 has its trips but for the padding: the summary does not count it.
    let padded = String::from_utf8(TRIPS.to_vec()).unwrap().replace("SVC1", " SVC1");
    let found = of(&run_with(101, padded.as_bytes()));
    assert_eq!((found.len(), found[0].observed_value.as_deref()), (1, Some("101")));
}

/// RTS_030: using extended route types is one choice of the feed, so more than five routes are
/// one finding, whatever share of the routes they are.
#[test]
fn rts030_is_one_finding_when_more_than_five_routes_use_extended_types() {
    // Each route: (agency, route_type). The last row has no route_id.
    let run_with = |rows: &[(u32, &str)]| {
        let mut routes = String::from("route_id,agency_id,route_short_name,route_type\n");
        for (i, (agency, kind)) in rows.iter().enumerate() {
            routes.push_str(&format!("R{},{agency},{},{kind}\n", i + 1, i + 1));
        }
        routes.push_str(",1,none,3\n");
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "agency.txt" | "routes.txt"));
        files.push(("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n\
            1,One,http://one.example,UTC\n2,Two,http://two.example,UTC\n3,Three,http://three.example,UTC\n"));
        files.push(("routes.txt", routes.as_bytes()));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r
    };
    let of = |r: &gtfs_core::ValidationResult| -> Vec<gtfs_core::Notice> {
        r.notices.iter().filter(|n| n.rule_id == "RTS_030").cloned().collect()
    };
    let mut rows = vec![(3, "3"); 20];
    for (row, kind) in rows.iter_mut().skip(1).zip(["100", "704", "700", "704", "401", "715", "1000", "704", "700"]) {
        *row = (1, kind);
    }
    rows[9].0 = 2;
    let r = run_with(&rows);
    let found = of(&r);
    assert_eq!(found.len(), 1);
    let n = &found[0];
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!((n.entity_id.as_deref(), n.scope_key.as_deref(), n.line), (None, None, None));
    assert_eq!(
        n.message.to_string(),
        "9 of 20 routes use extended (HVT) route types outside the core GTFS enum (most often 704, 700, 100, 1000, 401)."
    );
    for (key, value) in [
        ("message_variant", "feed_summary"), ("affected_routes", "9"), ("total_routes", "20"),
        ("instance_count", "9"), ("route_types", "704, 700, 100, 1000, 401"), ("type_count", "6"),
        ("example_routes", "R2,R3,R4,R5,R6"),
    ] {
        assert_eq!(detail(n, key).as_deref(), Some(value), "{key}");
    }
    assert_eq!(n.observed_value.as_deref(), Some("9"));
    // Listed under the two agencies with such routes, not under the third.
    let at = r.notices.iter().position(|n| n.rule_id == "RTS_030").unwrap() as u32;
    let listed: Vec<bool> =
        r.agency_breakdown.agency_notice_indices.iter().map(|indices| indices.contains(&at)).collect();
    assert_eq!(listed, [true, true, false]);

    // Five are listed one by one, six are not.
    let found = of(&run_with(&[(1, "700"); 5]));
    assert_eq!(found.len(), 5);
    assert!(found.iter().all(|n| n.entity_id.is_some()));
    assert_eq!(of(&run_with(&[(1, "700"); 6])).len(), 1);
}

/// Each rule has its own limit: 101 calendars for CLD_006 give a summary while 100 for CLD_007
/// stay one by one. The summary is listed under the agencies whose trips use those calendars.
#[test]
fn a_calendar_exception_summary_reaches_only_the_agencies_concerned() {
    let mut calendar = String::from_utf8(CALENDAR.to_vec()).unwrap();
    let mut dates = String::from("service_id,date,exception_type\n");
    let mut trips = String::from("route_id,service_id,trip_id\nR1,SVC1,T1\n");
    let mut times = String::from_utf8(STOP_TIMES.to_vec()).unwrap();
    for i in 0..101 {
        // X100 has no weekly base, so only CLD_006 concerns it.
        if i < 100 {
            calendar.push_str(&format!("X{i:03},1,1,1,1,1,1,1,20260301,20260331\n"));
        }
        for day in 0..61 {
            let date = 20260401 + day % 28 + (day / 28) * 100;
            dates.push_str(&format!("X{i:03},{date},1\n"));
        }
        // Agencies 2 and 3 run the calendars; agency 1 runs only SVC1.
        let route = if i % 2 == 0 { "R2" } else { "R3" };
        trips.push_str(&format!("{route},X{i:03},TX{i}\n"));
        times.push_str(&format!("TX{i},08:00:00,08:00:00,S1,1\nTX{i},08:10:00,08:10:00,S2,2\n"));
    }
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n\
          1,One,http://one.example,UTC\n2,Two,http://two.example,UTC\n3,Three,http://three.example,UTC\n"),
        ("stops.txt", STOPS),
        ("routes.txt", b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\nR2,2,102,3\nR3,3,103,3\n"),
        ("trips.txt", trips.as_bytes()),
        ("stop_times.txt", times.as_bytes()),
        ("calendar.txt", calendar.as_bytes()),
        ("calendar_dates.txt", dates.as_bytes()),
    ];
    let ValidateResult::Ok(vr) = run(&files) else { panic!("ValidateResult::Ok expected") };
    let count = |rule: &str| vr.notices.iter().filter(|n| n.rule_id == rule).count();
    assert_eq!((count("CLD_006"), count("CLD_007")), (1, 100));

    let at = vr.notices.iter().position(|n| n.rule_id == "CLD_006").unwrap() as u32;
    let details = vr.notices[at as usize].details.as_ref().unwrap();
    assert_eq!(details.get("trip_count").map(String::as_str), Some("101"));
    assert_eq!(details.get("route_count").map(String::as_str), Some("2"));
    let breakdown = &vr.agency_breakdown;
    let shown: Vec<&str> = breakdown
        .agencies
        .iter()
        .zip(&breakdown.agency_notice_indices)
        .filter(|(_, indices)| indices.contains(&at))
        .map(|(agency, _)| agency.as_str())
        .collect();
    assert_eq!(shown, ["2", "3"]);
}

/// FIN date findings carry the window as written and the calendars' real service period, so the
/// planner card can suggest dates (details only; FIN_010 itself is unchanged).
#[test]
fn fin_010_carries_the_window_and_the_calendars_service_period() {
    let mut files = base_files();
    files.push((
        "feed_info.txt",
        b"feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date\n\
          P,https://p.example,tr,20250101,20250131\n" as &[u8],
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let d = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "FIN_010")
                .and_then(|n| n.details.as_ref())
                .expect("FIN_010 details");
            assert_eq!(d.get("feed_end_date").map(String::as_str), Some("20250131"));
            assert!(d.contains_key("service_first") && d.contains_key("service_last"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// Translation findings carry what their row translates (shared step; details only).
#[test]
fn trn_002_carries_the_translation_rows_target() {
    let mut files = base_files();
    files.push((
        "translations.txt",
        b"table_name,field_name,language,translation,record_id\n\
          stops,stop_colour,en,Blue,S1\n" as &[u8],
    ));
    match run(&files) {
        ValidateResult::Ok(vr) => {
            let d = vr
                .notices
                .iter()
                .find(|n| n.rule_id == "TRN_002")
                .and_then(|n| n.details.as_ref())
                .expect("TRN_002 details");
            assert_eq!(d.get("table_name").map(String::as_str), Some("stops"));
            assert_eq!(d.get("field_name").map(String::as_str), Some("stop_colour"));
            assert_eq!(d.get("language").map(String::as_str), Some("en"));
            assert_eq!(d.get("translation").map(String::as_str), Some("Blue"));
            assert_eq!(d.get("record_id").map(String::as_str), Some("S1"));
        }
        other => panic!("ValidateResult::Ok beklendi, alınan: {other:?}"),
    }
}

/// Planner cards (XFL): Flex and cross-file findings carry the other side of the row, the trip
/// that uses an undefined zone, the kind of record that shares a code and the routes with a
/// network code — in `details` only.
#[test]
fn xfl_findings_carry_planner_context() {
    static ST: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,location_group_id,stop_sequence,\
start_pickup_drop_off_window,end_pickup_drop_off_window\n\
          T1,08:00:00,08:00:00,S1,,1,,\n\
          T1,,,,LG9,2,08:00:00,12:00:00\n";
    static GROUPS: &[u8] = b"location_group_id\nLG1\nS2\n";
    static GROUP_STOPS: &[u8] = b"location_group_id,stop_id\nLG8,S1\nLG1,S9\n,S1\nLG1,\n";
    static ROUTES_NET: &[u8] =
        b"route_id,agency_id,route_short_name,route_type,network_id\nR1,1,101,3,N1\n";
    static NETWORKS: &[u8] = b"network_id,network_name\nN1,City\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stop_times.txt" && *n != "routes.txt");
    files.extend([
        ("stop_times.txt", ST),
        ("routes.txt", ROUTES_NET),
        ("location_groups.txt", GROUPS),
        ("location_group_stops.txt", GROUP_STOPS),
        ("networks.txt", NETWORKS),
    ]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let detail = |rule: &str, key: &str| -> Option<String> {
        vr.notices
            .iter()
            .filter(|n| n.rule_id == rule)
            .find_map(|n| n.details.as_ref().and_then(|d| d.get(key).cloned()))
    };
    assert_eq!(detail("XFL_022", "stop_id").as_deref(), Some("S1"));
    assert_eq!(
        detail("XFL_023", "location_group_id").as_deref(),
        Some("LG1")
    );
    assert_eq!(detail("XFL_033", "stop_id").as_deref(), Some("S1"));
    assert_eq!(
        detail("XFL_034", "location_group_id").as_deref(),
        Some("LG1")
    );
    assert_eq!(detail("XFL_024", "trip_id").as_deref(), Some("T1"));
    assert_eq!(detail("XFL_024", "stop_sequence").as_deref(), Some("2"));
    assert_eq!(detail("XFL_031", "clashes_with").as_deref(), Some("stop"));
    assert_eq!(detail("XFL_019", "route_count").as_deref(), Some("1"));
    assert_eq!(detail("XFL_019", "example_routes").as_deref(), Some("R1"));
}

/// Planner cards (LOC, ATR): service-area findings carry the area's code and name; attribution
/// findings carry the organization and what the row is attached to — in `details` only.
#[test]
fn loc_and_atr_findings_carry_planner_context() {
    static GEOJSON: &[u8] = br#"{"type":"FeatureCollection","features":[{"type":"Feature","id":"Z1","properties":{"stop_name":"Center"},"geometry":{"type":"Point","coordinates":[29.0,41.0]}}]}"#;
    static ATTR: &[u8] =
        b"attribution_id,organization_name,agency_id,route_id,is_producer,attribution_url\n\
A1,City Transit,9,,1,notaurl\n\
,Other Org,,,0,\n\
A3,Both Co,1,R1,1,\n";
    let mut files = base_files();
    files.extend([("locations.geojson", GEOJSON), ("attributions.txt", ATTR)]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let detail = |rule: &str, key: &str| -> Option<String> {
        vr.notices
            .iter()
            .filter(|n| n.rule_id == rule)
            .find_map(|n| n.details.as_ref().and_then(|d| d.get(key).cloned()))
    };
    assert_eq!(detail("LOC_001", "feature_id").as_deref(), Some("Z1"));
    assert_eq!(detail("LOC_001", "area_name").as_deref(), Some("Center"));
    assert_eq!(
        detail("ATR_007", "organization_name").as_deref(),
        Some("City Transit")
    );
    assert_eq!(detail("ATR_007", "agency_id").as_deref(), Some("9"));
    assert_eq!(
        detail("ATR_010", "organization_name").as_deref(),
        Some("City Transit")
    );
    assert_eq!(
        detail("ATR_001", "example_organization").as_deref(),
        Some("Other Org")
    );
    assert_eq!(
        detail("ATR_003", "example_organization").as_deref(),
        Some("Other Org")
    );
    assert_eq!(
        detail("ATR_009", "example_organization").as_deref(),
        Some("Both Co")
    );
}

/// Planner cards (FTR): fare transfer rule findings carry the rule's fields as written — in
/// `details` only.
#[test]
fn ftr_findings_carry_the_transfer_rule() {
    static LEGS: &[u8] = b"leg_group_id,network_id,fare_product_id\nLG_A,,P1\n";
    static PRODUCTS: &[u8] = b"fare_product_id,amount,currency\nP1,2.00,EUR\n";
    static TRANSFERS: &[u8] =
        b"from_leg_group_id,to_leg_group_id,fare_transfer_type,duration_limit,fare_product_id\n\
LG_A,LG_X,7,600,P1\n";
    let mut files = base_files();
    files.extend([
        ("fare_leg_rules.txt", LEGS),
        ("fare_products.txt", PRODUCTS),
        ("fare_transfer_rules.txt", TRANSFERS),
    ]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    for rule in ["FTR_001", "FTR_003"] {
        let d = vr
            .notices
            .iter()
            .find(|n| n.rule_id == rule)
            .and_then(|n| n.details.clone())
            .unwrap_or_else(|| panic!("{rule} with details"));
        assert_eq!(
            d.get("from_leg_group_id").map(String::as_str),
            Some("LG_A"),
            "{rule}"
        );
        assert_eq!(
            d.get("to_leg_group_id").map(String::as_str),
            Some("LG_X"),
            "{rule}"
        );
        assert_eq!(
            d.get("duration_limit").map(String::as_str),
            Some("600"),
            "{rule}"
        );
    }
}

/// Planner cards (TFR, RCT): timeframe and rider category findings carry the row as written; an
/// overlap carries both ranges — in `details` only.
#[test]
fn tfr_and_rct_findings_carry_the_row() {
    static TIMEFRAMES: &[u8] = b"timeframe_group_id,start_time,end_time,service_id\n\
PEAK,07:00:00,09:00:00,SVC1\nPEAK,08:00:00,10:00:00,SVC1\nNIGHT,22:00:00,21:00:00,NOPE\n";
    static RIDERS: &[u8] =
        b"rider_category_id,rider_category_name,is_default_fare_category,min_age,max_age\n\
ADULT,Adult,1,30,18\nADULT,Adult again,0,,\n";
    let mut files = base_files();
    files.extend([
        ("timeframes.txt", TIMEFRAMES),
        ("rider_categories.txt", RIDERS),
    ]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let detail = |rule: &str, key: &str| -> Option<String> {
        vr.notices
            .iter()
            .filter(|n| n.rule_id == rule)
            .find_map(|n| n.details.as_ref().and_then(|d| d.get(key).cloned()))
    };
    assert_eq!(detail("TFR_004", "start_time").as_deref(), Some("22:00:00"));
    assert_eq!(detail("TFR_002", "service_id").as_deref(), Some("NOPE"));
    assert_eq!(
        detail("TFR_005", "previous_start").as_deref(),
        Some("07:00:00")
    );
    assert_eq!(
        detail("TFR_005", "previous_end").as_deref(),
        Some("09:00:00")
    );
    assert_eq!(
        detail("RCT_005", "rider_category_name").as_deref(),
        Some("Adult")
    );
    assert_eq!(
        detail("RCT_001", "rider_category_name").as_deref(),
        Some("Adult again")
    );
}

/// Planner cards (LVL, FLG, FPD): level, fare leg rule and fare product findings carry the row
/// as written; the decimal-places summary carries its first amount — in `details` only.
#[test]
fn lvl_flg_fpd_findings_carry_the_row() {
    static LEVELS: &[u8] = b"level_id,level_index,level_name\nL1,x,Ground\n";
    static LEGS: &[u8] = b"leg_group_id,network_id,fare_product_id\nLG_A,,NOPE\n";
    static PRODUCTS: &[u8] = b"fare_product_id,fare_product_name,amount,currency\n\
P1,Single,2.00,XXQ\nP2,Day,1.5,JPY\n";
    let mut files = base_files();
    files.extend([
        ("levels.txt", LEVELS),
        ("fare_leg_rules.txt", LEGS),
        ("fare_products.txt", PRODUCTS),
    ]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let detail = |rule: &str, key: &str| -> Option<String> {
        vr.notices
            .iter()
            .filter(|n| n.rule_id == rule)
            .find_map(|n| n.details.as_ref().and_then(|d| d.get(key).cloned()))
    };
    assert_eq!(detail("LVL_002", "level_name").as_deref(), Some("Ground"));
    assert_eq!(detail("LVL_004", "level_name").as_deref(), Some("Ground"));
    assert_eq!(detail("FLG_001", "leg_group_id").as_deref(), Some("LG_A"));
    assert_eq!(
        detail("FPD_003", "fare_product_name").as_deref(),
        Some("Single")
    );
    assert_eq!(
        detail("FPD_007", "example_currency").as_deref(),
        Some("JPY")
    );
}

/// Planner cards (SAR, NET, FMD, FLJ, BKR, FAR): the remaining Fares v2 and Flex findings carry
/// the row as written, the trip of a stop time row and the first amount of a summary — in
/// `details` only.
#[test]
fn fares_v2_and_flex_findings_carry_the_row() {
    static ST: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,pickup_booking_rule_id\n\
          T1,08:00:00,08:00:00,S1,1,\n\
          T1,08:10:00,08:10:00,S2,2,BR9\n";
    static AREAS: &[u8] = b"area_id,area_name\nA1,Center\n";
    static STOP_AREAS: &[u8] = b"area_id,stop_id\nA9,S1\n";
    static NETWORKS: &[u8] = b"network_id,network_name\nN1,City\n";
    static ROUTE_NETWORKS: &[u8] = b"network_id,route_id\nN9,R1\n";
    static MEDIA: &[u8] = b"fare_media_id,fare_media_name,fare_media_type\nM1,Card,9\n";
    static JOINS: &[u8] = b"from_network_id,to_network_id,from_stop_id,to_stop_id\nN1,N1,S9,S2\n";
    static FARES: &[u8] = b"fare_id,price,currency_type,payment_method,transfers\nF1,1.5,JPY,0,0\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stop_times.txt");
    files.extend([
        ("stop_times.txt", ST),
        ("areas.txt", AREAS),
        ("stop_areas.txt", STOP_AREAS),
        ("networks.txt", NETWORKS),
        ("route_networks.txt", ROUTE_NETWORKS),
        ("fare_media.txt", MEDIA),
        ("fare_leg_join_rules.txt", JOINS),
        ("fare_attributes.txt", FARES),
    ]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let detail = |rule: &str, key: &str| -> Option<String> {
        vr.notices
            .iter()
            .filter(|n| n.rule_id == rule)
            .find_map(|n| n.details.as_ref().and_then(|d| d.get(key).cloned()))
    };
    assert_eq!(detail("SAR_001", "stop_id").as_deref(), Some("S1"));
    assert_eq!(detail("NET_002", "route_id").as_deref(), Some("R1"));
    assert_eq!(
        detail("FMD_002", "fare_media_name").as_deref(),
        Some("Card")
    );
    assert_eq!(detail("FLJ_003", "to_stop_id").as_deref(), Some("S2"));
    assert_eq!(detail("BKR_017", "trip_id").as_deref(), Some("T1"));
    assert_eq!(detail("BKR_017", "stop_sequence").as_deref(), Some("2"));
    assert_eq!(
        detail("FAR_013", "example_currency").as_deref(),
        Some("JPY")
    );
}

/// SHP_017 checks the stop order on the geometry only: a drop in shape_dist_traveled is STM_056's,
/// and SHP_017 stays silent when the stops are in order on the shape (2026-11-19).
#[test]
fn shp_017_leaves_a_fully_measured_trip_to_stm_056() {
    static SHAPES: &[u8] = b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
SH1,41.00,29.0,1\nSH1,41.01,29.0,2\nSH1,41.02,29.0,3\nSH1,41.03,29.0,4\n";
    // Stops in the right order on the geometry; only the shape_dist_traveled values go back.
    static STOPS4: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
S1,Stop1,41.00,29.0\nS2,Stop2,41.01,29.0\nS3,Stop3,41.015,29.0\nS4,Stop4,41.03,29.0\n";
    static TRIPS_SH: &[u8] = b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\n";
    // The field drops from 3,300 m to 1,100 m at the third stop and never recovers.
    static ST_SDT: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
T1,08:00:00,08:00:00,S1,1,0\nT1,08:10:00,08:10:00,S2,2,3300\nT1,08:20:00,08:20:00,S3,3,1100\nT1,08:30:00,08:30:00,S4,4,1650\n";
    let mut files = base_files();
    files.retain(|(n, _)| !matches!(*n, "stops.txt" | "trips.txt" | "stop_times.txt"));
    files.extend([
        ("shapes.txt", SHAPES),
        ("stops.txt", STOPS4),
        ("trips.txt", TRIPS_SH),
        ("stop_times.txt", ST_SDT),
    ]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let ids: Vec<&str> = vr.notices.iter().map(|n| n.rule_id.as_str()).collect();
    assert!(ids.contains(&"STM_056"), "STM_056 owns the drop: {ids:?}");
    assert!(
        !ids.contains(&"SHP_017"),
        "SHP_017 must not repeat it: {ids:?}"
    );
}

/// STM_056 names the cause when the same stop is entered twice in a row: the repeat is what the
/// producer must fix, not the distance (a producer feed, 2026-12-16). A drop between two different
/// stops keeps the distance message. The Turkish template must match the new text.
#[test]
fn stm_056_says_when_the_same_stop_is_repeated() {
    static ST_REP: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
T1,08:00:00,08:00:00,S1,1,0\nT1,08:10:00,08:10:00,S2,2,1.5\nT1,08:10:10,08:10:20,S2,3,1.5\nT1,08:20:00,08:20:00,S3,4,3\n\
T2,09:00:00,09:00:00,S1,1,0\nT2,09:10:00,09:10:00,S2,2,1.5\nT2,09:20:00,09:20:00,S3,3,1.5\n";
    static TRIPS2: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\n";
    let mut files = base_files();
    files.retain(|(n, _)| !matches!(*n, "trips.txt" | "stop_times.txt"));
    files.extend([("trips.txt", TRIPS2), ("stop_times.txt", ST_REP)]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let of = |trip: &str| {
        vr.notices
            .iter()
            .find(|n| n.rule_id == "STM_056" && n.entity_id.as_deref() == Some(trip))
            .unwrap_or_else(|| panic!("STM_056 on {trip}"))
            .clone()
    };
    let repeated = of("T1");
    assert!(
        repeated.message.contains("stop 'S2' is listed twice in a row (stop #3 right after #2)"),
        "{}",
        repeated.message
    );
    let other = of("T2");
    assert!(
        other.message.contains("the shape distance does not increase at stop #3"),
        "{}",
        other.message
    );
    let tr = gtfs_core::i18n::Translator::new(gtfs_core::i18n::Lang::Tr).unwrap().unwrap();
    let mut turkish = repeated;
    tr.translate(&mut turkish);
    assert!(
        turkish.message.starts_with("'T1' seferinde 'S2' durağı art arda iki kez yazılmış"),
        "{}",
        turkish.message
    );
}

/// FIN_012 speaks English in the engine (it was written in Turkish there, so every UI language
/// and the CLI showed Turkish) and is translated by template; an inverted window is FIN_012's
/// finding alone and no longer also an "only 0 days" FIN_020 (2026-12-16).
#[test]
fn fin_012_english_message_and_no_fin_020_on_inverted_window() {
    static FI: &[u8] = b"feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date\n\
P,https://example.com,en,20271231,20250101\n";
    let mut files = base_files();
    files.retain(|(n, _)| *n != "feed_info.txt");
    files.push(("feed_info.txt", FI));
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let n = vr
        .notices
        .iter()
        .find(|n| n.rule_id == "FIN_012")
        .expect("FIN_012")
        .clone();
    assert_eq!(n.message, "feed_start_date (2027-12-31) is after feed_end_date (2025-01-01).");
    assert!(
        !vr.notices.iter().any(|n| n.rule_id == "FIN_020"),
        "FIN_020 must not repeat an inverted window"
    );
    let tr = gtfs_core::i18n::Translator::new(gtfs_core::i18n::Lang::Tr).unwrap().unwrap();
    let mut turkish = n;
    tr.translate(&mut turkish);
    assert_eq!(
        turkish.message,
        "feed_start_date (2027-12-31) feed_end_date (2025-01-01) tarihinden sonra."
    );
}

/// DQ_021's calendar_dates summary names the dates written as both added and removed for one
/// service (the day's service is undefined); a feed with only identical repeats keeps the plain
/// count. The summary used to drop the conflict the per-service notices carried (2026-12-16).
#[test]
fn dq_021_summary_names_conflicting_calendar_dates() {
    let summary = |cd: &'static [u8]| {
        let mut files = base_files();
        files.retain(|(n, _)| *n != "calendar_dates.txt");
        files.push(("calendar_dates.txt", cd));
        let ValidateResult::Ok(vr) = run(&files) else {
            panic!("fatal")
        };
        vr.notices
            .iter()
            .find(|n| n.rule_id == "DQ_021" && n.file.as_deref() == Some("calendar_dates.txt"))
            .expect("DQ_021 on calendar_dates.txt")
            .clone()
    };
    static CONFLICT: &[u8] = b"service_id,date,exception_type\nSVC1,20260601,1\nSVC1,20260601,2\nSVC1,20260602,1\nSVC1,20260602,1\n";
    let n = summary(CONFLICT);
    assert_eq!(
        n.message,
        "Repeated dates in calendar_dates.txt: 2 (services affected: 1). Dates written as both added (exception_type 1) and removed (2), so whether the service runs that day is undefined: 1."
    );
    assert_eq!(n.details.as_ref().and_then(|d| d.get("conflicting_dates")).map(String::as_str), Some("1"));
    // The number stays the services: the planner card and JSON readers use it.
    assert_eq!(n.observed_value.as_deref(), Some("1"));
    // French and Japanese name the undefined date too.
    for lang in [gtfs_core::i18n::Lang::Fr, gtfs_core::i18n::Lang::Ja] {
        let mut other = n.clone();
        gtfs_core::i18n::Translator::new(lang).unwrap().unwrap().translate(&mut other);
        assert!(other.message.contains("exception_type 1") && !other.message.contains('{'), "{}", other.message);
    }
    let tr = gtfs_core::i18n::Translator::new(gtfs_core::i18n::Lang::Tr).unwrap().unwrap();
    let mut turkish = n;
    tr.translate(&mut turkish);
    assert!(
        turkish.message.starts_with("calendar_dates.txt içinde birden çok kez yazılmış tarih: 2 (etkilenen hizmet: 1). Hem eklenmiş"),
        "{}",
        turkish.message
    );
    static SAME: &[u8] = b"service_id,date,exception_type\nSVC1,20260602,1\nSVC1,20260602,1\n";
    let plain = summary(SAME);
    assert_eq!(plain.message, "Repeated dates in calendar_dates.txt: 1 (services affected: 1).");
    assert!(plain.details.as_ref().and_then(|d| d.get("conflicting_dates")).is_none());
}

/// DQ_018 keeps every all-caps stop_headsign row and both all-caps fields of one route; with
/// Entity dedup the rows (no entity id) collapsed into one finding (2026-11-18).
#[test]
fn dq_018_keeps_each_stop_headsign_row_and_each_route_field() {
    static ROUTES_CAPS: &[u8] =
        b"route_id,agency_id,route_short_name,route_long_name,route_desc,route_type\n\
R1,1,101,MERKEZ OTOGAR HATTI,EKSPRES SERVIS HATTI,3\n";
    static ST_CAPS: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n\
T1,08:00:00,08:00:00,S1,1,MERKEZ OTOGAR\nT1,08:10:00,08:10:00,S2,2,SANAYI SITESI\n";
    let mut files = base_files();
    files.retain(|(n, _)| !matches!(*n, "routes.txt" | "stop_times.txt"));
    files.extend([("routes.txt", ROUTES_CAPS), ("stop_times.txt", ST_CAPS)]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let fields: Vec<&str> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "DQ_018")
        .filter_map(|n| n.field.as_deref())
        .collect();
    assert_eq!(
        fields.iter().filter(|f| **f == "stop_headsign").count(),
        2,
        "{fields:?}"
    );
    assert!(
        fields.contains(&"route_long_name") && fields.contains(&"route_desc"),
        "{fields:?}"
    );
}

/// STM_042 is one finding per distinct stop_headsign value; the earliest row is kept and carries
/// the row and trip counts and instance_count (2026-11-18).
#[test]
fn stm_042_groups_rows_by_headsign_value() {
    static TRIPS2: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\nR1,SVC1,T2\n";
    static ST_HS: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n\
T1,08:00:00,08:00:00,S1,1,Merkez*Gar\nT1,08:10:00,08:10:00,S2,2,Merkez*Gar\n\
T2,09:00:00,09:00:00,S1,1,Merkez*Gar\nT2,09:10:00,09:10:00,S2,2,Otogar!\n";
    let mut files = base_files();
    files.retain(|(n, _)| !matches!(*n, "trips.txt" | "stop_times.txt"));
    files.extend([("trips.txt", TRIPS2), ("stop_times.txt", ST_HS)]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let mut hits: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "STM_042")
        .collect();
    hits.sort_by_key(|n| n.line);
    assert_eq!(hits.len(), 2, "one per headsign value");
    let d = hits[0].details.as_ref().unwrap();
    assert_eq!(hits[0].line, Some(2));
    assert_eq!(d.get("row_count").map(String::as_str), Some("3"));
    assert_eq!(d.get("trip_count").map(String::as_str), Some("2"));
    assert_eq!(d.get("instance_count").map(String::as_str), Some("3"));
    assert_eq!(
        hits[1]
            .details
            .as_ref()
            .unwrap()
            .get("row_count")
            .map(String::as_str),
        Some("1")
    );
}

/// SHP_017 counts every trip that shares a (shape, stop) conflict instead of dropping the
/// repeats: the finding carries conflict_trip_count and conflict_example_trips (2026-11-18).
#[test]
fn shp_017_counts_the_trips_that_share_a_conflict() {
    static SHAPES: &[u8] = b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
SH1,40.0,40.0,1\nSH1,40.0,40.1,2\nSH1,40.0,40.2,3\nSH1,40.0,40.3,4\n";
    static STOPS3: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
S1,Stop1,40.0,40.0\nS2,Stop2,40.0,40.2\nS3,Stop3,40.0,40.05\n";
    static TRIPS2: &[u8] =
        b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,SH1\nR1,SVC1,T2,SH1\n";
    static ST2: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT1,08:20:00,08:20:00,S3,3\n\
T2,09:00:00,09:00:00,S1,1\nT2,09:10:00,09:10:00,S2,2\nT2,09:20:00,09:20:00,S3,3\n";
    let mut files = base_files();
    files.retain(|(n, _)| !matches!(*n, "stops.txt" | "trips.txt" | "stop_times.txt"));
    files.extend([
        ("shapes.txt", SHAPES),
        ("stops.txt", STOPS3),
        ("trips.txt", TRIPS2),
        ("stop_times.txt", ST2),
    ]);
    let ValidateResult::Ok(vr) = run(&files) else {
        panic!("fatal")
    };
    let hits: Vec<_> = vr
        .notices
        .iter()
        .filter(|n| n.rule_id == "SHP_017")
        .collect();
    assert_eq!(hits.len(), 1, "{hits:?}");
    let d = hits[0].details.as_ref().expect("details");
    assert_eq!(d.get("conflict_trip_count").map(String::as_str), Some("2"));
    assert_eq!(d.get("conflict_example_trips").map(String::as_str), Some("T1,T2"));
}

#[test]
fn shp_025_is_one_finding_per_shape_with_its_trip_count() {
    // Three trips on SA and one on SB run past their shape's length: two findings, not four.
    // The first trip in file order is the example; `instance_count` keeps the score per trip.
    static STOPS: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon\n\
          S1,One,41.0,29.0\nS2,Two,41.01,29.0\n";
    static ROUTES: &[u8] = b"route_id,agency_id,route_short_name,route_type\nR1,1,10,3\n";
    static TRIPS: &[u8] = b"route_id,service_id,trip_id,shape_id\n\
          R1,SVC1,T3,SA\nR1,SVC1,T1,SA\nR1,SVC1,T2,SA\nR1,SVC1,T9,SB\nR1,SVC1,T5,SA\n";
    static TIMES: &[u8] =
        b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
          T1,08:00:00,08:00:00,S1,1,0\nT1,08:05:00,08:05:00,S2,2,2500\n\
          T2,09:00:00,09:00:00,S1,1,0\nT2,09:05:00,09:05:00,S2,2,2500\n\
          T3,10:00:00,10:00:00,S1,1,0\nT3,10:05:00,10:05:00,S2,2,2500\n\
          T5,11:00:00,11:00:00,S1,1,0\nT5,11:05:00,11:05:00,S2,2,900\n\
          T9,12:00:00,12:00:00,S1,1,0\nT9,12:05:00,12:05:00,S2,2,2500\n";
    static SHAPES: &[u8] =
        b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
          SA,41.0,29.0,1,0\nSA,41.01,29.0,2,1000\n\
          SB,41.0,29.0,1,0\nSB,41.01,29.0,2,1000\n";
    let files: Vec<(&str, &[u8])> = vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", ROUTES),
        ("trips.txt", TRIPS),
        ("stop_times.txt", TIMES),
        ("calendar.txt", CALENDAR),
        ("shapes.txt", SHAPES),
    ];
    let vr = match run(&files) {
        ValidateResult::Ok(vr) => vr,
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    };
    let hits: Vec<_> = vr.notices.iter().filter(|n| n.rule_id == "SHP_025").collect();
    assert_eq!(hits.len(), 2, "one finding per shape: {hits:?}");
    let sa = hits
        .iter()
        .find(|n| n.details.as_ref().and_then(|d| d.get("shape_id")).map(String::as_str) == Some("SA"))
        .expect("SA finding");
    let d = sa.details.as_ref().unwrap();
    assert_eq!(sa.entity_id.as_deref(), Some("T3"), "first trip in file order");
    assert_eq!(d.get("affected_trip_count").map(String::as_str), Some("3"));
    assert_eq!(d.get("instance_count").map(String::as_str), Some("3"));
    assert_eq!(d.get("example_trips").map(String::as_str), Some("T3, T1, T2"));
    let sb = hits.iter().find(|n| n.entity_id.as_deref() == Some("T9")).expect("SB finding");
    assert_eq!(
        sb.details.as_ref().unwrap().get("affected_trip_count").map(String::as_str),
        Some("1")
    );
}

/// A header without trip_id left the parallel reader without a place to cut, and it read nothing.
#[test]
fn stop_times_without_trip_id_column_is_not_called_empty() {
    let body = String::from_utf8(STOP_TIMES.to_vec()).unwrap().replacen("trip_id", "tripid", 1);
    let mut files = base_files();
    files.retain(|(n, _)| *n != "stop_times.txt");
    files.push(("stop_times.txt", body.as_bytes()));
    let ValidateResult::Ok(r) = validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) else {
        panic!("fatal")
    };
    assert!(r.notices.iter().any(|n| n.rule_id == "ARC_011"));
    for rule in ["ARC_035", "DQ_009"] {
        assert!(!r.notices.iter().any(|n| n.rule_id == rule), "{rule}");
    }
}

/// A byte order mark followed by a blank line was taken for the header row of a streamed file.
#[test]
fn blank_line_after_the_byte_order_mark_is_not_the_header() {
    let shapes: &[u8] = b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nSH1,41.0,29.0,1\nSH1,41.1,29.1,2\n";
    let dates: &[u8] = b"service_id,date,exception_type\nSVC1,20260704,2\n";
    for name in ["trips.txt", "stop_times.txt", "shapes.txt", "calendar_dates.txt"] {
        let mut files = base_files();
        files.push(("shapes.txt", shapes));
        files.push(("calendar_dates.txt", dates));
        let mut body = b"\xEF\xBB\xBF\n".to_vec();
        for (n, content) in &files {
            if *n == name {
                body.extend_from_slice(content);
            }
        }
        for file in &mut files {
            if file.0 == name {
                file.1 = &body;
            }
        }
        let ValidateResult::Ok(r) = validate_bytes(&make_zip(&files), &ValidatorConfig::default(), TODAY) else {
            panic!("fatal")
        };
        assert!(!r.notices.iter().any(|n| n.rule_id == "ARC_034"), "{name}");
    }
}

/// A repeated trip_id put one trip into several blocks: the block shown changed from run to run,
/// and two rows of one trip were reported as overlapping each other.
#[test]
fn trp022_with_a_repeated_trip_id_is_stable_and_never_compares_a_trip_with_itself() {
    let mut trips = String::from("route_id,service_id,trip_id,block_id\n");
    let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    // Not the same times: an exact copy is TRP_036's finding.
    for (trip, end) in [("T1", 10), ("T2", 11)] {
        times += &format!("{trip},08:00:00,08:00:00,S1,1\n{trip},08:{end}:00,08:{end}:00,S2,2\n");
    }
    for block in 10..30 {
        trips += &format!("R1,SVC1,T1,B{block}\nR1,SVC1,T2,B{block}\n");
    }
    trips += "R1,SVC1,T1,A0\nR1,SVC1,T1,A0\n";
    let mut files = base_files();
    files.retain(|(n, _)| !matches!(*n, "trips.txt" | "stop_times.txt"));
    files.push(("trips.txt", trips.as_bytes()));
    files.push(("stop_times.txt", times.as_bytes()));
    let zip = make_zip(&files);
    for _ in 0..8 {
        let ValidateResult::Ok(r) = validate_bytes(&zip, &ValidatorConfig::default(), TODAY) else {
            panic!("fatal")
        };
        let found: Vec<_> = r.notices.iter().filter(|n| n.rule_id == "TRP_022").collect();
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("'B10'"), "{}", found[0].message);
        assert_eq!(found[0].observed_value.as_deref(), Some("T1 / T2"));
    }
}

/// A trip written twice keeps its block, so the copy also "overlapped" it: TRP_036 already reports
/// copies, once for the feed. Real overlaps stay, and so do copies TRP_036 does not report.
#[test]
fn trp022_leaves_exact_copies_to_trp036() {
    // A and A2 are copies, B overlaps both. P and P2 are copies whose only shared day is past.
    // S and S2 differ by a minute.
    let trips = b"route_id,service_id,trip_id,block_id\nR1,SVC1,A,1\nR1,SVC1,A2,1\nR1,SVC1,B,1\n\
        R1,SVC1,C,2\nR1,SVC1,C2,2\nR1,PAST,P,3\nR1,PAST,P2,3\nR1,SVC1,S,4\nR1,SVC1,S2,4\n";
    let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    for (trip, from, to) in [
        ("A", 10, 40), ("A2", 10, 40), ("B", 30, 50), ("C", 10, 40), ("C2", 10, 40),
        ("P", 10, 40), ("P2", 10, 40), ("S", 10, 40), ("S2", 10, 41),
    ] {
        times += &format!("{trip},08:{from}:00,08:{from}:00,S1,1\n{trip},08:{to}:00,08:{to}:00,S2,2\n");
    }
    let dates = b"service_id,date,exception_type\nPAST,20250106,1\n";
    let mut files = base_files();
    files.retain(|(n, _)| !matches!(*n, "trips.txt" | "stop_times.txt" | "calendar_dates.txt"));
    files.push(("trips.txt", trips));
    files.push(("stop_times.txt", times.as_bytes()));
    files.push(("calendar_dates.txt", dates));
    let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
    let of = |rule: &str| -> Vec<&str> {
        let of_rule = r.notices.iter().filter(|n| n.rule_id == rule);
        of_rule.filter_map(|n| n.observed_value.as_deref()).collect()
    };
    let mut overlaps = of("TRP_022");
    overlaps.sort_unstable();
    assert_eq!(overlaps, ["A / B", "A2 / B", "P / P2", "S / S2"]);
    assert_eq!(of("TRP_036"), ["4"], "A2, C, C2 and S repeat A");
}

/// A stop at 0,0 is reported by GEO_016. In one feed 1,154 such stops were also "9,690 km away
/// from the shape" twice, by GEO_009 and SHP_024.
#[test]
fn shape_distance_checks_skip_a_stop_at_zero_zero() {
    let found = |place: &str| -> Vec<(String, String)> {
        let stops = format!(
            "stop_id,stop_name,stop_lat,stop_lon\nA,Alpha,51.500,0.000\nBAD,Beta,{place}\n\
             C,Gamma,51.520,0.000\nFAR,Delta,51.530,0.020\n"
        );
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "stops.txt" | "trips.txt" | "stop_times.txt"));
        files.push(("stops.txt", stops.as_bytes()));
        files.push(("trips.txt", b"route_id,service_id,trip_id,shape_id\nR1,SVC1,T1,H1\n"));
        files.push(("shapes.txt", b"shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n\
            H1,51.500,0.000,1,0\nH1,51.510,0.000,2,1.11\nH1,51.520,0.000,3,2.22\nH1,51.530,0.000,4,3.33\n"));
        files.push(("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n\
            T1,08:00:00,08:00:00,A,1,0\nT1,08:05:00,08:05:00,BAD,2,1.11\n\
            T1,08:10:00,08:10:00,C,3,2.22\nT1,08:15:00,08:15:00,FAR,4,3.33\n"));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        let mut rules: Vec<(String, String)> = r
            .notices
            .iter()
            .filter(|n| ["GEO_009", "SHP_024", "GEO_016"].contains(&n.rule_id.as_ref()))
            .map(|n| (n.rule_id.to_string(), n.entity_id.clone().unwrap_or_default().to_string()))
            .collect();
        rules.sort();
        rules
    };
    let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter().map(|(r, s)| (r.to_string(), s.to_string())).collect()
    };
    // The stop that really is off the line stays, whatever the other one is.
    let far_only = pairs(&[("GEO_009", "FAR"), ("GEO_016", "BAD"), ("SHP_024", "FAR")]);
    for placeholder in ["0,0", "0.05,-0.05"] {
        assert_eq!(found(placeholder), far_only, "stop at {placeholder}");
    }
    // Any other wrong place is measured, also on the equator or the zero meridian.
    let both =
        pairs(&[("GEO_009", "BAD"), ("GEO_009", "FAR"), ("SHP_024", "BAD"), ("SHP_024", "FAR")]);
    for wrong in ["3.5,0.05", "0.05,3.5", "0.2,0.01", "0.01,0.2"] {
        assert_eq!(found(wrong), both, "stop at {wrong}");
    }
}

/// A stop at 0,0 is reported by GEO_016. In one feed 2,409 such stops also gave 7,852 of 7,999
/// "physically impossible" legs of some 5,800 km, with the advice to check the times.
#[test]
fn speed_checks_do_not_measure_to_a_stop_at_zero_zero() {
    const SPEED: [&str; 5] = ["STM_012", "STM_014", "OPR_008", "STM_026", "STM_061"];
    // Four trips in London, near longitude 0, that call at the stops BAD and BAD2.
    let found = |bad: &str, bad2: &str| -> Vec<String> {
        let stops = format!(
            "stop_id,stop_name,stop_lat,stop_lon\nA,Alpha,51.500,-0.050\nB,Beta,51.510,-0.040\n\
             C,Gamma,51.520,0.030\nD,Delta,51.530,0.040\nBAD,Epsilon,{bad}\nBAD2,Zeta,{bad2}\n"
        );
        let mut trips = String::from("route_id,service_id,trip_id\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        for (trip, rows) in [
            // Minutes to and from the stop: over 700 km/h.
            ("T1", "A 08:00:00,B 08:02:00,BAD 08:06:00,C 08:10:00,D 08:12:00"),
            // Twelve hours each way: some 480 km/h.
            ("T2", "A 04:00:00,BAD 16:00:00,D 28:00:00"),
            // The stop ends a stretch whose other stops have no times, or lies inside one.
            ("T3", "A 09:00:00,B ,BAD 09:10:00"),
            ("T4", "A 10:00:00,BAD ,D 10:30:00,BAD 11:00:00,BAD2 11:05:00"),
        ] {
            trips += &format!("R1,SVC1,{trip}\n");
            for (i, row) in rows.split(',').enumerate() {
                let (stop, time) = row.split_once(' ').unwrap();
                times += &format!("{trip},{time},{time},{stop},{i}\n");
            }
        }
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "stops.txt" | "trips.txt" | "stop_times.txt"));
        files.push(("stops.txt", stops.as_bytes()));
        files.push(("trips.txt", trips.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r.notices.iter().map(|n| n.rule_id.to_string()).collect()
    };
    let has = |rules: &[String], id: &str| rules.iter().any(|r| r == id);

    let placeholder = found("0,0", "0,0");
    for rule in SPEED {
        assert!(!has(&placeholder, rule), "{rule} measured to 0,0");
    }
    assert_eq!(placeholder.iter().filter(|r| *r == "GEO_016").count(), 2);
    // Two different stops at one place are still named.
    assert!(has(&placeholder, "STM_021"));
    let near = found("0.05,0.05", "0,0");
    assert!(!has(&near, "STM_021"));
    for rule in SPEED {
        assert!(!has(&near, rule), "{rule} measured to a stop near 0,0");
    }

    // Any other wrong place is still measured, also on the equator or the zero meridian.
    for wrong in ["10,10", "0.2,0.01", "0.01,0.2"] {
        let rules = found(wrong, wrong);
        for rule in SPEED {
            assert!(has(&rules, rule), "{rule} is missing for a stop at {wrong}");
        }
    }
    // With the stop in its real place nothing is wrong.
    assert!(!has(&found("51.525,0.035", "51.526,0.036"), "STM_012"));
}

/// Stops a few hundred metres apart are often given the same minute: 101 of the 107 findings of
/// one feed were such trips, like 167 m in "0 seconds".
#[test]
fn stm029_accepts_a_short_hop_at_a_possible_speed() {
    // One trip from 08:00 to `end` along stops at these metres north of the first ("" = no place).
    let found = |start: &str, end: &str, metres: &[&str]| -> usize {
        let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        for (i, m) in metres.iter().enumerate() {
            let place = m.parse::<f64>().map(|m| format!("{:.6},29.0", 41.0 + m / 111_195.0));
            stops += &format!("P{i},Place {i},{}\n", place.unwrap_or_else(|_| ",".into()));
            let time = if i == 0 { start } else if i + 1 == metres.len() { end } else { "" };
            times += &format!("T1,{time},{time},P{i},{i}\n");
        }
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "stops.txt" | "stop_times.txt"));
        files.push(("stops.txt", stops.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r.notices.iter().filter(|n| n.rule_id == "STM_029").count()
    };
    // The same minute may hide up to a minute: 833 m at 50 km/h.
    assert_eq!(found("08:00:00", "08:00:00", &["0", "820"]), 0);
    assert_eq!(found("08:00:00", "08:00:00", &["0", "850"]), 1);
    // Times with seconds are exact: 417 m in 30 seconds.
    assert_eq!(found("08:00:00", "08:00:30", &["0", "410"]), 0);
    assert_eq!(found("08:00:00", "08:00:30", &["0", "430"]), 1);
    assert_eq!(found("08:00:30", "08:01:00", &["0", "430"]), 1);
    assert_eq!(found("08:00:10", "08:00:10", &["0", "100"]), 1);
    // Each stop on the way takes 20 seconds: 556 m are left with one, nothing with three.
    assert_eq!(found("08:00:00", "08:00:00", &["0", "200", "540"]), 0);
    assert_eq!(found("08:00:00", "08:00:00", &["0", "200", "570"]), 1);
    assert_eq!(found("08:00:00", "08:00:00", &["0", "20", "40", "60", "80"]), 1);
    assert_eq!(found("08:00:00", "08:00:00", &["0", "20", "40", "60", "80", "100"]), 1);
    // The way along the stops counts, not the distance between the ends.
    assert_eq!(found("08:00:00", "08:00:00", &["0", "400", "60"]), 1);
    // Under 50 m there is no trip, and a stop without a place cannot be judged.
    assert_eq!(found("08:00:00", "08:00:00", &["0", "45"]), 1);
    assert_eq!(found("08:00:00", "08:00:00", &["0", "55"]), 0);
    assert_eq!(found("08:00:00", "08:00:00", &["0", "", "300"]), 1);
}

/// All 3,075 shapes of one feed carry the distance 0 at every point: one empty column, not 3,075
/// faults.
#[test]
fn shp028_is_one_finding_when_the_distance_column_is_not_filled_in() {
    // One shape per entry, with the distances of its three points; routes of agency 1, 2, 1, 2 …
    let run_with = |shapes: &[[&str; 3]]| {
        let mut trips = String::from("route_id,service_id,trip_id,shape_id\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        let mut points = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n");
        for (i, dists) in shapes.iter().enumerate() {
            trips += &format!("R{},SVC1,T{i},H{i}\n", i % 2 + 1);
            times += &format!("T{i},08:00:00,08:00:00,S1,1\nT{i},08:30:00,08:30:00,S2,2\n");
            for (k, dist) in dists.iter().enumerate() {
                points += &format!("H{i},41.0{k},29.0{k},{k},{dist}\n");
            }
        }
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "agency.txt" | "routes.txt" | "trips.txt" | "stop_times.txt"));
        files.push(("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n\
            1,One,http://one.example,UTC\n2,Two,http://two.example,UTC\n3,Three,http://three.example,UTC\n"));
        files.push(("routes.txt", b"route_id,agency_id,route_short_name,route_type\nR1,1,1,3\nR2,2,2,3\nR3,3,3,3\n"));
        files.push(("trips.txt", trips.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        files.push(("shapes.txt", points.as_bytes()));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r
    };
    let of = |r: &gtfs_core::ValidationResult| -> Vec<gtfs_core::Notice> {
        r.notices.iter().filter(|n| n.rule_id == "SHP_028").cloned().collect()
    };

    // 18 of 20 shapes have one value: 90% is the limit. H0 stands still in one place only.
    let mut shapes = [["0", "0", "0"]; 20];
    (shapes[0], shapes[1], shapes[2]) = (["0", "0", "900"], ["0", "800", "1600"], ["7.5", "7.5", "7.5"]);
    let r = run_with(&shapes);
    let found = of(&r);
    assert_eq!(found.len(), 2);
    let own: Vec<_> = found.iter().filter_map(|n| n.entity_id.as_deref()).collect();
    assert_eq!(own, ["H0"], "a shape with other distances keeps its finding");
    // "Must increase": the shape and the summary both block publication.
    assert!(found.iter().all(|n| r.reports.r1.blocker_notice_ids.contains(&n.id)));
    let n = found.iter().find(|n| n.entity_id.is_none()).unwrap();
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!((n.scope_key.as_deref(), n.line, n.observed_value.as_deref()), (None, None, Some("18")));
    assert_eq!(
        n.message.to_string(),
        "In 18 of 20 shapes, shape_dist_traveled has the same value at every point (e.g. shape \
         'H2': 7.5); the column does not look filled in."
    );
    assert!(n.remediation.starts_with("Write the distance along the shape"), "{}", n.remediation);
    for (key, value) in [
        ("message_variant", "feed_summary"), ("affected_shapes", "18"), ("total_shapes", "20"),
        ("instance_count", "18"), ("example_shape_id", "H2"), ("dist", "7.5"),
        ("example_0_shape_id", "H2"), ("example_0_routes", "R1"), ("example_0_example_trip_id", "T2"),
    ] {
        assert_eq!(detail(n, key).as_deref(), Some(value), "{key}");
    }
    // Listed under the two agencies with such shapes, not under the third.
    let at = r.notices.iter().position(|n| n.rule_id == "SHP_028" && n.entity_id.is_none()).unwrap() as u32;
    let breakdown = &r.agency_breakdown;
    let listed: Vec<bool> =
        breakdown.agency_notice_indices.iter().map(|indices| indices.contains(&at)).collect();
    assert_eq!((breakdown.agencies.len(), listed), (3, vec![true, true, false]));

    // One such shape less, though every finding is still there, and five shapes in all are listed
    // one by one; six are not.
    shapes[3] = ["0", "0", "900"];
    let found = of(&run_with(&shapes));
    assert_eq!(found.len(), 19);
    assert!(found.iter().all(|n| n.entity_id.is_some()));
    assert_eq!(of(&run_with(&[["0", "0", "0"]; 5])).len(), 5);
    assert_eq!(of(&run_with(&[["0", "0", "0"]; 6])).len(), 1);
    // Points without a distance do not count as another value.
    assert_eq!(of(&run_with(&[["0", "0", ""]; 6])).len(), 1);
}

/// Kilometres with two decimals (10 m steps) give neighbouring points one value: one coarse
/// column, not 13,143 faults.
#[test]
fn shp028_is_one_finding_when_the_distances_are_rounded() {
    // One shape per entry: its points every `gap` metres north, distances in km with two decimals,
    // and optionally a pair 60 m apart that shares a value.
    let run_with = |shapes: &[(f64, bool)], decimals: usize| {
        let mut trips = String::from("route_id,service_id,trip_id,shape_id\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        let mut points = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n");
        for (i, &(gap, stall)) in shapes.iter().enumerate() {
            trips += &format!("R1,SVC1,T{i:02},H{i:02}\n");
            times += &format!("T{i:02},08:00:00,08:00:00,S1,1\nT{i:02},08:30:00,08:30:00,S2,2\n");
            let (mut m, mut written) = (0.0, 0.0);
            let mut rows = Vec::new();
            for k in 0..60 {
                if k > 0 {
                    let jump = stall && k == 30;
                    m += if jump { 60.0 } else { gap };
                    written = if jump { written } else { m / 1000.0 };
                }
                rows.push(format!("H{i:02},{:.7},29.0,{k},{written:.decimals$}\n", 41.0 + m / 111_194.9));
            }
            // The sequence gives the order, not the file.
            rows.reverse();
            points += &rows.concat();
        }
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "trips.txt" | "stop_times.txt"));
        files.push(("trips.txt", trips.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        files.push(("shapes.txt", points.as_bytes()));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r.notices.iter().filter(|n| n.rule_id == "SHP_028").cloned().collect::<Vec<_>>()
    };

    // Ten findings, nine of them explained by the step: 90% is the limit. H00 also stands still
    // over 60 m; H10 has points 40 m apart and no finding.
    let mut shapes = vec![(6.0, false); 11];
    (shapes[0], shapes[10]) = ((6.0, true), (40.0, false));
    let found = run_with(&shapes, 2);
    let own: Vec<_> = found.iter().filter_map(|n| n.entity_id.as_deref()).collect();
    assert_eq!((found.len(), own), (2, vec!["H00"]), "a real standstill keeps its finding");
    assert!(found.iter().all(|n| n.severity == gtfs_core::Severity::Kritik), "rounding is no excuse");
    let n = found.iter().find(|n| n.entity_id.is_none()).unwrap();
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!((n.scope_key.as_deref(), n.line, n.observed_value.as_deref()), (None, None, Some("9")));
    assert_eq!(
        n.message.to_string(),
        "shape_dist_traveled is written in steps of 0.01 (about 10 m), so neighbouring points share \
         a value in 9 of 11 shapes (e.g. shape 'H01')."
    );
    assert!(n.remediation.contains("more decimals"), "{}", n.remediation);
    for (key, value) in [
        ("message_variant", "rounded_distances"), ("affected_shapes", "9"), ("total_shapes", "11"),
        ("step", "0.01"), ("step_m", "10"), ("instance_count", "9"), ("example_shape_id", "H01"),
        ("example_0_shape_id", "H01"), ("example_0_example_trip_id", "T01"),
    ] {
        assert_eq!(detail(n, key).as_deref(), Some(value), "{key}");
    }

    // One more standstill: 8 of 10 is too few, all are listed. So are five; six are not.
    shapes[1] = (6.0, true);
    assert_eq!(run_with(&shapes, 2).len(), 10);
    assert_eq!(run_with(&[(6.0, false); 5], 2).len(), 5);
    assert_eq!(run_with(&[(6.0, false); 6], 2).len(), 1);
    // With metre steps the points grow, and a standstill is a fault of its own.
    let found = run_with(&[(6.0, true); 6], 3);
    assert!(found.len() == 6 && found.iter().all(|n| n.entity_id.is_some()));
}

/// All shapes of one feed lay in the Atlantic and its stops in Milan: one wrong conversion, not
/// 6,289 findings about stops and lines.
#[test]
fn shp012_is_one_finding_when_the_shapes_are_far_from_every_stop() {
    // One shape per entry, moved south by so many degrees; an unused shape is always far away.
    let run_with = |shapes: &[f64]| {
        let mut trips = String::from("route_id,service_id,trip_id,shape_id\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        let mut points = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nUNUSED,1,1,1\nUNUSED,1.1,1,2\n");
        for (i, south) in shapes.iter().enumerate() {
            trips += &format!("R1,SVC1,T{i:02},H{i:02}\n");
            // Trip 0 has stops of its own, at the places of the others.
            let (a, b) = if i == 0 { ("C", "D") } else { ("A", "B") };
            times += &format!("T{i:02},08:00:00,08:00:00,{a},1\nT{i:02},08:30:00,08:30:00,{b},2\n");
            points += &format!("H{i:02},{},29.0,1\nH{i:02},{},29.0,2\n", 41.0 - south, 41.1 - south);
        }
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "stops.txt" | "trips.txt" | "stop_times.txt"));
        // A stop at 0,0 does not stretch the area of the stops to the shapes.
        files.push(("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\nA,Alpha,41.0,29.0\nB,Beta,41.1,29.0\nC,Gamma,41.0,29.0\nD,Delta,41.1,29.0\nZ,Zero,0,0\n"));
        files.push(("trips.txt", trips.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        files.push(("shapes.txt", points.as_bytes()));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r
    };
    let count = |r: &gtfs_core::ValidationResult, rule: &str| r.notices.iter().filter(|n| n.rule_id == rule).count();

    // 18 of 20 used shapes: 90% is the limit. H00 is 33 km off: badly drawn, not misplaced.
    let mut shapes = [20.0; 20];
    (shapes[0], shapes[1]) = (0.3, 0.0);
    let r = run_with(&shapes);
    let found: Vec<_> = r.notices.iter().filter(|n| n.rule_id == "SHP_012").collect();
    let own: Vec<_> = found.iter().filter_map(|n| n.entity_id.as_deref()).collect();
    assert_eq!((found.len(), own), (2, vec!["H00"]));
    let n = found.iter().find(|n| n.entity_id.is_none()).unwrap();
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!((n.scope_key.as_deref(), n.line, n.observed_value.as_deref()), (None, None, Some("18")));
    assert_eq!(
        n.message.to_string(),
        "18 of the 20 shapes that trips use lie at least 2213 km from every stop (e.g. shape 'H02'); \
         the coordinates in shapes.txt look wrongly converted."
    );
    assert!(n.remediation.contains("WGS84"), "{}", n.remediation);
    for (key, value) in [
        ("message_variant", "feed_summary"), ("affected_shapes", "18"), ("total_shapes", "20"),
        ("nearest_km", "2213"), ("instance_count", "18"), ("example_shape_id", "H02"),
        ("example_0_shape_id", "H02"), ("trip_id", "T02"),
    ] {
        assert_eq!(detail(n, key).as_deref(), Some(value), "{key}");
    }
    // The same shapes seen from the stops and from the line's ends go; those of H00 stay.
    for rule in ["GEO_009", "SHP_014"] {
        for n in r.notices.iter().filter(|n| n.rule_id == rule) {
            let shape = if rule == "GEO_009" { detail(n, "shape_id") } else { n.entity_id.as_deref().map(str::to_string) };
            assert_eq!(shape.as_deref(), Some("H00"), "{rule}");
        }
    }
    assert_eq!((count(&r, "GEO_009"), count(&r, "SHP_014")), (2, 1));
    let all = run_with(&[20.0; 6]);
    assert_eq!((count(&all, "SHP_012"), count(&all, "GEO_009"), count(&all, "SHP_014")), (1, 0, 0));

    // 17 of 20, five in all, or a shift of less than 100 km: listed one by one, with the others.
    shapes[2] = 0.0;
    let r = run_with(&shapes);
    assert_eq!(count(&r, "SHP_012"), 18);
    assert_eq!((count(&r, "GEO_009"), count(&r, "SHP_014")), (2, 18));
    let five = run_with(&[20.0; 5]);
    assert_eq!((count(&five, "SHP_012"), count(&five, "GEO_009")), (5, 4));
    assert_eq!(count(&run_with(&[0.9; 6]), "SHP_012"), 6);
    assert_eq!(count(&run_with(&[1.1; 6]), "SHP_012"), 1);
}

/// shapes.txt of one feed has no distance column: one gap, not 6,241 findings.
#[test]
fn shp030_is_one_finding_when_the_shapes_have_no_distances() {
    // One shape per entry with the distances of its two points, and how many of its trips write
    // distances; routes of agency 1, 2, 1, 2 …
    let run_with = |shapes: &[([&str; 2], usize)], column: bool| {
        let mut trips = String::from("route_id,service_id,trip_id,shape_id\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n");
        let mut points = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence");
        points += if column { ",shape_dist_traveled\n" } else { "\n" };
        for (i, (dists, with_distance)) in shapes.iter().enumerate() {
            for t in 0..2 {
                let last = if t < *with_distance { "9" } else { "" };
                trips += &format!("R{},SVC1,T{i:02}_{t},H{i:02}\n", i % 2 + 1);
                times += &format!("T{i:02}_{t},08:00:00,08:00:00,S1,1,\nT{i:02}_{t},08:30:00,08:30:00,S2,2,{last}\n");
            }
            for (k, dist) in dists.iter().enumerate() {
                points += &format!("H{i:02},41.0{k},29.0{k},{k}");
                points += &if column { format!(",{dist}\n") } else { "\n".into() };
            }
        }
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "agency.txt" | "routes.txt" | "trips.txt" | "stop_times.txt"));
        files.push(("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n\
            1,One,http://one.example,UTC\n2,Two,http://two.example,UTC\n3,Three,http://three.example,UTC\n"));
        files.push(("routes.txt", b"route_id,agency_id,route_short_name,route_type\nR1,1,1,3\nR2,2,2,3\nR3,3,3,3\n"));
        files.push(("trips.txt", trips.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        files.push(("shapes.txt", points.as_bytes()));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r
    };
    let of = |r: &gtfs_core::ValidationResult| -> Vec<gtfs_core::Notice> {
        r.notices.iter().filter(|n| n.rule_id == "SHP_030").cloned().collect()
    };

    // 18 of 20 shapes are empty: 90% is the limit. H00 lacks one distance, H01 none; no trip on
    // H02 writes a distance.
    let mut shapes = [(["", ""], 2); 20];
    (shapes[0], shapes[1], shapes[2], shapes[3]) = ((["0", ""], 2), (["0", "9"], 2), (["", ""], 0), (["", ""], 1));
    let r = run_with(&shapes, true);
    let found = of(&r);
    assert_eq!(found.len(), 2);
    let own: Vec<_> = found.iter().filter_map(|n| n.entity_id.as_deref()).collect();
    assert_eq!(own, ["H00"], "a shape with some distances keeps its finding");
    let n = found.iter().find(|n| n.entity_id.is_none()).unwrap();
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!((n.scope_key.as_deref(), n.line, n.observed_value.as_deref()), (None, None, Some("17")));
    assert_eq!(
        n.message.to_string(),
        "18 of 20 shapes have no shape_dist_traveled in shapes.txt, but 33 trips on 17 of them use \
         it in stop_times.txt (e.g. shape 'H03')."
    );
    assert!(n.remediation.starts_with("Write shape_dist_traveled in shapes.txt too"), "{}", n.remediation);
    for (key, value) in [
        ("message_variant", "feed_summary"), ("affected_shapes", "17"), ("empty_shapes", "18"),
        ("total_shapes", "20"), ("affected_trips", "33"), ("instance_count", "17"),
        ("example_shape_id", "H03"), ("example_0_shape_id", "H03"), ("example_0_routes", "R2"),
        ("representative_trip_ids", "T03_0"),
    ] {
        assert_eq!(detail(n, key).as_deref(), Some(value), "{key}");
    }
    // Listed under the two agencies with such shapes, not under the third.
    let at = r.notices.iter().position(|n| n.rule_id == "SHP_030" && n.entity_id.is_none()).unwrap() as u32;
    let breakdown = &r.agency_breakdown;
    let listed: Vec<bool> =
        breakdown.agency_notice_indices.iter().map(|indices| indices.contains(&at)).collect();
    assert_eq!((breakdown.agencies.len(), listed), (3, vec![true, true, false]));

    // One empty shape less, and five findings, are listed one by one; six are not, also without
    // the column.
    shapes[4] = (["0", ""], 2);
    let found = of(&run_with(&shapes, true));
    assert_eq!(found.len(), 18);
    assert!(found.iter().all(|n| n.entity_id.is_some()));
    for column in [true, false] {
        assert_eq!(of(&run_with(&[(["", ""], 1); 5], column)).len(), 5);
        assert_eq!(of(&run_with(&[(["", ""], 1); 6], column)).len(), 1);
    }
}

/// All 69,843 trips of one feed end at the time they start: one fault, not 69,843.
#[test]
fn stm029_is_one_finding_when_nearly_every_trip_is_too_short() {
    // Seconds each trip takes, for routes of agency 1, 2, 1, 2 …
    let run_with = |seconds: &[u32]| {
        let mut trips = String::from("route_id,service_id,trip_id\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        for (i, secs) in seconds.iter().enumerate() {
            trips += &format!("R{},SVC1,T{i}\n", i % 2 + 1);
            times += &format!("T{i},08:{i:02}:00,08:{i:02}:00,S1,1\nT{i},08:{:02}:{:02},08:59:59,S2,2\n", i as u32 + secs / 60, secs % 60);
        }
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "agency.txt" | "routes.txt" | "trips.txt" | "stop_times.txt"));
        files.push(("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n\
            1,One,http://one.example,UTC\n2,Two,http://two.example,UTC\n3,Three,http://three.example,UTC\n"));
        files.push(("routes.txt", b"route_id,agency_id,route_short_name,route_type\nR1,1,1,3\nR2,2,2,3\nR3,3,3,3\n"));
        files.push(("trips.txt", trips.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r
    };
    let of = |r: &gtfs_core::ValidationResult| -> Vec<gtfs_core::Notice> {
        r.notices.iter().filter(|n| n.rule_id == "STM_029").cloned().collect()
    };

    // 18 of 20 trips are short: 90% is the limit. One of them lasts 59 seconds.
    let mut seconds = [0; 20];
    (seconds[0], seconds[1], seconds[2]) = (600, 60, 59);
    let r = run_with(&seconds);
    let found = of(&r);
    assert_eq!(found.len(), 1);
    let n = &found[0];
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!((n.entity_id.as_deref(), n.scope_key.as_deref(), n.line), (None, None, None));
    assert_eq!(n.observed_value.as_deref(), Some("18"));
    assert_eq!(
        n.message.to_string(),
        "18 of 20 trips take less than 60 seconds from the first to the last stop; 17 of them end \
         at the time they start (e.g. trip 'T2': 08:02:00 → 08:02:59)."
    );
    assert!(n.remediation.starts_with("Give the last stop of each trip"), "{}", n.remediation);
    for (key, value) in [
        ("message_variant", "feed_summary"), ("affected_trips", "18"), ("total_trips", "20"),
        ("same_time_trips", "17"), ("min_seconds", "60"), ("instance_count", "18"),
        ("example_trip_id", "T2"), ("first_stop_id", "S1"), ("last_stop_id", "S2"),
    ] {
        assert_eq!(detail(n, key).as_deref(), Some(value), "{key}");
    }
    // Listed under the two agencies with short trips, not under the third.
    let at = r.notices.iter().position(|n| n.rule_id == "STM_029").unwrap() as u32;
    let breakdown = &r.agency_breakdown;
    let listed: Vec<bool> =
        breakdown.agency_notice_indices.iter().map(|indices| indices.contains(&at)).collect();
    assert_eq!((breakdown.agencies.len(), listed), (3, vec![true, true, false]));

    // One short trip less, and five trips in all, are listed one by one; six are not.
    seconds[3] = 120;
    let found = of(&run_with(&seconds));
    assert_eq!(found.len(), 17);
    assert!(found.iter().all(|n| n.entity_id.is_some() && n.line.is_some()));
    assert_eq!(of(&run_with(&[0; 5])).len(), 5);
    assert_eq!(of(&run_with(&[0; 6])).len(), 1);
}

/// One ship calls at V on its way from F to S, and each pair of docks is a trip of its own: all
/// 7,126 findings of one feed were such ferries. F, V and S are about 7.4 km from each other.
#[test]
fn trp022_accepts_one_sailing_listed_as_several_ferry_trips() {
    // Findings of a block of trips, each a list of (dock, arrival, departure).
    type Call = (&'static str, &'static str, &'static str);
    let found = |route_type: u32, frequencies: &str, trips: &[&[Call]]| -> Vec<String> {
        let routes = format!("route_id,agency_id,route_short_name,route_type\nR1,1,1,{route_type}\n");
        let mut rows = String::from("route_id,service_id,trip_id,block_id\n");
        let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        for (i, calls) in trips.iter().enumerate() {
            rows += &format!("R1,SVC1,T{i},B\n");
            for (n, (stop, arrives, leaves)) in calls.iter().enumerate() {
                times += &format!("T{i},{arrives},{leaves},{stop},{n}\n");
            }
        }
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "routes.txt" | "trips.txt" | "stop_times.txt" | "stops.txt"));
        files.push(("routes.txt", routes.as_bytes()));
        files.push(("trips.txt", rows.as_bytes()));
        files.push(("stop_times.txt", times.as_bytes()));
        files.push(("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\n\
            F,Foot,41.0,29.0\nV,Vale,41.0667,29.0\nS,South,41.0333,29.0766\nX,Nowhere,,\nW,Vale East,41.0667,29.0\n"));
        if !frequencies.is_empty() {
            files.push(("frequencies.txt", frequencies.as_bytes()));
        }
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        r.notices.iter().filter(|n| n.rule_id == "TRP_022").filter_map(|n| n.observed_value.clone()).collect()
    };
    let pair = |x: &[Call], y: &[Call]| found(4, "", &[x, y]).len();
    const FV: &[Call] = &[("F", "08:00:00", "08:00:00"), ("V", "08:20:00", "08:20:00")];
    const FS: &[Call] = &[("F", "08:00:00", "08:00:00"), ("S", "08:40:00", "08:40:00")];
    const VS: &[Call] = &[("V", "08:30:00", "08:30:00"), ("S", "08:40:00", "08:40:00")];

    // The same departure, the same arrival, and a call between the ends of the other trip.
    assert_eq!(pair(FV, FS), 0);
    assert_eq!(pair(FS, FV), 0);
    assert_eq!(pair(VS, FS), 0);
    // The arrival time of a first call and the departure time of a last one do not count.
    assert_eq!(pair(&[("F", "07:55:00", "08:00:00"), ("V", "08:20:00", "08:25:00")], FS), 0);
    // V in the middle of one trip: the other comes in before the ship leaves.
    let fvs: &[Call] = &[("F", "08:00:00", "08:00:00"), ("V", "08:20:00", "08:30:00"), ("S", "08:40:00", "08:40:00")];
    assert_eq!(pair(fvs, VS), 0);
    assert_eq!(pair(&[("F", "08:00:00", "08:00:00"), ("V", "08:20:00", "08:25:00")], fvs), 0);

    // Only ferries: two buses leave one stop at the same time.
    assert_eq!(found(3, "", &[FV, FS]), ["T0 / T1"]);
    assert_eq!(found(1000, "", &[FV, FS]).len(), 0);
    // Two departures from F, two arrivals at S, and leaving V before coming in.
    assert_eq!(pair(FV, &[("F", "08:05:00", "08:05:00"), ("S", "08:40:00", "08:40:00")]), 1);
    assert_eq!(pair(FS, &[("V", "08:30:00", "08:30:00"), ("S", "08:45:00", "08:45:00")]), 1);
    assert_eq!(pair(FV, &[("V", "08:10:00", "08:10:00"), ("S", "08:40:00", "08:40:00")]), 1);
    // At V and S at the same time; 7.4 km in 5 minutes is 89 km/h, in 6 minutes 74 km/h.
    assert_eq!(pair(FS, &[("F", "08:00:00", "08:00:00"), ("V", "08:40:00", "08:40:00")]), 1);
    assert_eq!(pair(FS, &[("V", "08:35:00", "08:35:00"), ("F", "09:00:00", "09:00:00")]), 1);
    assert_eq!(pair(FS, &[("V", "08:34:00", "08:34:00"), ("F", "09:00:00", "09:00:00")]), 0);
    // The ship leaves V only at 08:36, and is at two docks at 08:20, however close.
    let late: &[Call] = &[("F", "08:00:00", "08:00:00"), ("V", "08:20:00", "08:36:00"), ("S", "08:40:00", "08:40:00")];
    assert_eq!(pair(FV, late), 1);
    assert_eq!(pair(FV, &[("F", "08:00:00", "08:00:00"), ("W", "08:20:00", "08:20:00")]), 1);
    // A dock of unknown place, a call without a time, and a trip that repeats all day.
    assert_eq!(pair(FS, &[("F", "08:00:00", "08:00:00"), ("X", "08:20:00", "08:20:00")]), 1);
    assert_eq!(pair(FV, &[("F", "08:00:00", "08:00:00"), ("V", "", ""), ("S", "08:40:00", "08:40:00")]), 1);
    let every = "trip_id,start_time,end_time,headway_secs\nT1,08:00:00,12:00:00,3600\n";
    assert_eq!(found(4, every, &[FV, FS]).len(), 1);

    // The search goes on after a trip of the same sailing: T2 is another ship's.
    let other: &[Call] = &[("F", "08:10:00", "08:10:00"), ("S", "08:50:00", "08:50:00")];
    assert_eq!(found(4, "", &[FV, FS, other]), ["T0 / T2", "T1 / T2"]);
}

/// An exact copy whose shared days are past is not TRP_036's finding and stays a conflict, also
/// for a ferry: three findings of one feed were lost without this.
#[test]
fn trp022_keeps_past_copies_of_ferry_trips() {
    let times = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
        T1,08:00:00,08:00:00,S1,1\nT1,08:40:00,08:40:00,S2,2\n\
        T2,08:00:00,08:00:00,S1,1\nT2,08:40:00,08:40:00,S2,2\n";
    let count = |calendar: &'static [u8]| {
        let mut files = base_files();
        files.retain(|(n, _)| !matches!(*n, "routes.txt" | "trips.txt" | "stop_times.txt" | "calendar.txt"));
        files.push(("routes.txt", b"route_id,agency_id,route_short_name,route_type\nR1,1,1,4\n"));
        files.push(("trips.txt", b"route_id,service_id,trip_id,block_id\nR1,SVC1,T1,B\nR1,SVC1,T2,B\n"));
        files.push(("stop_times.txt", times));
        files.push(("calendar.txt", calendar));
        let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
        let of = |rule: &str| r.notices.iter().filter(|n| n.rule_id == rule).count();
        (of("TRP_022"), of("TRP_036"))
    };
    assert_eq!(count(b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
        SVC1,1,1,1,1,1,1,1,20200101,20200301\n"), (1, 0));
    assert_eq!(count(b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
        SVC1,1,1,1,1,1,1,1,20200101,20991231\n"), (0, 1));
}

/// Merged feeds repeat the block numbers of their sources: 11,793 of the 11,812 overlaps of one
/// feed were between agencies whose trips mostly run over 30 km apart.
#[test]
fn trp022_is_one_finding_for_block_numbers_shared_by_agencies() {
    // Block 1: A1 overlaps B1 and B2 of another agency. Block 2: A2 first overlaps B3 and then A3
    // of its own agency, which counts; A3 overlaps only B4. Block 3: the agency of N1 is blank.
    // B2 also overlaps A5. A1 is listed again in block 4, but counts once.
    let routes = b"route_id,agency_id,route_short_name,route_type\nRA,1,1,3\nRB,2,2,3\nRN, ,3,3\n";
    let trips = b"route_id,service_id,trip_id,block_id\nRA,SVC1,A1,1\nRB,SVC1,B1,1\nRB,SVC1,B2,1\nRA,SVC1,A5,1\n\
        RA,SVC1,A2,2\nRB,SVC1,B3,2\nRA,SVC1,A3,2\nRB,SVC1,B4,2\nRN,SVC1,N1,3\nRA,SVC1,A4,3\n\
        RA,SVC1,A1,4\nRB,SVC1,B5,4\n";
    let mut times = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
    for (trip, from, to) in [
        ("A1", 10, 40), ("B1", 20, 30), ("B2", 35, 50), ("A2", 10, 30), ("B3", 12, 14),
        ("A3", 25, 50), ("B4", 40, 55), ("N1", 10, 30), ("A4", 20, 40),
        ("A5", 45, 48), ("B5", 20, 30),
    ] {
        times += &format!("{trip},08:{from}:00,08:{from}:00,S1,1\n{trip},08:{to}:00,08:{to}:00,S2,2\n");
    }
    let mut files = base_files();
    files.retain(|(n, _)| !matches!(*n, "agency.txt" | "routes.txt" | "trips.txt" | "stop_times.txt"));
    files.push(("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n\
        1,One,http://one.example,UTC\n2,Two,http://two.example,UTC\n3,Three,http://three.example,UTC\n"));
    files.push(("routes.txt", routes));
    files.push(("trips.txt", trips));
    files.push(("stop_times.txt", times.as_bytes()));
    let ValidateResult::Ok(r) = run(&files) else { panic!("fatal") };
    let found: Vec<_> = r.notices.iter().filter(|n| n.rule_id == "TRP_022").collect();
    let (feed, own): (Vec<_>, Vec<_>) = found.into_iter().partition(|n| n.entity_id.is_none());
    let mut own: Vec<_> = own.iter().filter_map(|n| n.observed_value.as_deref()).collect();
    own.sort_unstable();
    assert_eq!(own, ["A2 / A3", "N1 / A4"]);

    assert_eq!(feed.len(), 1);
    let n = feed[0];
    assert_eq!(n.entity_type, gtfs_core::EntityType::Feed);
    assert_eq!(n.scope_key, None);
    assert_eq!(n.observed_value.as_deref(), Some("3"), "A1, B2 and A3");
    assert_eq!(
        n.message.to_string(),
        "2 block_id values are used by several agencies at the same time, so 3 trips overlap a trip \
         of another agency (e.g. block '1': trip 'A1' of '1' and trip 'B1' of '2')."
    );
    assert!(n.remediation.starts_with("Give each agency its own block_id"), "{}", n.remediation);
    for (key, value) in [
        ("message_variant", "shared_by_agencies"), ("affected_trips", "3"), ("affected_blocks", "2"),
        ("instance_count", "3"), ("block_id", "1"), ("example_trip_id", "A1"), ("other_trip_id", "B1"),
        ("agency_id", "1"), ("other_agency_id", "2"), ("start", "08:10"), ("other_end", "08:30"),
    ] {
        assert_eq!(detail(n, key).as_deref(), Some(value), "{key}");
    }
}

/// The findings of one rule for the base feed with some files replaced or added.
fn findings_with(changes: &[(&'static str, &'static [u8])], rule: &str) -> Vec<gtfs_core::Notice> {
    let mut files = base_files();
    for &(name, body) in changes {
        match files.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = body,
            None => files.push((name, body)),
        }
    }
    match run(&files) {
        ValidateResult::Ok(vr) => vr.notices.into_iter().filter(|n| n.rule_id == rule).collect(),
        other => panic!("ValidateResult::Ok beklendi, gelen: {other:?}"),
    }
}

fn detail(n: &gtfs_core::Notice, key: &str) -> Option<String> {
    n.details.as_ref().and_then(|d| d.get(key)).map(|v| v.to_string())
}

#[test]
fn trn002_is_informational_for_an_unofficial_column_the_file_has() {
    // mdb-394 translates agency.bike_policy_url, a column of its agency.txt outside GTFS.
    const ROWS: &[u8] = b"table_name,field_name,language,translation,record_id\nstops,stop_colour,en,Blue,S1\nstops,stop_shade,en,Dark,S1\n";
    let stops: &[u8] = b"stop_id,stop_name,stop_lat,stop_lon,stop_colour\nS1,A,41.0,29.0,mavi\nS2,B,41.1,29.1,\n";
    let found = findings_with(&[("stops.txt", stops), ("translations.txt", ROWS)], "TRN_002");
    assert_eq!(found.len(), 2, "{found:?}");
    let by = |field: &str| found.iter().find(|n| n.observed_value.as_deref() == Some(field)).unwrap();
    assert_eq!(by("stop_colour").severity, gtfs_core::Severity::Bilgi);
    assert_eq!(detail(by("stop_colour"), "message_variant").as_deref(), Some("unofficial_field"));
    // A column the file does not have stays Critical.
    assert_eq!(by("stop_shade").severity, gtfs_core::Severity::Kritik);
    assert_eq!(detail(by("stop_shade"), "message_variant"), None);

    // Files read as a stream keep their header too.
    let trips: &[u8] = b"route_id,service_id,trip_id,trip_note\nR1,SVC1,T1,x\n";
    let found = findings_with(
        &[("trips.txt", trips), ("translations.txt", b"table_name,field_name,language,translation,record_id\ntrips,trip_note,en,y,T1\n")],
        "TRN_002",
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].severity, gtfs_core::Severity::Bilgi);
}

#[test]
fn trn001_is_informational_only_for_an_unofficial_file_in_the_archive() {
    // GTFS: "producers sometimes add extra fields that are outside the official specification
    // and these unofficial fields may be translated."
    const HEAD: &[u8] = b"pattern_id,pattern_name\nP1,North\n";
    let only = findings_with(
        &[
            ("pattern_x.txt", HEAD),
            ("translations.txt", b"table_name,field_name,language,translation,record_id\npattern_x,pattern_name,en,North,P1\npattern_x,pattern_name,fr,Nord,P1\n"),
        ],
        "TRN_001",
    );
    assert_eq!(only.len(), 1, "{only:?}");
    assert_eq!(only[0].severity, gtfs_core::Severity::Bilgi);
    assert_eq!(only[0].observed_value.as_deref(), Some("2"));
    assert_eq!(detail(&only[0], "message_variant").as_deref(), Some("unofficial_file"));

    // A name with no file behind it and a name with the extension stay Critical.
    for body in [
        &b"table_name,field_name,language,translation,record_id\npattern_y,pattern_name,en,North,P1\n"[..],
        &b"table_name,field_name,language,translation,record_id\nstops.txt,stop_name,en,North,S1\n"[..],
    ] {
        let found = findings_with(&[("pattern_x.txt", HEAD), ("translations.txt", body)], "TRN_001");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, gtfs_core::Severity::Kritik, "{found:?}");
    }

    // Both kinds: the Critical finding counts only the rows that are wrong.
    let mixed = findings_with(
        &[
            ("pattern_x.txt", HEAD),
            ("translations.txt", b"table_name,field_name,language,translation,record_id\npattern_x,pattern_name,en,North,P1\nstop,stop_name,en,A,S1\n"),
        ],
        "TRN_001",
    );
    assert_eq!(mixed.len(), 1, "{mixed:?}");
    assert_eq!(mixed[0].severity, gtfs_core::Severity::Kritik);
    assert_eq!(mixed[0].observed_value.as_deref(), Some("1"));
    assert_eq!(detail(&mixed[0], "example_table_names").as_deref(), Some("stop"));
}

#[test]
fn midnight_rules_do_not_name_a_time_when_the_gap_is_long() {
    let wrap = findings_with(
        &[("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,18:49:00,18:49:00,S1,1\nT1,09:04:00,09:04:00,S2,2\n")],
        "STM_048",
    );
    assert_eq!(wrap.len(), 1, "{wrap:?}");
    assert_eq!(wrap[0].severity, gtfs_core::Severity::Kritik);
    assert_eq!(wrap[0].expected_value, None);
    assert_eq!(detail(&wrap[0], "expected_time"), None);
    assert_eq!(detail(&wrap[0], "message_variant").as_deref(), Some("check_times"));
    assert!(!wrap[0].message.contains("33:04"), "{}", wrap[0].message);

    let dwell = findings_with(
        &[("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,18:00:00,18:00:00,S1,1\nT1,18:49:00,09:04:00,S2,2\n")],
        "STM_049",
    );
    assert_eq!(dwell.len(), 1, "{dwell:?}");
    assert_eq!(dwell[0].expected_value, None);
    assert_eq!(detail(&dwell[0], "message_variant").as_deref(), Some("check_times"));

    // A real long overnight run gets the same finding; the text must leave room for it.
    let night = findings_with(
        &[("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,22:00:00,22:00:00,S1,1\nT1,04:30:00,04:30:00,S2,2\n")],
        "STM_048",
    );
    assert!(night[0].message.contains("may be wrong"), "{}", night[0].message);
    assert!(night[0].remediation.contains("if it really runs past midnight"), "{}", night[0].remediation);

    // A normal midnight crossing keeps its exact advice.
    let near = findings_with(
        &[("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,23:50:00,23:50:00,S1,1\nT1,00:10:00,00:10:00,S2,2\n")],
        "STM_048",
    );
    assert_eq!(near[0].expected_value.as_deref(), Some("24:10:00"));
    assert_eq!(detail(&near[0], "message_variant"), None);
}

#[test]
fn stm047_does_not_ask_for_times_on_rows_with_a_pickup_window() {
    // GTFS: arrival_time and departure_time are forbidden when a pickup/drop-off window is given.
    const FLEX: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,timepoint,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
T1,,,S1,1,1,08:00:00,10:00:00,2,2\nT1,,,S2,2,1,08:00:00,10:00:00,2,2\n";
    let flex = findings_with(&[("stop_times.txt", FLEX)], "STM_047");
    assert_eq!(flex.len(), 1, "{flex:?}");
    assert_eq!(flex[0].observed_value.as_deref(), Some("2"));
    assert_eq!(detail(&flex[0], "message_variant").as_deref(), Some("flex_window"));
    assert!(flex[0].message.contains("forbidden"), "{}", flex[0].message);
    assert!(!flex[0].remediation.contains("Provide"), "{}", flex[0].remediation);

    const MIXED: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence,timepoint,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type\n\
T1,,,S1,1,1,08:00:00,10:00:00,2,2\nT1,,,S2,2,1,,,0,0\n";
    let mixed = findings_with(&[("stop_times.txt", MIXED)], "STM_047");
    assert_eq!(mixed.len(), 1, "{mixed:?}");
    assert_eq!(detail(&mixed[0], "message_variant").as_deref(), Some("mixed_window"));
    assert!(mixed[0].remediation.contains("Provide") && mixed[0].remediation.contains("window"), "{}", mixed[0].remediation);
}

#[test]
fn short_texts_state_what_the_row_shows() {
    let dates = findings_with(
        &[("calendar_dates.txt", b"service_id,date,exception_type\nSVC,20260231,1\n")],
        "CLD_002",
    );
    assert!(dates.iter().any(|n| n.message.contains("is not a calendar date")), "{dates:?}");

    let order = findings_with(
        &[("calendar.txt", b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nSVC,1,1,1,1,1,1,1,20260101,00200131\n")],
        "CAL_005",
    );
    assert!(order.iter().any(|n| n.message.contains("(00200131)")), "{order:?}");

    let language = findings_with(
        &[("translations.txt", b"table_name,field_name,language,translation,record_id\nstops,stop_name,,North,S1\n")],
        "TRN_003",
    );
    assert_eq!(language.len(), 1, "{language:?}");
    assert_eq!(language[0].message, "language is empty.");
    assert_eq!(detail(&language[0], "message_variant").as_deref(), Some("missing"));
}

#[test]
fn partly_read_files_are_listed_by_name_in_the_partial_report() {
    let mut partial = gtfs_core::PartialReport::default();
    assert!(
        !serde_json::to_string(&partial).unwrap().contains("incomplete_files"),
        "boş liste JSON'a yazılmamalı"
    );
    let cut = vec!["stop_times.txt".to_string(), "stop_times.txt".to_string()];
    gtfs_pipeline::mark_incomplete_streams(&mut partial, &cut);
    let json = serde_json::to_value(&partial).unwrap();
    assert_eq!(json["incomplete_files"], serde_json::json!(["stop_times.txt"]));
    assert_eq!(json["unavailable_files"], serde_json::json!([]));
    assert_eq!(json["root_structural_errors"].as_array().map(Vec::len), Some(1));
}

#[test]
fn cal010_leaves_unused_calendars_to_cal011() {
    // SVC runs all year. Route R1 has no other trips, so only SHORT, on a route of its own, is short.
    const CALENDARS: &[u8] = b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
SVC,1,1,1,1,1,1,1,20260101,20261231\nSHORT,1,1,1,1,1,1,1,20260601,20260603\nUNUSED,1,1,1,1,1,1,1,20260601,20260603\n";
    // No trip uses DATES either, but CAL_011 reads calendar.txt only.
    const DATES: &[u8] = b"service_id,date,exception_type\nDATES,20260610,1\nDATES,20260611,1\n";
    const ROUTES2: &[u8] = b"route_id,agency_id,route_short_name,route_long_name,route_type\nR1,A1,1,First Line,3\nR2,A1,2,Second Line,3\n";
    const TRIPS2: &[u8] = b"route_id,service_id,trip_id\nR1,SVC,T1\nR2,SHORT,T2\n";
    const TIMES2: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT2,09:00:00,09:00:00,S1,1\nT2,09:10:00,09:10:00,S2,2\n";
    let files: &[(&str, &[u8])] = &[
        ("calendar.txt", CALENDARS),
        ("calendar_dates.txt", DATES),
        ("routes.txt", ROUTES2),
        ("trips.txt", TRIPS2),
        ("stop_times.txt", TIMES2),
    ];
    let services = |rule: &str| {
        let mut ids: Vec<String> =
            findings_with(files, rule).into_iter().filter_map(|n| n.entity_id).collect();
        ids.sort();
        ids
    };
    assert_eq!(services("CAL_011"), ["UNUSED"]);
    assert_eq!(services("CAL_010"), ["DATES", "SHORT"]);
}
