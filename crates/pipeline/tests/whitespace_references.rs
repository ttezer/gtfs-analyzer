//! Whitespace around an ID is `DQ_016`'s finding, not a missing record (`whitespace_fk.rs`).
//!
//! Every reference rule is measured three ways on one feed that uses every reference:
//! padding in the defining file, padding in the referring file, and an ID that is missing however
//! it is written. The last one guards against hiding real errors.

use gtfs_core::{Notice, Severity};
use gtfs_pipeline::{validate_bytes, ValidateResult, ValidatorConfig};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

type Feed = BTreeMap<&'static str, String>;

const FEED: &[(&str, &str)] = &[
    (
        "calendar_dates.txt",
        "service_id,date,exception_type\n\
         SV2,20260819,1\n\
         SV2,20260820,1\n\
         SV2,20260821,1\n",
    ),
    ("agency_jp.txt", "agency_id,agency_official_name\nA1,Official\n"),
    ("office_jp.txt", "office_id,office_name\nO1,Office\n"),
    ("pattern_jp.txt", "jp_pattern_id\nP1\n"),
    ("routes_jp.txt", "route_id\nR1\n"),
    (
        "locations.geojson",
        r#"{"type":"FeatureCollection","features":[{"id":"Z1","type":"Feature","properties":{},
        "geometry":{"type":"Polygon","coordinates":[[[29,41],[29.1,41],[29.1,41.1],[29,41]]]}}]}"#,
    ),
    (
        "agency.txt",
        "agency_id,agency_name,agency_url,agency_timezone\n\
         A1,One,http://a.com,Europe/Istanbul\n\
         A2,Two,http://b.com,Europe/Istanbul\n",
    ),
    (
        "levels.txt",
        "level_id,level_index,level_name\n\
         L1,0,G\n\
         L2,1,U\n",
    ),
    (
        "stops.txt",
        "stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station,level_id,zone_id\n\
         ST,Main Station,41.0,29.0,1,,,\n\
         S1,Platform One,41.0001,29.0001,0,ST,L1,Z1A\n\
         E1,Entrance,41.0002,29.0002,2,ST,L2,\n\
         S2,Second Stop,41.02,29.02,0,,,Z2A\n\
         S3,Third Stop,41.04,29.04,0,,,Z3A\n",
    ),
    (
        "routes.txt",
        "route_id,agency_id,route_short_name,route_long_name,route_type,network_id,jp_office_id,jp_parent_route_id\n\
         R1,A1,1,First Line,3,,O1,\n\
         R2,A2,2,Second Line,3,,O1,R1\n",
    ),
    (
        "calendar.txt",
        "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
         SV,1,1,1,1,1,1,1,20260101,20271231\n",
    ),
    (
        "shapes.txt",
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n\
         SH1,41.0001,29.0001,1\n\
         SH1,41.02,29.02,2\n\
         SH1,41.04,29.04,3\n",
    ),
    (
        "trips.txt",
        "route_id,service_id,trip_id,trip_headsign,shape_id,jp_office_id,jp_pattern_id,block_id,direction_id\n\
         R1,SV,T1,Third Stop,SH1,O1,P1,B1,0\n\
         R2,SV,T2,Third Stop,SH1,O1,P1,B1,1\n\
         R1,SV2,T3,Zone,,O1,P1,,0\n",
    ),
    (
        "booking_rules.txt",
        "booking_rule_id,booking_type,prior_notice_duration_min,phone_number,prior_notice_last_day,prior_notice_last_time,prior_notice_service_id\n\
         BR,1,60,+902120000000,,,\n\
         BR2,2,,+902120000000,1,12:00:00,SV\n",
    ),
    (
        "location_groups.txt",
        "location_group_id,location_group_name\n\
         LG,Group\n",
    ),
    (
        "location_group_stops.txt",
        "location_group_id,stop_id\n\
         LG,S2\n\
         LG,S3\n",
    ),
    (
        "stop_times.txt",
        "trip_id,arrival_time,departure_time,stop_id,location_group_id,stop_sequence,start_pickup_drop_off_window,end_pickup_drop_off_window,pickup_type,drop_off_type,pickup_booking_rule_id,drop_off_booking_rule_id,location_id\n\
         T1,08:00:00,08:00:00,S1,,1,,,,,,,\n\
         T1,08:10:00,08:10:00,S2,,2,,,,,,,\n\
         T1,08:20:00,08:20:00,S3,,3,,,,,,,\n\
         T2,09:00:00,09:00:00,S1,,1,,,,,,,\n\
         T2,09:10:00,09:10:00,S2,,2,,,,,,,\n\
         T2,09:20:00,09:20:00,S3,,3,,,,,,,\n\
         T3,,,,LG,1,08:00:00,10:00:00,2,1,BR,BR,\n\
         T3,,,,LG,2,10:00:00,12:00:00,1,2,BR,BR,\n\
         T3,,,,,3,12:00:00,14:00:00,2,2,BR,BR,Z1\n",
    ),
    (
        "frequencies.txt",
        "trip_id,start_time,end_time,headway_secs\n\
         T1,08:00:00,10:00:00,600\n",
    ),
    (
        "transfers.txt",
        "from_stop_id,to_stop_id,from_route_id,to_route_id,from_trip_id,to_trip_id,transfer_type\n\
         S2,S3,,,,,0\n\
         S1,S2,R1,R2,,,0\n\
         S2,S2,R1,R2,T1,T2,1\n",
    ),
    (
        "pathways.txt",
        "pathway_id,from_stop_id,to_stop_id,pathway_mode,is_bidirectional\n\
         P1,E1,S1,1,1\n",
    ),
    (
        "fare_attributes.txt",
        "fare_id,price,currency_type,payment_method,transfers,agency_id\n\
         F1,1.00,USD,0,0,A1\n",
    ),
    (
        "fare_rules.txt",
        "fare_id,route_id,origin_id,destination_id,contains_id\n\
         F1,R1,Z1A,Z2A,Z3A\n",
    ),
    (
        "areas.txt",
        "area_id,area_name\n\
         AR1,One\n\
         AR2,Two\n",
    ),
    (
        "stop_areas.txt",
        "area_id,stop_id\n\
         AR1,S1\n\
         AR2,S2\n",
    ),
    (
        "networks.txt",
        "network_id,network_name\n\
         N1,Net\n\
         N2,Second net\n",
    ),
    (
        "route_networks.txt",
        "network_id,route_id\n\
         N1,R1\n",
    ),
    (
        "timeframes.txt",
        "timeframe_group_id,start_time,end_time,service_id\n\
         TF,00:00:00,24:00:00,SV\n",
    ),
    (
        "fare_media.txt",
        "fare_media_id,fare_media_name,fare_media_type\n\
         FM,Card,2\n",
    ),
    (
        "rider_categories.txt",
        "rider_category_id,rider_category_name,is_default_fare_category\n\
         RC,Adult,1\n",
    ),
    (
        "fare_products.txt",
        "fare_product_id,fare_product_name,rider_category_id,fare_media_id,amount,currency\n\
         FP,Single,RC,FM,1.00,USD\n",
    ),
    (
        "fare_leg_rules.txt",
        "leg_group_id,network_id,from_area_id,to_area_id,from_timeframe_group_id,to_timeframe_group_id,fare_product_id\n\
         G1,N2,AR1,AR2,TF,TF,FP\n",
    ),
    (
        "fare_transfer_rules.txt",
        "from_leg_group_id,to_leg_group_id,transfer_count,fare_transfer_type,fare_product_id\n\
         G1,G1,1,0,FP\n",
    ),
    (
        "fare_leg_join_rules.txt",
        "from_network_id,to_network_id,from_stop_id,to_stop_id\n\
         N2,N2,S2,S2\n",
    ),
    (
        "attributions.txt",
        "attribution_id,agency_id,route_id,trip_id,organization_name,is_producer\n\
         X1,A1,,,Org,1\n\
         X2,,R1,,Org,1\n\
         X3,,,T1,Org,1\n",
    ),
    (
        "translations.txt",
        "table_name,field_name,language,translation,record_id\n\
         stops,stop_name,en,Second,S2\n\
         routes,route_long_name,en,First,R1\n\
         trips,trip_headsign,en,Third,T1\n\
         agency,agency_name,en,One,A1\n",
    ),
    (
        "feed_info.txt",
        "feed_publisher_name,feed_publisher_url,feed_lang,feed_start_date,feed_end_date,default_lang\n\
         P,http://p.com,tr,20260101,20271231,tr\n",
    ),
    (
        "notices.txt",
        "notice_id,display_text\n\
         NT,Hello riders\n",
    ),
    (
        "trip_segments.txt",
        "trip_segment_id,trip_id,from_stop_sequence,to_stop_sequence\n\
         TS,T1,1,2\n",
    ),
    (
        "notice_assignments.txt",
        "notice_id,table_name,record_id\n\
         NT,routes,R1\n\
         NT,trips,T1\n\
         NT,trip_segments,TS\n",
    ),
];

