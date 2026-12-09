use gtfs_core::{Notice, Severity};
use gtfs_pipeline::{validate_bytes, GtfsJpProfile, ValidateResult, ValidatorConfig};
use std::io::Write;
use zip::{write::SimpleFileOptions, ZipWriter};

fn feed(extra: &[(&str, &str)]) -> Vec<u8> {
    let mut files = std::collections::BTreeMap::from([
        ("agency.txt", "agency_id,agency_name,agency_url,agency_timezone,agency_lang\nA,Test,https://example.jp,Asia/Tokyo,ja\n"),
        ("stops.txt", "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,One,35,139,0,Z\nS2,Two,35.001,139,0,\n"),
        ("routes.txt", "route_id,agency_id,route_short_name,route_type\nR1,A,1,3\n"),
        ("trips.txt", "route_id,service_id,trip_id\nR1,SVC,T1\n"),
        ("stop_times.txt", "trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n"),
        ("calendar.txt", "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nSVC,1,1,1,1,1,1,1,20260101,20271231\n"),
        ("translations.txt", "table_name,field_name,language,translation,record_id\nstops,stop_name,en,One,S1\n"),
        ("feed_info.txt", "feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date,feed_version\nTest,https://example.jp,ja,20260101,20271231,test\n"),
    ]);
    files.extend(extra.iter().copied());
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in files {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn validate(extra: &[(&str, &str)], profile: GtfsJpProfile) -> gtfs_core::ValidationResult {
    let result = validate_bytes(
        &feed(extra),
        &ValidatorConfig {
            gtfs_jp_profile: profile,
            ..Default::default()
        },
        20260914,
    );
    match result {
        ValidateResult::Ok(result) => result,
        other => panic!("{other:?}"),
    }
}

fn select<'a>(notices: &'a [Notice], rule: &str) -> Vec<&'a Notice> {
    notices.iter().filter(|n| n.rule_id == rule).collect()
}

#[test]
fn jp_033_checks_custom_file_names_by_profile_without_feeding_detection() {
    for (profile, file_name, fires) in [
        (GtfsJpProfile::V3, "custom_jp.txt", true),
        (GtfsJpProfile::V4, "custom_jp.txt", true),
        (GtfsJpProfile::V4, "customjp.txt", true),
        (GtfsJpProfile::Auto, "custom_jp.txt", true),
        (GtfsJpProfile::Auto, "customjp.txt", false),
    ] {
        let result = validate(&[(file_name, "foo,bar\n1,2\n")], profile);
        assert_eq!(
            !select(&result.notices, "JPN_033").is_empty(),
            fires,
            "{profile:?} {file_name}"
        );
    }

    // A reserved-looking custom name cannot open the independent JP detection gate.
    let result = validate(
        &[
            ("agency.txt", "agency_id,agency_name,agency_url,agency_timezone,agency_lang\nA,Test,https://example.com,Europe/London,en\n"),
            ("feed_info.txt", "feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date,feed_version\nTest,https://example.com,en,20260101,20271231,test\n"),
            ("custom_jp.txt", "foo,bar\n1,2\n"),
        ],
        GtfsJpProfile::V3,
    );
    assert!(select(&result.notices, "JPN_033").is_empty());
}

#[test]
fn jp_033_flags_unknown_reserved_fields_but_allows_official_jp_extensions() {
    let custom = "agency_id,agency_name,agency_url,agency_timezone,agency_lang,jp_custom\nA,Test,https://example.jp,Asia/Tokyo,ja,x\n";
    let result = validate(&[("agency.txt", custom)], GtfsJpProfile::V3);
    let findings = select(&result.notices, "JPN_033");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].field.as_deref(), Some("jp_custom"));

    let official =
        "route_id,agency_id,route_short_name,route_type,jp_parent_route_id\nR1,A,1,3,P1\n";
    let result = validate(&[("routes.txt", official)], GtfsJpProfile::V3);
    assert!(select(&result.notices, "JPN_033").is_empty());

    // Tokyo Toei places the same official extension on trips.txt. It must not
    // be mistaken for a custom reserved-namespace collision.
    let official_trip = "route_id,service_id,trip_id,jp_office_id\nR1,SVC,T1,O1\n";
    let result = validate(&[("trips.txt", official_trip)], GtfsJpProfile::V3);
    assert!(select(&result.notices, "JPN_033").is_empty());

    // Keep the negative side of the allowlist: an actually custom jp_ field
    // in trips.txt remains visible.
    let custom_trip = "route_id,service_id,trip_id,jp_custom\nR1,SVC,T1,x\n";
    let result = validate(&[("trips.txt", custom_trip)], GtfsJpProfile::V3);
    assert!(select(&result.notices, "JPN_033")
        .iter()
        .any(|n| n.field.as_deref() == Some("jp_custom")));

    // A misspelled lookalike is not an official extension and must remain
    // visible; the allowlist must not turn every jp_ header into a free pass.
    let typo_trip = "route_id,service_id,trip_id,jp_trip_desc_simbol\nR1,SVC,T1,x\n";
    let result = validate(&[("trips.txt", typo_trip)], GtfsJpProfile::V3);
    assert!(select(&result.notices, "JPN_033")
        .iter()
        .any(|n| n.field.as_deref() == Some("jp_trip_desc_simbol")));
}

#[test]
fn routes_jp_is_legacy_compatibility_in_v3_and_auto_profiles() {
    let routes_jp = "route_id,route_update_date,origin_stop,via_stop,destination_stop\nMISSING,令和8年4月6日,Origin,Via,Destination\n";

    let auto = validate(&[("routes_jp.txt", routes_jp)], GtfsJpProfile::Auto);
    assert!(select(&auto.notices, "JPN_015")
        .iter()
        .any(|notice| { notice.file.as_deref() == Some("routes_jp.txt") }));
    assert!(select(&auto.notices, "JPN_016")
        .iter()
        .any(|notice| { notice.file.as_deref() == Some("routes_jp.txt") }));
    assert!(select(&auto.notices, "JPN_033").is_empty());

    let v3 = validate(&[("routes_jp.txt", routes_jp)], GtfsJpProfile::V3);
    assert!(select(&v3.notices, "JPN_015")
        .iter()
        .any(|notice| notice.file.as_deref() == Some("routes_jp.txt")));
    assert!(select(&v3.notices, "JPN_016")
        .iter()
        .any(|notice| notice.file.as_deref() == Some("routes_jp.txt")));
    assert!(select(&v3.notices, "JPN_033").is_empty());

    let v4 = validate(&[("routes_jp.txt", routes_jp)], GtfsJpProfile::V4);
    assert!(select(&v4.notices, "JPN_015").is_empty());
    assert!(select(&v4.notices, "JPN_016").is_empty());
    assert!(select(&v4.notices, "JPN_033").is_empty());
}