/// Defining file and column → the rules that look its IDs up.
const TARGETS: &[(&str, &str, &[&str])] = &[
    ("agency.txt", "agency_id", &["RTS_002", "FAR_008", "ATR_010", "XFL_015", "TRN_004", "XFL_014", "JPN_003"]),
    ("levels.txt", "level_id", &["STP_015"]),
    (
        "stops.txt",
        "stop_id",
        &[
            "STM_002", "STP_009", "TRF_003", "PTH_002", "PTH_003", "SAR_002", "XFL_023", "FLJ_003",
            "FLJ_004", "TRN_004", "XFL_014",
        ],
    ),
    (
        "routes.txt",
        "route_id",
        &[
            "TRP_002", "FRL_002", "NET_003", "TRF_008", "TRF_009", "ATR_011", "XFL_015", "TRN_004",
            "XFL_014", "NTC_006", "JPN_015",
        ],
    ),
    ("calendar.txt", "service_id", &["TRP_003", "TFR_002", "BKR_015"]),
    ("office_jp.txt", "office_id", &["JPN_002"]),
    ("shapes.txt", "shape_id", &["TRP_004"]),
    (
        "trips.txt",
        "trip_id",
        &[
            "STM_001", "FRQ_001", "TRF_006", "TRF_007", "NTC_008", "ATR_012", "XFL_015", "TRN_004",
            "XFL_014", "NTC_006",
        ],
    ),
    ("booking_rules.txt", "booking_rule_id", &["BKR_017", "BKR_018"]),
    ("location_groups.txt", "location_group_id", &["XFL_022", "XFL_024"]),
    ("fare_attributes.txt", "fare_id", &["FRL_001"]),
    ("areas.txt", "area_id", &["SAR_001", "FLG_003", "FLG_004"]),
    ("networks.txt", "network_id", &["NET_002", "FLG_002", "FLJ_001", "FLJ_002"]),
    ("timeframes.txt", "timeframe_group_id", &["FLG_005", "FLG_006"]),
    ("fare_media.txt", "fare_media_id", &["FPD_004"]),
    ("rider_categories.txt", "rider_category_id", &["FPD_005"]),
    ("fare_products.txt", "fare_product_id", &["FLG_001", "FTR_004"]),
    ("fare_leg_rules.txt", "leg_group_id", &["FTR_002", "FTR_003"]),
    ("notices.txt", "notice_id", &["NTC_004"]),
    ("trip_segments.txt", "trip_segment_id", &["NTC_006"]),
];

/// Referring file and column → its rule.
const REFERENCES: &[(&str, &str, &str)] = &[
    ("routes.txt", "agency_id", "RTS_002"),
    ("fare_attributes.txt", "agency_id", "FAR_008"),
    ("attributions.txt", "agency_id", "ATR_010"),
    ("attributions.txt", "route_id", "ATR_011"),
    ("attributions.txt", "trip_id", "ATR_012"),
    ("attributions.txt", "trip_id", "XFL_015"),
    ("stops.txt", "level_id", "STP_015"),
    ("stops.txt", "parent_station", "STP_009"),
    ("transfers.txt", "from_stop_id", "TRF_003"),
    ("transfers.txt", "from_trip_id", "TRF_006"),
    ("transfers.txt", "to_trip_id", "TRF_007"),
    ("transfers.txt", "from_route_id", "TRF_008"),
    ("transfers.txt", "to_route_id", "TRF_009"),
    ("pathways.txt", "from_stop_id", "PTH_002"),
    ("pathways.txt", "to_stop_id", "PTH_003"),
    ("stop_areas.txt", "stop_id", "SAR_002"),
    ("stop_areas.txt", "area_id", "SAR_001"),
    ("location_group_stops.txt", "stop_id", "XFL_023"),
    ("location_group_stops.txt", "location_group_id", "XFL_022"),
    ("fare_leg_join_rules.txt", "from_network_id", "FLJ_001"),
    ("fare_leg_join_rules.txt", "to_network_id", "FLJ_002"),
    ("fare_leg_join_rules.txt", "from_stop_id", "FLJ_003"),
    ("fare_leg_join_rules.txt", "to_stop_id", "FLJ_004"),
    ("trips.txt", "route_id", "TRP_002"),
    ("fare_rules.txt", "route_id", "FRL_002"),
    ("fare_rules.txt", "origin_id", "FRL_003"),
    ("fare_rules.txt", "destination_id", "FRL_004"),
    ("fare_rules.txt", "contains_id", "FRL_005"),
    ("fare_rules.txt", "fare_id", "FRL_001"),
    ("route_networks.txt", "route_id", "NET_003"),
    ("route_networks.txt", "network_id", "NET_002"),
    ("timeframes.txt", "service_id", "TFR_002"),
    ("frequencies.txt", "trip_id", "FRQ_001"),
    ("stop_times.txt", "trip_id", "STM_001"),
    ("stop_times.txt", "pickup_booking_rule_id", "BKR_017"),
    ("stop_times.txt", "drop_off_booking_rule_id", "BKR_018"),
    ("stop_times.txt", "location_group_id", "XFL_024"),
    ("fare_products.txt", "fare_media_id", "FPD_004"),
    ("fare_products.txt", "rider_category_id", "FPD_005"),
    ("fare_leg_rules.txt", "fare_product_id", "FLG_001"),
    ("fare_leg_rules.txt", "network_id", "FLG_002"),
    ("fare_leg_rules.txt", "from_area_id", "FLG_003"),
    ("fare_leg_rules.txt", "to_area_id", "FLG_004"),
    ("fare_leg_rules.txt", "from_timeframe_group_id", "FLG_005"),
    ("fare_leg_rules.txt", "to_timeframe_group_id", "FLG_006"),
    ("fare_transfer_rules.txt", "from_leg_group_id", "FTR_002"),
    ("fare_transfer_rules.txt", "to_leg_group_id", "FTR_003"),
    ("fare_transfer_rules.txt", "fare_product_id", "FTR_004"),
    ("trip_segments.txt", "trip_id", "NTC_008"),
    ("notice_assignments.txt", "notice_id", "NTC_004"),
    ("notice_assignments.txt", "record_id", "NTC_006"),
    ("booking_rules.txt", "prior_notice_service_id", "BKR_015"),
    ("agency_jp.txt", "agency_id", "JPN_003"),
    ("routes_jp.txt", "route_id", "JPN_015"),
    ("trips.txt", "jp_office_id", "JPN_002"),
    ("trips.txt", "jp_pattern_id", "JPN_018"),
    ("trips.txt", "service_id", "TRP_003"),
    ("trips.txt", "shape_id", "TRP_004"),
    ("stop_times.txt", "stop_id", "STM_002"),
    ("stop_times.txt", "location_id", "XFL_025"),
    ("translations.txt", "record_id", "TRN_004"),
    ("translations.txt", "record_id", "XFL_014"),
];