#[test]
fn multi_agency_fare_id_is_normative_agn_011_not_fin_013() {
    let result = validate(
        &[
            ("agency.txt", "agency_id,agency_name,agency_url,agency_timezone\nA,First,https://a.example,Asia/Tokyo\nB,Second,https://b.example,Asia/Tokyo\n"),
            ("fare_attributes.txt", "fare_id,price,currency_type,payment_method,transfers\nF1,100,JPY,0,0\nF2,200,JPY,0,0\n,300,JPY,0,0\n"),
        ],
        GtfsJpProfile::V4,
    );
    let agn = select(&result.notices, "AGN_011");
    assert!(agn
        .iter()
        .any(|n| n.file.as_deref() == Some("fare_attributes.txt")));
    assert!(select(&result.notices, "FIN_013").is_empty());
    assert!(select(&result.notices, "FAR_012")
        .iter()
        .any(|n| n.file.as_deref() == Some("fare_attributes.txt")));
}

#[test]
fn jpn_032_is_strict_v3_only_and_does_not_recheck_blank_ids() {
    for (agency_id, fires) in [
        ("7000123456789", false),
        ("7000123456789_1", false),
        ("7000123456789_branch-a", false),
        ("7000012050002", false), // National Tax Agency's own 法人番号
        ("3000123456789", true),  // wrong check digit
        ("7000012050003", true),  // mistyped last digit
        ("7000123456789_", true),
        ("300012345678", true),
        ("30001234567890", true),
        ("not-a-corporate-number", true),
    ] {
        let agency = format!(
            "agency_id,agency_name,agency_url,agency_timezone,agency_lang\n{agency_id},Test,https://example.jp,Asia/Tokyo,ja\n"
        );
        let result = validate(&[("agency.txt", &agency)], GtfsJpProfile::V3);
        assert_eq!(
            !select(&result.notices, "JPN_032").is_empty(),
            fires,
            "{agency_id}"
        );
        assert!(
            select(&result.notices, "JPN_011").is_empty(),
            "non-empty id: {agency_id}"
        );
        let check_digit_variant = select(&result.notices, "JPN_032").iter().any(|n| {
            n.details.as_ref().and_then(|d| d.get("message_variant")).map(String::as_str)
                == Some("check_digit")
        });
        assert_eq!(
            check_digit_variant,
            matches!(agency_id, "3000123456789" | "7000012050003"),
            "variant: {agency_id}"
        );
    }

    let blank = validate(
        &[("agency.txt", "agency_id,agency_name,agency_url,agency_timezone,agency_lang\n,Test,https://example.jp,Asia/Tokyo,ja\n")],
        GtfsJpProfile::V3,
    );
    assert!(select(&blank.notices, "JPN_011")
        .iter()
        .any(|n| n.file.as_deref() == Some("agency.txt")));
    assert!(select(&blank.notices, "JPN_032").is_empty());

    for profile in [GtfsJpProfile::Auto, GtfsJpProfile::V4] {
        let result = validate(
            &[("agency.txt", "agency_id,agency_name,agency_url,agency_timezone,agency_lang\nA,Test,https://example.jp,Asia/Tokyo,ja\n")],
            profile,
        );
        assert!(select(&result.notices, "JPN_032").is_empty(), "{profile:?}");
    }
}

#[test]
fn v3_route_type_constraint_is_explicit_and_skips_unparseable_values() {
    // Open V3 accepts only 3 for numeric route_type; the distribution of route types
    // must not change the rule's scope.
    for (value, fires) in [
        ("2", true),
        ("999", true),
        ("3", false),
        ("700", true),
        ("800", true),
        ("", false),
        ("bad", false),
        ("-1", false),
    ] {
        let routes = format!(
            "route_id,agency_id,route_short_name,route_type\nR1,A,1,3\nR2,A,2,3\nR3,A,3,3\nR4,A,4,{value}\n"
        );
        for profile in [GtfsJpProfile::Auto, GtfsJpProfile::V3, GtfsJpProfile::V4] {
            let result = validate(&[("routes.txt", &routes)], profile);
            assert_eq!(
                !select(&result.notices, "JPN_027").is_empty(),
                fires && profile == GtfsJpProfile::V3,
                "{profile:?} {value}"
            );
        }
    }
}

#[test]
fn v3_route_type_constraint_reports_every_numeric_non_three_type() {
    let routes =
        "route_id,agency_id,route_short_name,route_type\nR1,A,rail,2\nR2,A,tram,0\nR3,A,ferry,4\n";
    let result = validate(&[("routes.txt", routes)], GtfsJpProfile::V3);
    let found = select(&result.notices, "JPN_027");
    assert_eq!(
        found.len(),
        3,
        "her üç route_type ihlal olarak raporlanmalı"
    );
}

/// Open V3 applies the same constant whether non-bus routes are a majority or minority.
#[test]
fn v3_route_type_constraint_reports_non_bus_when_bus_is_a_minority() {
    let mut routes = String::from("route_id,agency_id,route_short_name,route_type\n");
    for i in 0..12 {
        routes.push_str(&format!("RAIL{i},A,rail{i},1\n"));
    }
    routes.push_str("BUS1,A,bus1,3\nBUS2,A,bus2,3\n");
    let result = validate(&[("routes.txt", &routes)], GtfsJpProfile::V3);
    let found = select(&result.notices, "JPN_027");
    assert_eq!(found.len(), 1, "route_type=1 tek toplu bulgu olmalı");
    assert_eq!(
        found[0]
            .details
            .as_ref()
            .and_then(|d| d.get("affected_records"))
            .map(String::as_str),
        Some("12")
    );
}

/// HVT values do not satisfy V3's fixed `3` even if the general classification calls them buses.
#[test]
fn extended_route_types_are_v3_violations() {
    let mut routes = String::from("route_id,agency_id,route_short_name,route_type\n");
    for i in 0..10 {
        routes.push_str(&format!("B{i},A,bus{i},700\n"));
    }
    routes.push_str("T1,A,tram,900\n");
    let result = validate(&[("routes.txt", &routes)], GtfsJpProfile::V3);
    let found = select(&result.notices, "JPN_027");
    assert_eq!(
        found.len(),
        2,
        "iki farklı V3 ihlal tipi beklenir: {found:?}"
    );
    assert!(found
        .iter()
        .any(|n| n.observed_value.as_deref() == Some("700")));
    assert!(found
        .iter()
        .any(|n| n.observed_value.as_deref() == Some("900")));
}

/// Emission is aggregated per TYPE: routes sharing the same `route_type` merge into one finding.
#[test]
fn v3_route_type_findings_aggregate_per_type() {
    let mut routes = String::from("route_id,agency_id,route_short_name,route_type\n");
    for i in 0..6 {
        routes.push_str(&format!("B{i},A,bus{i},3\n"));
    }
    routes.push_str("R1,A,rail1,2\nR2,A,rail2,2\nR3,A,rail3,2\nF1,A,ferry,4\n");
    let result = validate(&[("routes.txt", &routes)], GtfsJpProfile::V3);
    let found = select(&result.notices, "JPN_027");
    assert_eq!(found.len(), 2, "iki farklı tip beklenir: {found:?}");
    let rail = found
        .iter()
        .find(|n| n.observed_value.as_deref() == Some("2"))
        .expect("route_type=2 bulgusu");
    assert_eq!(
        rail.details
            .as_ref()
            .and_then(|d| d.get("affected_records"))
            .map(String::as_str),
        Some("3"),
        "{rail:?}"
    );
}

/// 🔴 MEASURED VOLUME (`mdb-53`, BART): 2,500 `fare_attributes` rows, ALL `USD` → the old
/// emission reported one fact 2,500 times. Deduplication is `Field` in the metadata.
#[test]
fn jpn_026_aggregates_per_currency() {
    let fares = "fare_id,price,currency_type,payment_method,transfers\n        F1,1.00,USD,0,0\nF2,2.00,USD,0,0\nF3,3.00,USD,0,0\nF4,4.00,EUR,0,0\n";
    let result = validate(&[("fare_attributes.txt", fares)], GtfsJpProfile::V4);
    let found = select(&result.notices, "JPN_026");
    assert_eq!(found.len(), 2, "iki farklı para birimi beklenir: {found:?}");
    let usd = found
        .iter()
        .find(|n| n.observed_value.as_deref() == Some("USD"))
        .expect("USD bulgusu");
    assert_eq!(
        usd.details
            .as_ref()
            .and_then(|d| d.get("affected_records"))
            .map(String::as_str),
        Some("3"),
        "{usd:?}"
    );
}

#[test]
fn v3_translation_pairs_aggregate_and_merge_duplicate_work() {
    let stop_times = "trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\nT1,08:00:00,08:00:00,S1,1,渋谷\nT1,08:10:00,08:10:00,S2,2,渋谷\n";
    let result = validate(&[("stop_times.txt", stop_times)], GtfsJpProfile::V3);
    let kana = select(&result.notices, "JPN_028")
        .into_iter()
        .filter(|notice| notice.field.as_deref() == Some("stop_headsign"))
        .collect::<Vec<_>>();
    let japanese = select(&result.notices, "JPN_030")
        .into_iter()
        .filter(|notice| notice.field.as_deref() == Some("stop_headsign"))
        .collect::<Vec<_>>();
    assert_eq!(kana.len(), 1);
    assert!(japanese.is_empty());
    let details = kana[0].details.as_ref().unwrap();
    assert_eq!(details["message_variant"], "aggregate_both");
    assert_eq!(details["affected_records"], "2");
}

#[test]
fn v3_translation_aggregation_keeps_japanese_only_findings() {
    let translations = "table_name,field_name,language,translation,field_value\nstop_times,stop_headsign,ja-Hrkt,シブヤ,渋谷\n";
    let result = validate(
        &[("stop_times.txt", "trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\nT1,08:00:00,08:00:00,S1,1,渋谷\nT1,08:10:00,08:10:00,S2,2,渋谷\n"), ("translations.txt", translations)],
        GtfsJpProfile::V3,
    );
    assert!(select(&result.notices, "JPN_028")
        .into_iter()
        .all(|notice| { notice.field.as_deref() != Some("stop_headsign") }));
    let japanese = select(&result.notices, "JPN_030")
        .into_iter()
        .filter(|notice| notice.field.as_deref() == Some("stop_headsign"))
        .collect::<Vec<_>>();
    assert_eq!(japanese.len(), 1);
    assert_eq!(
        japanese[0].details.as_ref().unwrap()["affected_records"],
        "2"
    );
}

#[test]
fn v4_missing_fare_file_is_unscored_manual_review_but_empty_file_is_medium() {
    for profile in [GtfsJpProfile::Auto, GtfsJpProfile::V3, GtfsJpProfile::V4] {
        let result = validate(&[], profile);
        let finding = select(&result.notices, "JPN_006")[0];
        assert_eq!(
            finding.severity,
            if profile == GtfsJpProfile::V4 {
                Severity::Bilgi
            } else {
                Severity::Orta
            }
        );
        if profile == GtfsJpProfile::V4 {
            assert_eq!(finding.severity.weight(), 0.0);
            assert_eq!(finding.details.as_ref().unwrap()["review_required"], "true");
            let mut without = result.notices.clone();
            without.retain(|n| n.rule_id != "JPN_006");
            let reports = gtfs_pipeline::k7_reporting::report(
                without,
                &Default::default(),
                &Default::default(),
                vec![],
                true,
                true,
            )
            .reports;
            assert_eq!(result.reports.r5.score, reports.r5.score);
        }
        for body in ["", "fare_id,price,currency_type,payment_method,transfers\n"] {
            let empty = validate(&[("fare_attributes.txt", body)], profile);
            assert_eq!(
                select(&empty.notices, "JPN_006")[0].severity,
                Severity::Orta
            );
        }
    }
    for profile in [GtfsJpProfile::V3, GtfsJpProfile::V4] {
        for body in [
            "wrong_column\nunusable\n",
            "fare_id,price,currency_type,payment_method,transfers\nF,bad,JPY,0,0\n",
            "fare_id,price,currency_type,payment_method,transfers\nF,100,JPY,8,0\n",
        ] {
            let result = validate(&[("fare_attributes.txt", body)], profile);
            let findings = select(&result.notices, "JPN_006");
            assert_eq!(findings.len(), 1, "{profile:?}: {body}");
            assert_eq!(findings[0].severity, Severity::Orta);
            assert_eq!(
                findings[0].details.as_ref().unwrap()["message_variant"],
                "unusable"
            );
        }
    }
}

#[test]
fn missing_fare_rules_stays_medium_and_points_to_fare_rules() {
    let result = validate(&[("fare_attributes.txt", "fare_id,price,currency_type,payment_method,transfers\nF1,100,JPY,0,0\nF2,200,JPY,0,0\n")], GtfsJpProfile::V4);
    let n = select(&result.notices, "JPN_006")[0];
    assert_eq!(n.severity, Severity::Orta);
    assert_eq!(n.file.as_deref(), Some("fare_rules.txt"));
}

#[test]
fn kana_groups_only_missing_records_by_table_field_and_exact_source() {
    let rows = "trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\nT1,08:00:00,08:00:00,S1,1,渋谷\nT1,08:10:00,08:10:00,S2,2,渋谷\nT2,08:00:00,08:00:00,S1,1,渋谷\nT2,08:10:00,08:10:00,S2,2,東京\n";
    let translations = "table_name,field_name,language,translation,record_id,record_sub_id,field_value\nstop_times,stop_headsign,ja-Hrkt,シブヤ,T1,1,\n";
    let extra = [
        ("stop_times.txt", rows),
        ("trips.txt", "route_id,service_id,trip_id\nR1,SVC,T1\nR1,SVC,T2\n"),
        ("attributions.txt", "attribution_id,organization_name,is_producer,is_operator,is_authority\na1,渋谷,1,0,0\na2,渋谷,1,0,0\n"),
        ("translations.txt", translations),
    ];
    let result = validate(&extra, GtfsJpProfile::V4);
    let groups = select(&result.notices, "JPN_029");
    assert_eq!(groups.len(), 3);
    let shibuya = groups
        .iter()
        .find(|n| {
            n.field.as_deref() == Some("stop_headsign")
                && n.observed_value.as_deref() == Some("渋谷")
        })
        .unwrap();
    let details = shibuya.details.as_ref().unwrap();
    assert_eq!(details["affected_records"], "2");
    assert!(details["example_record_ids"].contains("trip_id=T1,stop_sequence=2"));
    assert!(details["example_record_ids"].contains("trip_id=T2,stop_sequence=1"));
    assert!(!details["example_record_ids"].contains("trip_id=T1,stop_sequence=1"));
    let mut with_value = extra.to_vec();
    with_value[3].1 = "table_name,field_name,language,translation,record_id,record_sub_id,field_value\nstop_times,stop_headsign,ja-Hrkt,シブヤ,,,渋谷\n";
    let result = validate(&with_value, GtfsJpProfile::V4);
    assert_eq!(
        select(&result.notices, "JPN_029").len(),
        2,
        "field_value covers all matching stop_times, not attributions"
    );
}