fn feed() -> Feed {
    FEED.iter().map(|(n, t)| (*n, t.to_string())).collect()
}

/// The feed with every filled value of one column rewritten.
fn rewrite(file: &'static str, column: &str, f: impl Fn(&str) -> String) -> Feed {
    let mut feed = feed();
    let text = feed.get_mut(file).expect(file);
    let mut lines = text.lines();
    let header = lines.next().expect("header").to_string();
    let index = header.split(',').position(|c| c == column).expect(column);
    let mut out = header + "\n";
    for line in lines {
        let mut cells: Vec<String> = line.split(',').map(str::to_string).collect();
        if !cells[index].is_empty() {
            cells[index] = f(&cells[index]);
        }
        out += &(cells.join(",") + "\n");
    }
    *text = out;
    feed
}

/// Two ways of writing the same ID with whitespace. In the second one the quotes belong to the
/// value too, because whitespace stands before them.
fn padded_forms(id: &str) -> [String; 2] {
    [format!("{id} "), format!(" \"{id}\"")]
}

/// Reported rules, and file → rules declared under its DQ_016 finding.
fn run(feed: &Feed) -> (BTreeSet<String>, BTreeMap<String, String>) {
    let notices = notices(feed);
    let declared = notices
        .iter()
        .filter(|n| n.rule_id == "DQ_016")
        .filter_map(|n| {
            let rules = n.details.as_ref()?.get("suppressed_derivative_rules")?;
            Some((n.file.clone()?, rules.clone()))
        })
        .collect();
    let rules = notices.iter().map(|n| n.rule_id.clone()).collect();
    (rules, declared)
}