#[test]
fn repeated_headsign_allocates_one_k4_notice_and_five_ordered_examples() {
    let mut rows =
        String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\n");
    for seq in 1..=50_000 {
        rows.push_str(&format!("T1,08:00:00,08:00:00,S1,{seq},渋谷\n"));
    }
    let bytes = feed(&[("stop_times.txt", &rows)]);
    let config = ValidatorConfig {
        gtfs_jp_profile: GtfsJpProfile::V4,
        ..Default::default()
    };
    let parsed = gtfs_pipeline::k1_parse::parse(&bytes, &config).unwrap();
    let k2 = gtfs_pipeline::k2::validate(parsed.files, Some((&bytes).into()), &config);
    let map = gtfs_pipeline::k3_entity_graph::build(&k2.records).entity_map;
    let k4 = gtfs_pipeline::k4_cross_ref::check(&k2.records, &map, 20260914);
    let n = select(&k4.notices, "JPN_029");
    assert_eq!(n.len(), 1, "aggregation must happen before K7");
    let details = n[0].details.as_ref().unwrap();
    assert_eq!(details["affected_records"], "50000");
    assert_eq!(details["example_record_ids"].split("; ").count(), 5);
    assert!(details["example_record_ids"].starts_with("trip_id=T1,stop_sequence=1"));
}

const FARES: &str = "fare_id,price,currency_type,payment_method,transfers,agency_id\nF,100,JPY,0,0,A\nU,200,JPY,0,0,A\n";
const MULTI_ROUTES: &str =
    "route_id,agency_id,route_short_name,route_type\nR1,A,1,3\nR2,A,2,3\nR3,B,3,3\n";
const MULTI_TRIPS: &str = "route_id,service_id,trip_id\nR1,SVC,T1\nR2,SVC,T2\nR3,SVC,T3\n";
const MULTI_STOPS: &str = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,One,35,139,0,Z\nS2,Two,35.001,139,,\nS3,Three,35.002,139,0,\nS4,Four,35.003,139,0,\nUNUSED,Unused,35.004,139,0,\n";
const MULTI_TIMES: &str = "trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT2,08:00:00,08:00:00,S1,1\nT2,08:10:00,08:10:00,S3,2\nT3,08:00:00,08:00:00,S1,1\nT3,08:10:00,08:10:00,S4,2\n";

fn zone_result(rules: &str, profile: GtfsJpProfile) -> gtfs_core::ValidationResult {
    validate(&[
        ("agency.txt", "agency_id,agency_name,agency_url,agency_timezone,agency_lang\nA,First,https://example.jp,Asia/Tokyo,ja\nB,Second,https://example.jp,Asia/Tokyo,ja\n"),
        ("routes.txt", MULTI_ROUTES), ("trips.txt", MULTI_TRIPS), ("stops.txt", MULTI_STOPS), ("stop_times.txt", MULTI_TIMES),
        ("fare_attributes.txt", FARES), ("fare_rules.txt", rules),
    ], profile)
}

#[test]
fn zone_requirement_respects_route_agency_uniform_and_unused_stop_boundaries() {
    for profile in [GtfsJpProfile::Auto, GtfsJpProfile::V3, GtfsJpProfile::V4] {
        for rule in ["F,R1,Z,,", "F,R1,,Z,", "F,R1,,,Z", "F,,Z,,\nU,R2,,,"] {
            let rules = format!("fare_id,route_id,origin_id,destination_id,contains_id\n{rule}\n");
            let result = zone_result(&rules, profile);
            let missing = select(&result.notices, "JPN_031");
            assert_eq!(
                missing.len(),
                usize::from(profile != GtfsJpProfile::Auto),
                "{profile:?}: {rule}"
            );
            if let Some(n) = missing.first() {
                assert_eq!(n.entity_id.as_deref(), Some("S2"));
                assert_eq!(n.details.as_ref().unwrap()["example_route_ids"], "R1");
            }
        }
    }
}

#[test]
fn uniform_fares_bad_references_and_mismatched_agencies_do_not_prove_zone_requirement() {
    for row in [
        "F,R1,,,",
        "F,R1, Z,,",
        "MISSING,R1,Z,,",
        "F,MISSING,Z,,",
        "F,R3,Z,,",
    ] {
        let rules = format!("fare_id,route_id,origin_id,destination_id,contains_id\n{row}\n");
        let result = zone_result(&rules, GtfsJpProfile::V4);
        assert!(select(&result.notices, "JPN_031").is_empty(), "{row}");
    }
}

#[test]
fn invalid_zone_reference_does_not_prove_jpn_031_scope() {
    let result = zone_result(
        "fare_id,route_id,origin_id\nF,R1,UNKNOWN\n",
        GtfsJpProfile::V4,
    );
    assert!(
        select(&result.notices, "JPN_031").is_empty(),
        "unknown zone references are not JPN_031 scope evidence"
    );
    assert!(!select(&result.notices, "FRL_003").is_empty());
}

#[test]
fn agency_wide_zone_fare_requires_a_served_zone_anchor_and_unambiguous_agency() {
    let rules = "fare_id,origin_id\nF,Z\n";
    let disconnected = "trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT2,08:00:00,08:00:00,S3,1\nT2,08:10:00,08:10:00,S3,2\n";
    let result = validate(
        &[
            ("routes.txt", MULTI_ROUTES),
            ("trips.txt", MULTI_TRIPS),
            ("stops.txt", MULTI_STOPS),
            ("stop_times.txt", disconnected),
            ("fare_attributes.txt", FARES),
            ("fare_rules.txt", rules),
        ],
        GtfsJpProfile::V4,
    );
    let missing = select(&result.notices, "JPN_031");
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].entity_id.as_deref(), Some("S2"));

    let ambiguous = validate(&[
        ("agency.txt", "agency_id,agency_name,agency_url,agency_timezone\nA,A,https://example.jp,Asia/Tokyo\nB,B,https://example.jp,Asia/Tokyo\n"),
        ("fare_attributes.txt", "fare_id,price,currency_type,payment_method,transfers\nF,100,JPY,0,0\n"),
        ("fare_rules.txt", rules),
    ], GtfsJpProfile::V4);
    assert!(select(&ambiguous.notices, "JPN_031").is_empty());
}

#[test]
fn zone_notices_are_per_stop_and_exclude_non_platforms_and_invalid_locations() {
    for location in ["0", "", "1", "2", "3", "4", "bad", "99"] {
        let stops = format!("stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,One,35,139,0,Z\nS2,Two,35.001,139,{location},\n");
        let result = validate(&[
            ("stops.txt", &stops),
            ("fare_attributes.txt", FARES),
            ("fare_rules.txt", "fare_id,route_id,origin_id\nF,R1,Z\nU,R1,Z\n"),
            ("trips.txt", "route_id,service_id,trip_id\nR1,SVC,T1\nR1,SVC,T2\n"),
            ("stop_times.txt", "trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\nT2,08:00:00,08:00:00,S1,1\nT2,08:10:00,08:10:00,S2,2\n"),
        ], GtfsJpProfile::V4);
        assert_eq!(
            select(&result.notices, "JPN_031").len(),
            usize::from(matches!(location, "0" | "")),
            "{location}"
        );
    }
}

fn variant(n: &Notice) -> Option<&str> {
    n.details
        .as_ref()
        .and_then(|d| d.get("message_variant"))
        .map(String::as_str)
}

#[test]
fn jpn_034_weekday_service_on_national_holidays() {
    let weekday = "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nSVC,1,1,1,1,1,0,0,20260101,20261231\n";
    // No holiday handled at all → one finding, `all` variant.
    let result = validate(&[("calendar.txt", weekday)], GtfsJpProfile::Auto);
    let hits = select(&result.notices, "JPN_034");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(variant(hits[0]), Some("all"));
    assert!(hits[0].message.contains("20260101"), "{}", hits[0].message);

    // Most holidays handled, 振替休日 2026-05-06 forgotten → `some` (no variant).
    let mut rows = String::from("service_id,date,exception_type\n");
    for d in [
        "20260101", "20260112", "20260211", "20260223", "20260320", "20260429", "20260504",
        "20260505", "20260720", "20260811", "20260921", "20260922", "20260923", "20261012",
        "20261103", "20261123",
    ] {
        rows.push_str(&format!("SVC,{d},2\n"));
    }
    let result = validate(
        &[("calendar.txt", weekday), ("calendar_dates.txt", &rows)],
        GtfsJpProfile::Auto,
    );
    let hits = select(&result.notices, "JPN_034");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(variant(hits[0]), None);
    assert!(hits[0].message.contains("20260506"), "{}", hits[0].message);

    // All handled → silent.
    rows.push_str("SVC,20260506,2\n");
    let result = validate(
        &[("calendar.txt", weekday), ("calendar_dates.txt", &rows)],
        GtfsJpProfile::Auto,
    );
    assert!(select(&result.notices, "JPN_034").is_empty());

    // A service that also runs on Sunday is a daily service, not a weekday one → silent.
    let result = validate(&[], GtfsJpProfile::Auto);
    assert!(select(&result.notices, "JPN_034").is_empty());
}

#[test]
fn jpn_035_symbol_without_description() {
    let trips = "route_id,service_id,trip_id,jp_trip_desc,jp_trip_desc_symbol\nR1,SVC,T1,,▲\n";
    let result = validate(&[("trips.txt", trips)], GtfsJpProfile::Auto);
    let hits = select(&result.notices, "JPN_035");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].message.contains("T1 (▲)"), "{}", hits[0].message);

    let trips = "route_id,service_id,trip_id,jp_trip_desc,jp_trip_desc_symbol\nR1,SVC,T1,病院正面まで,▲\n";
    let result = validate(&[("trips.txt", trips)], GtfsJpProfile::Auto);
    assert!(select(&result.notices, "JPN_035").is_empty());
}

#[test]
fn jpn_036_one_stop_name_with_two_readings() {
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,市役所前,35,139,0,Z\nS2,市役所前,35.001,139,0,\n";
    let differ = "table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,しやくしょまえ,S1\nstops,stop_name,ja-Hrkt,しやくしょ まえ,S2\n";
    // Space and hiragana/katakana differences are the same reading.
    let same = "table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,しやくしょまえ,S1\nstops,stop_name,ja-Hrkt,シヤクショ マエ,S2\n";
    let result = validate(
        &[("stops.txt", stops), ("translations.txt", same)],
        GtfsJpProfile::Auto,
    );
    assert!(select(&result.notices, "JPN_036").is_empty());
    let differ = differ.replace("しやくしょ まえ", "いちやくしょまえ");
    let result = validate(
        &[("stops.txt", stops), ("translations.txt", &differ)],
        GtfsJpProfile::Auto,
    );
    let hits = select(&result.notices, "JPN_036");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].message.contains("市役所前"));
}

#[test]
fn jpn_037_english_name_translated_instead_of_romanized() {
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,市役所前,35,139,0,Z\nS2,東西駅,35.001,139,0,\n";
    let translated = "table_name,field_name,language,translation,record_id\nstops,stop_name,en,City Hall,S1\nstops,stop_name,en,Tozai Station,S2\n";
    let result = validate(
        &[("stops.txt", stops), ("translations.txt", translated)],
        GtfsJpProfile::Auto,
    );
    let hits = select(&result.notices, "JPN_037");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].message.starts_with("1 English"), "{}", hits[0].message);

    // Romaji (also with the English in brackets), and 駅 → "Station", stay silent.
    let romaji = "table_name,field_name,language,translation,record_id\nstops,stop_name,en,Shiyakusho-mae (City Hall),S1\nstops,stop_name,en,Tozai Station,S2\n";
    let result = validate(
        &[("stops.txt", stops), ("translations.txt", romaji)],
        GtfsJpProfile::Auto,
    );
    assert!(select(&result.notices, "JPN_037").is_empty());
}

#[test]
fn jpn_038_check_digit_hint_outside_v3() {
    for (agency_id, profile, fires) in [
        ("3000123456789", GtfsJpProfile::V4, true),
        ("3000123456789", GtfsJpProfile::Auto, true),
        ("3000123456789", GtfsJpProfile::V3, false), // JPN_032 owns V3
        ("7000012050002", GtfsJpProfile::V4, false),
        ("A", GtfsJpProfile::V4, false), // any id is allowed in V4
        ("300012345678", GtfsJpProfile::V4, false),
    ] {
        let agency = format!(
            "agency_id,agency_name,agency_url,agency_timezone,agency_lang\n{agency_id},Test,https://example.jp,Asia/Tokyo,ja\n"
        );
        let result = validate(&[("agency.txt", &agency)], profile);
        assert_eq!(
            !select(&result.notices, "JPN_038").is_empty(),
            fires,
            "{agency_id} {profile:?}"
        );
    }
}

fn fires(extra: &[(&str, &str)], profile: GtfsJpProfile, rule: &str) -> usize {
    select(&validate(extra, profile).notices, rule).len()
}