fn notices(feed: &Feed) -> Vec<Notice> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in feed {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let result = validate_bytes(&bytes, &ValidatorConfig::default(), 20_260_820);
    let ValidateResult::Ok(result) = result else {
        panic!("ValidateResult::Ok expected: {result:?}");
    };
    result.notices
}

#[test]
fn the_clean_feed_has_no_reference_finding() {
    let (rules, _) = run(&feed());
    for (_, _, expected) in TARGETS {
        for rule in *expected {
            assert!(!rules.contains(*rule), "{rule}");
        }
    }
    for (_, _, rule) in REFERENCES {
        assert!(!rules.contains(*rule), "{rule}");
    }
}

#[test]
fn padding_in_the_defining_file_is_declared_there() {
    let mut wrong = Vec::new();
    for (file, column, expected) in TARGETS {
        for form in 0..2 {
            let (rules, declared) = run(&rewrite(file, column, |id| padded_forms(id)[form].clone()));
            let declared = declared.get(*file).cloned().unwrap_or_default();
            for rule in *expected {
                if rules.contains(*rule) || !declared.contains(rule) {
                    wrong.push(format!("{file}.{column} #{form}: {rule}, declared '{declared}'"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The defining file is padded AND lacks the ID: a DQ_016 finding exists, yet trimming repairs
/// nothing, so every rule must still report.
#[test]
fn an_id_missing_even_after_trimming_is_reported() {
    for (file, column, expected) in TARGETS {
        let (rules, _) = run(&rewrite(file, column, |id| format!("OTHER_{id} ")));
        for rule in *expected {
            assert!(rules.contains(*rule), "{file}.{column}: {rule} hidden");
        }
    }
}

/// `locations.geojson` is not a CSV file, so `TARGETS` cannot rewrite it.
#[test]
fn padding_in_a_geojson_feature_id_is_declared_there() {
    let with_id = |id: &str| {
        let mut feed = feed();
        let text = feed.get_mut("locations.geojson").unwrap();
        *text = text.replace("\"Z1\"", &format!("\"{id}\""));
        run(&feed)
    };
    let (rules, declared) = with_id("Z1 ");
    assert!(!rules.contains("XFL_025"));
    assert_eq!(declared["locations.geojson"], "XFL_025");

    let (rules, _) = with_id("OTHER ");
    assert!(rules.contains("XFL_025") && rules.contains("DQ_016"));

    let (rules, _) = with_id("Z1");
    assert!(!rules.contains("XFL_025") && !rules.contains("DQ_016"));
}

/// Without stops.txt a feed is valid only when a trip uses a defined zone (ARC_004). Whitespace
/// around the zone ID is not a missing stops.txt; a zone that does not exist is.
#[test]
fn padding_in_a_zone_id_does_not_make_stops_txt_required() {
    let rules = |geojson_id: &str, location_id: &str| {
        let mut feed = rewrite("stop_times.txt", "location_id", |_| location_id.to_string());
        feed.remove("stops.txt");
        let text = feed.get_mut("locations.geojson").unwrap();
        *text = text.replace("\"Z1\"", &format!("\"{geojson_id}\""));
        run(&feed).0
    };
    for (geojson_id, location_id) in [("Z1", "Z1"), ("Z1 ", "Z1"), ("Z1", "Z1 "), ("Z1", " \"Z1\"")] {
        let rules = rules(geojson_id, location_id);
        assert!(!rules.contains("ARC_004"), "{geojson_id:?} / {location_id:?}");
    }
    for (geojson_id, location_id) in [("OTHER", "Z1"), ("OTHER ", "Z1"), ("Z1", "OTHER ")] {
        let rules = rules(geojson_id, location_id);
        assert!(rules.contains("ARC_004"), "{geojson_id:?} / {location_id:?}");
    }
}

#[test]
fn padding_in_the_referring_file_is_declared_there() {
    let mut wrong = Vec::new();
    for (file, column, rule) in REFERENCES {
        // Trimmed while read, so nothing is left to declare.
        let trimmed_on_read = matches!(
            (*file, *column),
            ("fare_leg_join_rules.txt", _)
                | ("booking_rules.txt", "prior_notice_service_id")
                | ("routes_jp.txt", "route_id")
        );
        for form in 0..2 {
            let (rules, declared) = run(&rewrite(file, column, |id| padded_forms(id)[form].clone()));
            let declared = declared.get(*file).cloned().unwrap_or_default();
            if rules.contains(*rule) || !(trimmed_on_read || declared.contains(rule)) {
                wrong.push(format!("{file}.{column} #{form}: {rule}, declared '{declared}'"));
            }
        }
        let (rules, _) = run(&rewrite(file, column, |_| "NOPE ".to_string()));
        if !rules.contains(*rule) {
            wrong.push(format!("{file}.{column}: {rule} hidden"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Rules whose message says "not found/defined/existing in …" but which `TARGETS` does not cover.
const NOT_COVERED: &[(&str, &str)] = &[
    // Not an ID reference.
    ("ARC_017", "a column name"),
    ("ATR_003", "no role value"),
    ("JPN_032", "a number format"),
    ("NTC_010", "a stop_sequence, read as a number"),
    ("RCT_004", "an age range"),
    ("TRN_010", "a stop_sequence, read as a number"),
    ("VAT_002", "transfers that do not exist at all"),
];

/// A new reference rule must be added to `whitespace_fk.rs` and to `TARGETS`. Nothing in the code
/// marks a rule as a reference rule, but its message does: it names the missing record.
#[test]
fn every_rule_that_reports_a_missing_record_is_covered() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/locales/en.json");
    let locale: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let covered: BTreeSet<&str> = (TARGETS.iter().flat_map(|t| t.2).copied())
        .chain(REFERENCES.iter().map(|r| r.2))
        .collect();
    let exempt: BTreeSet<&str> = NOT_COVERED.iter().map(|e| e.0).collect();

    let mut reported = BTreeSet::new();
    for table in ["messages", "titles"] {
        for (rule, text) in locale[table].as_object().unwrap() {
            let text = text.as_str().unwrap_or_default().to_lowercase();
            let missing = [
                "not found", "not defined", "not exist", "undefined", "not in ", "invalid reference",
                "_id '{observed_value}' is invalid",
            ];
            if !rule.contains('.') && missing.iter().any(|m| text.contains(m)) {
                reported.insert(rule.as_str());
            }
        }
    }
    let unknown: Vec<_> = reported
        .iter()
        .filter(|r| !covered.contains(*r) && !exempt.contains(*r))
        .collect();
    assert!(unknown.is_empty(), "add to whitespace_fk.rs and TARGETS: {unknown:?}");
    // The wording test must keep recognising every known reference rule, and the list stays current.
    let unseen: Vec<_> = covered.union(&exempt).filter(|r| !reported.contains(*r)).collect();
    assert!(unseen.is_empty(), "wording not recognised, or a stale exception: {unseen:?}");
    let both: Vec<_> = covered.intersection(&exempt).collect();
    assert!(both.is_empty(), "covered and exempt: {both:?}");
}

/// Every ID column of the feed, padded in all rows and for one ID at a time. The tables above name
/// the rules that look an ID up; this also finds the rules that fail further down the line (an
/// unreachable platform, a trip without stop times).
#[test]
fn padding_in_any_id_column_adds_no_critical_or_high_finding() {
    let severe = |feed: &Feed| -> BTreeSet<(String, String)> {
        notices(feed)
            .iter()
            .filter(|n| matches!(n.severity, Severity::Kritik | Severity::Yuksek))
            // The quoted form breaks RFC 4180; that finding is correct.
            .filter(|n| n.rule_id != "ARC_033")
            .map(|n| (n.rule_id.clone(), n.file.clone().unwrap_or_default()))
            .collect()
    };
    let clean = severe(&feed());
    let mut wrong = BTreeSet::new();
    for (file, text) in FEED.iter().filter(|(file, _)| file.ends_with(".txt")) {
        let columns = text.lines().next().unwrap().split(',');
        for column in columns.filter(|c| c.ends_with("_id") || *c == "parent_station") {
            let index = text.lines().next().unwrap().split(',').position(|c| c == column);
            let ids: BTreeSet<String> = text
                .lines()
                .skip(1)
                .filter_map(|line| line.split(',').nth(index?))
                .filter(|id| !id.is_empty())
                .map(str::to_string)
                .collect();
            for form in 0..2 {
                for only in std::iter::once(None).chain(ids.iter().map(Some)) {
                    let padded = rewrite(file, column, |id| {
                        if only.is_none_or(|only| only == id) {
                            padded_forms(id)[form].clone()
                        } else {
                            id.to_string()
                        }
                    });
                    for (rule, at) in severe(&padded).difference(&clean) {
                        wrong.insert(format!("{file}.{column} #{form} {only:?}: {rule} in {at}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same derived rules on feeds that have whitespace AND the real error: nothing is hidden.
#[test]
fn a_real_error_next_to_padding_is_still_reported() {
    let cases = [
        // The only pathway leads to the station or to an unknown stop, not to its platform S1.
        ("PTH_012", "pathways.txt", "to_stop_id", "ST "),
        ("PTH_012", "pathways.txt", "to_stop_id", "OTHER "),
        // The trip exists and stops.txt defines the stop, but the trip does not serve it.
        ("XFL_021", "transfers.txt", "from_stop_id", "ST "),
        ("DQ_005b", "stop_times.txt", "trip_id", "OTHER "),
        // R2 exists, but it is not the route of from_trip_id T1.
        ("XFL_020", "transfers.txt", "from_route_id", "R2 "),
        ("TRF_017", "transfers.txt", "from_route_id", "R2 "),
        ("FRL_003", "fare_rules.txt", "origin_id", "OTHER "),
        ("FRL_003", "fare_rules.txt", "origin_id", " \"OTHER\""),
    ];
    let hidden: Vec<_> = cases
        .iter()
        .filter(|(rule, file, column, id)| {
            !run(&rewrite(file, column, |_| id.to_string())).0.contains(*rule)
        })
        .collect();
    assert!(hidden.is_empty(), "hidden: {hidden:?}");
}

/// The same whitespace on both sides of a fare zone: the zone is defined.
#[test]
fn a_zone_padded_in_both_files_is_not_missing() {
    for form in 0..2 {
        let mut both = rewrite("stops.txt", "zone_id", |id| padded_forms(id)[form].clone());
        let rules = rewrite("fare_rules.txt", "origin_id", |id| padded_forms(id)[form].clone());
        both.insert("fare_rules.txt", rules["fare_rules.txt"].clone());
        let (reported, _) = run(&both);
        assert!(!reported.contains("FRL_003"), "form {form}");
    }
}

/// A transfer whose route differs from its trip's route only by whitespace: each file's
/// `DQ_016` declares the finding its own whitespace caused.
#[test]
fn a_padded_transfer_route_is_declared_where_the_padding_is() {
    for (file, column) in [
        ("transfers.txt", "from_route_id"),
        ("transfers.txt", "to_route_id"),
        ("trips.txt", "route_id"),
    ] {
        for form in 0..2 {
            let (rules, declared) =
                run(&rewrite(file, column, |id| padded_forms(id)[form].clone()));
            for rule in ["XFL_020", "TRF_017"] {
                assert!(!rules.contains(rule), "{file}.{column} #{form}: {rule}");
                let listed = declared.get(file).is_some_and(|d| d.contains(rule));
                assert!(listed, "{file}.{column} #{form}: {rule} not declared");
            }
        }
    }
}

/// `XFL_014` and `XFL_015` list every missing ID in one finding, and a long list is cut at 4096
/// characters. The decision must not depend on the cut: hundreds of padded IDs are whitespace,
/// and one unknown ID is reported even when it is past the cut.
#[test]
fn a_long_summary_is_judged_by_every_id() {
    const TRIPS: usize = 600;
    let trips: String = (0..TRIPS).map(|n| format!("R1,SV,LONG{n:04},,,,,,\n")).collect();
    for unknown in [false, true] {
        let mut feed = feed();
        feed.get_mut("trips.txt").unwrap().push_str(&trips);
        let (mut attributions, mut translations) = (String::new(), String::new());
        for n in 0..TRIPS {
            attributions += &format!("L{n},,,LONG{n:04} ,Org,1\n");
            translations += &format!("trips,trip_headsign,fr,Texte,LONG{n:04} \n");
        }
        if unknown {
            // Sorts after every LONG ID, so the cut removes it.
            attributions += "LX,,,ZZZ ,Org,1\n";
            translations += "trips,trip_headsign,fr,Texte,ZZZ \n";
        }
        feed.get_mut("attributions.txt").unwrap().push_str(&attributions);
        feed.get_mut("translations.txt").unwrap().push_str(&translations);
        let (rules, declared) = run(&feed);
        for (rule, file) in [("XFL_014", "translations.txt"), ("XFL_015", "attributions.txt")] {
            assert_eq!(rules.contains(rule), unknown, "{rule}, unknown ID: {unknown}");
            let listed = declared.get(file).is_some_and(|d| d.contains(rule));
            assert_eq!(listed, !unknown, "{rule} declared, unknown ID: {unknown}");
        }
    }
}