#[test]
fn jpn_039_stops_outside_japan() {
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,One,35,139,0,Z\nS2,Two,139.5,35.5,0,\n";
    let r = validate(&[("stops.txt", stops)], GtfsJpProfile::Auto);
    let hits = select(&r.notices, "JPN_039");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].message.contains("swapped"), "{}", hits[0].message);
    assert_eq!(fires(&[], GtfsJpProfile::Auto, "JPN_039"), 0);
}

#[test]
fn jpn_040_v4_recommended_fields() {
    let r = validate(&[], GtfsJpProfile::V4);
    let fields: Vec<_> = select(&r.notices, "JPN_040")
        .iter()
        .filter_map(|n| n.field.clone())
        .collect();
    for f in ["agency_phone", "route_color", "trip_headsign", "direction_id", "stop_headsign", "feed_contact_email"] {
        assert!(fields.iter().any(|x| x == f), "{f}: {fields:?}");
    }
    assert_eq!(fires(&[], GtfsJpProfile::Auto, "JPN_040"), 0);
}

#[test]
fn jpn_041_half_width_reading() {
    let tr = "table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,ｼﾔｸｼｮ,S1\n";
    assert_eq!(fires(&[("translations.txt", tr)], GtfsJpProfile::Auto, "JPN_041"), 1);
    let tr = "table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,シヤクショ,S1\n";
    assert_eq!(fires(&[("translations.txt", tr)], GtfsJpProfile::Auto, "JPN_041"), 0);
}

#[test]
fn jpn_042_unneeded_fields_v4() {
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id,tts_stop_name\nS1,One,35,139,0,Z,ワン\nS2,Two,35.001,139,0,,\n";
    assert_eq!(fires(&[("stops.txt", stops)], GtfsJpProfile::V4, "JPN_042"), 1);
    assert_eq!(fires(&[("stops.txt", stops)], GtfsJpProfile::Auto, "JPN_042"), 0);
}

#[test]
fn jpn_043_flex_files() {
    let lg = "location_group_id,location_group_name\nG1,Zone\n";
    assert_eq!(fires(&[("location_groups.txt", lg)], GtfsJpProfile::Auto, "JPN_043"), 1);
    assert_eq!(fires(&[], GtfsJpProfile::Auto, "JPN_043"), 0);
}

#[test]
fn jpn_044_feed_version_date_v4() {
    let fi = |v: &str| format!("feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date,feed_version\nTest,https://example.jp,ja,20260101,20271231,{v}\n");
    for (version, expected) in [("test", 1), ("v3", 1), ("20260401_1", 0), ("2026-04-01", 0), ("R8.4改正_20260401", 0)] {
        assert_eq!(fires(&[("feed_info.txt", &fi(version))], GtfsJpProfile::V4, "JPN_044"), expected, "{version}");
    }
}

#[test]
fn jpn_045_phone_without_hyphen() {
    let ag = |p: &str| format!("agency_id,agency_name,agency_url,agency_timezone,agency_lang,agency_phone\nA,Test,https://example.jp,Asia/Tokyo,ja,{p}\n");
    assert_eq!(fires(&[("agency.txt", &ag("0352538111"))], GtfsJpProfile::Auto, "JPN_045"), 1);
    assert_eq!(fires(&[("agency.txt", &ag("03-5253-8111"))], GtfsJpProfile::Auto, "JPN_045"), 0);
    assert_eq!(fires(&[("agency.txt", &ag("110"))], GtfsJpProfile::Auto, "JPN_045"), 0);
}

#[test]
fn jpn_046_and_047_platforms() {
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id,platform_code\nS1,東西駅 1番のりば,35,139,0,Z,１\nS2,博多駅(JR),35.001,139,0,,2\n";
    assert_eq!(fires(&[("stops.txt", stops)], GtfsJpProfile::Auto, "JPN_046"), 1);
    let r = validate(&[("stops.txt", stops)], GtfsJpProfile::Auto);
    let hits = select(&r.notices, "JPN_047");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].message.starts_with("1 stop names"), "{}", hits[0].message);
    // A stop whose name only mentions a boarding place, without a number, is not flagged.
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,空港バスのりば,35,139,0,Z\nS2,のりばA前,35.001,139,0,\n";
    let r = validate(&[("stops.txt", stops)], GtfsJpProfile::Auto);
    let hits = select(&r.notices, "JPN_047");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].message.contains("S2"), "{}", hits[0].message);
}

#[test]
fn jpn_048_english_stop_name_v4() {
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,東西駅,35,139,0,Z\nS2,南北,35.001,139,0,\n";
    let tr = "table_name,field_name,language,translation,record_id\nstops,stop_name,en,Tozai Station,S1\n";
    let r = validate(&[("stops.txt", stops), ("translations.txt", tr)], GtfsJpProfile::V4);
    let hits = select(&r.notices, "JPN_048");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].message.starts_with("1 Japanese"), "{}", hits[0].message);
    assert_eq!(fires(&[("stops.txt", stops), ("translations.txt", tr)], GtfsJpProfile::Auto, "JPN_048"), 0);
}

#[test]
fn jpn_021_marks_alone_are_not_a_reading() {
    for (reading, expected) in [
        ("・・・", 1),
        ("ーーー", 1),
        ("ヽヾ", 1),
        ("ｰｰ", 1),
        ("ワン", 0),
        ("ｼﾔｸｼｮ", 0),
        ("ゆー・わん", 0),
    ] {
        let translations = format!(
            "table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,{reading},S1\n"
        );
        let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,一号,35,139,0,Z\nS2,二号,35.001,139,0,\n";
        let hits = validate(&[("stops.txt", stops), ("translations.txt", &translations)], GtfsJpProfile::Auto)
            .notices
            .into_iter()
            .filter(|n| n.rule_id == "JPN_021" && n.entity_id.as_deref() == Some("S1"))
            .count();
        assert_eq!(hits, expected, "{reading}");
    }
}

#[test]
fn jpn_049_non_kana_letters_in_reading() {
    for (reading, expected) in [
        ("しもうはら４", 1),
        ("Aけいとう", 1),
        ("せんたー前", 1),
        ("いち①", 1),
        ("はがてらす（はがしみん）", 0),
        ("きたの しやくしょまえ", 0),
        ("さんゆ～かんまえ", 0),
        ("ゆー・わん", 0),
        ("東西", 0), // no kana at all: JPN_021, not JPN_049
    ] {
        let tr = format!("table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,{reading},S1\n");
        assert_eq!(fires(&[("translations.txt", &tr)], GtfsJpProfile::Auto, "JPN_049"), expected, "{reading}");
    }
}

#[test]
fn jpn_046_047_enclosed_digits_and_brackets() {
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id,platform_code\nS1,那覇空港(1番のりば),35,139,0,Z,①\nS2,バスターミナル（1のりば）,35.001,139,0,,2\n";
    assert_eq!(fires(&[("stops.txt", stops)], GtfsJpProfile::Auto, "JPN_046"), 1);
    let r = validate(&[("stops.txt", stops)], GtfsJpProfile::Auto);
    let hits = select(&r.notices, "JPN_047");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].message.starts_with("2 stop names"), "{}", hits[0].message);
}

#[test]
fn jpn_048_all_recommended_fields_v4() {
    let routes = "route_id,agency_id,route_short_name,route_long_name,route_type\nR1,A,1,東西線,3\n";
    let trips = "route_id,service_id,trip_id,trip_headsign\nR1,SVC,T1,渋谷\n";
    let tr = "table_name,field_name,language,translation,record_id,field_value\nstops,stop_name,en,One,S1,\ntrips,trip_headsign,en,Shibuya,,渋谷\n";
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,一,35,139,0,Z\nS2,Two,35.001,139,0,\n";
    let r = validate(&[("routes.txt", routes), ("trips.txt", trips), ("translations.txt", tr), ("stops.txt", stops)], GtfsJpProfile::V4);
    let fields: Vec<_> = select(&r.notices, "JPN_048").iter().filter_map(|n| n.field.clone()).collect();
    // route_short_name "1" is not Japanese; stop and headsign are translated.
    assert_eq!(fields, vec!["routes.route_long_name".to_string()], "{fields:?}");
}

#[test]
fn jpn_050_phone_with_text() {
    for (phone, expected) in [("0574-25-2111(内線249)", 1), ("０３-5253-8111", 1), ("03-5253-8111", 0), ("+81-3-5253-8111", 0), ("0352538111", 0)] {
        let agency = format!("agency_id,agency_name,agency_url,agency_timezone,agency_lang,agency_phone\nA,Test,https://example.jp,Asia/Tokyo,ja,{phone}\n");
        assert_eq!(fires(&[("agency.txt", &agency)], GtfsJpProfile::Auto, "JPN_050"), expected, "{phone}");
    }
}

#[test]
fn jpn_051_url_with_non_ascii() {
    let fi = "feed_publisher_name,feed_publisher_url,feed_lang\nTest,https://ｗｗｗ.example.jp,ja\n";
    assert_eq!(fires(&[("feed_info.txt", fi)], GtfsJpProfile::Auto, "JPN_051"), 1);
    assert_eq!(fires(&[], GtfsJpProfile::Auto, "JPN_051"), 0);
}

#[test]
fn jpn_052_route_colors_together() {
    for (colors, expected) in [("FF0000,", 1), (",FFFFFF", 1), ("FF0000,FFFFFF", 0), (",", 0)] {
        let routes = format!("route_id,agency_id,route_short_name,route_type,route_color,route_text_color\nR1,A,1,3,{colors}\n");
        assert_eq!(fires(&[("routes.txt", &routes)], GtfsJpProfile::Auto, "JPN_052"), expected, "{colors}");
    }
}

#[test]
fn jpn_053_dash_for_long_vowel() {
    for (reading, expected) in [("ぶる－こまち", 1), ("せんた-", 1), ("ぶるーこまち", 0), ("あおばだい1-17-5", 0)] {
        let tr = format!("table_name,field_name,language,translation,record_id\nstops,stop_name,ja-Hrkt,{reading},S1\n");
        assert_eq!(fires(&[("translations.txt", &tr)], GtfsJpProfile::Auto, "JPN_053"), expected, "{reading}");
    }
}

#[test]
fn jpn_034_exception_on_one_service_does_not_excuse_another() {
    let calendar = "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nSVC,1,1,1,1,1,0,0,20260101,20261231\nSVC2,1,1,1,1,1,0,0,20260101,20261231\n";
    let trips = "route_id,service_id,trip_id\nR1,SVC,T1\nR1,SVC2,T2\n";
    let mut rows = String::from("service_id,date,exception_type\n");
    for d in [
        "20260101", "20260112", "20260211", "20260223", "20260320", "20260429", "20260504",
        "20260505", "20260506", "20260720", "20260811", "20260921", "20260922", "20260923",
        "20261012", "20261103", "20261123",
    ] {
        rows.push_str(&format!("SVC,{d},2\n"));
    }
    // SVC is handled on every holiday, SVC2 runs as usual → finding.
    let files = [("calendar.txt", calendar), ("trips.txt", trips), ("calendar_dates.txt", rows.as_str())];
    let r = validate(&files, GtfsJpProfile::Auto);
    let hits = select(&r.notices, "JPN_034");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].entity_id.as_deref(), Some("SVC2"));
    // SVC handles every holiday, so the finding must not say nothing is handled.
    assert_eq!(variant(hits[0]), None, "{}", hits[0].message);
    // Both handled → silent.
    let both = format!("{rows}{}", rows.lines().skip(1).map(|l| l.replacen("SVC,", "SVC2,", 1) + "\n").collect::<String>());
    let files = [("calendar.txt", calendar), ("trips.txt", trips), ("calendar_dates.txt", both.as_str())];
    assert_eq!(fires(&files, GtfsJpProfile::Auto, "JPN_034"), 0);
}

#[test]
fn jpn_044_separated_date_must_be_real() {
    let fi = |v: &str| format!("feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date,feed_version\nTest,https://example.jp,ja,20260101,20271231,{v}\n");
    for (version, expected) in [("2026-04-01", 0), ("2026/4/1_2", 0), ("2026-99-99", 1), ("2026-02-30", 1), ("20261301_1", 1)] {
        assert_eq!(fires(&[("feed_info.txt", &fi(version))], GtfsJpProfile::V4, "JPN_044"), expected, "{version}");
    }
}

#[test]
fn jpn_045_050_attribution_phone_points_at_attributions() {
    let attr = |p: &str| format!("attribution_id,organization_name,is_producer,attribution_phone\nAT1,Org,1,{p}\n");
    for (rule, phone) in [("JPN_045", "0352538111"), ("JPN_050", "0574-25-2111(内線249)")] {
        let a = attr(phone);
        let r = validate(&[("attributions.txt", &a)], GtfsJpProfile::Auto);
        let hits = select(&r.notices, rule);
        assert_eq!(hits.len(), 1, "{rule} {hits:?}");
        assert_eq!(hits[0].file.as_deref(), Some("attributions.txt"), "{rule}");
        assert_eq!(hits[0].field.as_deref(), Some("attribution_phone"), "{rule}");
    }
}

#[test]
fn jpn_048_stop_headsign_record_translation_covers_only_its_row() {
    let trips = "route_id,service_id,trip_id\nR1,SVC,T1\n";
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,One,35,139,0,Z\nS2,Two,35.001,139,0,\n";
    let st = "trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\nT1,08:00:00,08:00:00,S1,1,渋谷\nT1,08:10:00,08:10:00,S2,2,新宿\n";
    let field_hits = |tr: &str| {
        let r = validate(&[("trips.txt", trips), ("stops.txt", stops), ("stop_times.txt", st), ("translations.txt", tr)], GtfsJpProfile::V4);
        select(&r.notices, "JPN_048").iter().filter(|n| n.field.as_deref() == Some("stop_times.stop_headsign")).map(|n| n.message.clone()).collect::<Vec<_>>()
    };
    let one = "table_name,field_name,language,translation,record_id,record_sub_id\nstop_times,stop_headsign,en,Shibuya,T1,1\n";
    let hits = field_hits(one);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].contains("新宿") && !hits[0].contains("渋谷"), "{}", hits[0]);
    let both = format!("{one}stop_times,stop_headsign,en,Shinjuku,T1,2\n");
    assert!(field_hits(&both).is_empty());
}

#[test]
fn jpn_034_exceptions_that_are_not_holiday_evidence() {
    let holidays = [
        "20260101", "20260112", "20260211", "20260223", "20260320", "20260429", "20260504",
        "20260505", "20260506", "20260720", "20260811", "20260921", "20260922", "20260923",
        "20261012", "20261103", "20261123",
    ];
    // A removal on a service that does not run that day (Saturday only) is no evidence
    // for the weekday service.
    let calendar = "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nWD,1,1,1,1,1,0,0,20260101,20261231\nSAT,0,0,0,0,0,1,0,20260101,20261231\n";
    let trips = "route_id,service_id,trip_id\nR1,WD,T1\nR1,SAT,T2\n";
    let rows = format!("service_id,date,exception_type\n{}", holidays.iter().map(|d| format!("SAT,{d},2\n")).collect::<String>());
    let files = [("calendar.txt", calendar), ("trips.txt", trips), ("calendar_dates.txt", rows.as_str())];
    let r = validate(&files, GtfsJpProfile::Auto);
    let hits = select(&r.notices, "JPN_034");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].entity_id.as_deref(), Some("WD"));
    // exception_type=3 is invalid and does not count as a removal.
    let calendar = "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nWD,1,1,1,1,1,0,0,20260101,20261231\n";
    let trips = "route_id,service_id,trip_id\nR1,WD,T1\n";
    let rows = format!("service_id,date,exception_type\n{}", holidays.iter().map(|d| format!("WD,{d},3\n")).collect::<String>());
    let files = [("calendar.txt", calendar), ("trips.txt", trips), ("calendar_dates.txt", rows.as_str())];
    assert_eq!(fires(&files, GtfsJpProfile::Auto, "JPN_034"), 1);
}

#[test]
fn jpn_044_japanese_date_forms() {
    let fi = |v: &str| format!("feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date,feed_version\nTest,https://example.jp,ja,20260101,20271231,{v}\n");
    for (version, expected) in [
        ("2025 年 4 月 1 日改正ダイヤ", 0), // MLIT's own example
        ("2025年4月1日改正ダイヤ_2025年4月8日修正", 0),
        ("2025/04/01 改正-見える化 ver2.6g", 0),
        ("令和7年4月1日改正", 0),
        ("令和元年5月1日", 0),
        ("R7.4.1改正", 0),
        ("平成31年4月1日", 0),
        ("２０２６０４０１", 0),
        ("令和7年2月30日", 1),
        ("ver2.6g", 1),
        ("第3版", 1),
        ("2026年10月版Ver1.1", 1),
        ("2026年4月改正V3", 1),
    ] {
        assert_eq!(fires(&[("feed_info.txt", &fi(version))], GtfsJpProfile::V4, "JPN_044"), expected, "{version}");
    }
}

#[test]
fn jpn_045_050_051_one_finding_per_file() {
    let agency = "agency_id,agency_name,agency_url,agency_timezone,agency_lang,agency_phone\nA,Test,https://example.jp,Asia/Tokyo,ja,0352538111\n";
    let attr = "attribution_id,organization_name,is_producer,attribution_phone,attribution_url\nAT1,Org,1,0352538111,https://ｗｗｗ.example.jp\n";
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id,stop_url\nS1,One,35,139,0,Z,https://例え.jp/停留所\nS2,Two,35.001,139,0,,\n";
    let r = validate(&[("agency.txt", agency), ("attributions.txt", attr), ("stops.txt", stops)], GtfsJpProfile::Auto);
    let place = |rule: &str| {
        let mut v: Vec<(String, String)> = select(&r.notices, rule)
            .iter()
            .map(|n| (n.file.clone().unwrap_or_default(), n.field.clone().unwrap_or_default()))
            .collect();
        v.sort();
        v
    };
    assert_eq!(place("JPN_045"), vec![("agency.txt".into(), "agency_phone".into()), ("attributions.txt".into(), "attribution_phone".into())]);
    assert_eq!(place("JPN_051"), vec![("attributions.txt".into(), "attribution_url".into()), ("stops.txt".into(), "stop_url".into())]);
}

#[test]
fn jpn_048_record_sub_id_is_numeric() {
    let trips = "route_id,service_id,trip_id\nR1,SVC,T1\n";
    let stops = "stop_id,stop_name,stop_lat,stop_lon,location_type,zone_id\nS1,One,35,139,0,Z\nS2,Two,35.001,139,0,\n";
    let st = "trip_id,arrival_time,departure_time,stop_id,stop_sequence,stop_headsign\nT1,08:00:00,08:00:00,S1,1,渋谷\nT1,08:10:00,08:10:00,S2,2,渋谷\n";
    let tr = "table_name,field_name,language,translation,record_id,record_sub_id\nstop_times,stop_headsign,en,Shibuya,T1,001\nstop_times,stop_headsign,en,Shibuya,T1,02\n";
    let r = validate(&[("trips.txt", trips), ("stops.txt", stops), ("stop_times.txt", st), ("translations.txt", tr)], GtfsJpProfile::V4);
    assert!(
        !select(&r.notices, "JPN_048").iter().any(|n| n.field.as_deref() == Some("stop_times.stop_headsign")),
        "001 and 02 name stop_sequence 1 and 2"
    );
}

#[test]
fn jpn_052_names_the_missing_field() {
    let routes = "route_id,agency_id,route_short_name,route_type,route_color,route_text_color\nR1,A,1,3,FF0000,\nR2,A,2,3,,FFFFFF\n";
    let r = validate(&[("routes.txt", routes)], GtfsJpProfile::Auto);
    let mut fields: Vec<String> = select(&r.notices, "JPN_052").iter().filter_map(|n| n.field.clone()).collect();
    fields.sort();
    assert_eq!(fields, vec!["route_color".to_string(), "route_text_color".to_string()]);
}

#[test]
fn jpn_034_lists_every_affected_service() {
    let calendar = "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\nA,1,1,1,1,1,0,0,20260101,20261231\nB,1,1,1,1,1,0,0,20260101,20261231\nC,1,1,1,1,1,0,0,20260101,20261231\n";
    let trips = "route_id,service_id,trip_id\nR1,A,T1\nR1,B,T2\nR1,C,T3\n";
    let r = validate(&[("calendar.txt", calendar), ("trips.txt", trips)], GtfsJpProfile::Auto);
    let hits = select(&r.notices, "JPN_034");
    assert_eq!(hits.len(), 1);
    let d = hits[0].details.as_ref().unwrap();
    assert_eq!(d.get("affected_services").map(String::as_str), Some("3"));
    assert_eq!(d.get("example_service_ids").map(String::as_str), Some("A, B, C"));
}
