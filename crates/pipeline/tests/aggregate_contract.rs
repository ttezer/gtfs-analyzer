//! Feed-level aggregation contract (`aggregate_feed_level_notices`).
//!
//! 25 rules emit per-row/entity notices in K1–K6; aggregation reduces them to one summary
//! notice per group and carries the affected-record count. Because the registry defines most
//! of these rules at `Feed` dedup level, skipping aggregation lets dedup choose one raw
//! notice and silently lose the count (this was the behavior in WASM until 2026-09-30).
//! This test establishes the contract directly on the function for every rule: one notice
//! per group, the correct count, and untouched neighboring notices.

use std::collections::BTreeMap;

use gtfs_core::{EntityType, Notice};
use gtfs_pipeline::{aggregate_feed_level_notices, DerivedData, EntityRecords};

/// Aggregation group key.
#[derive(Clone, Copy)]
enum Group {
    /// One summary for the entire feed.
    Feed,
    /// Summary per file (`notice.file`).
    File,
    /// Summary per entity (`notice.entity_id`).
    Entity(EntityType),
    /// Summary per `observed_value` (end date).
    Observed,
    /// Summary per `observed_value` (a trip's calendar), kept on the calendar's first trip.
    Calendar,
    /// Summary per unordered stop pair (`details.stop_a` / `stop_b`); the key is `"A|B"` and the
    /// raw notices alternate its direction, as trips run the pair both ways.
    StopPair,
    /// Summary per route and stop (`details.route_id` / `stop_id`); the key is `"R|S"`.
    RouteStop,
}

/// Location of the affected-record count in a summary notice.
#[derive(Clone, Copy)]
enum Count {
    Observed,
    Detail(&'static str),
}

const CASES: &[(&str, Group, Count)] = &[
    ("STM_036", Group::Feed, Count::Observed),
    ("DQ_021", Group::File, Count::Observed),
    ("ARC_012", Group::File, Count::Observed),
    ("CLD_003", Group::File, Count::Observed),
    ("SHP_005", Group::Feed, Count::Observed),
    ("STM_008", Group::Entity(EntityType::Trip), Count::Observed),
    ("STM_047", Group::Entity(EntityType::Trip), Count::Observed),
    ("PTH_007", Group::Entity(EntityType::Pathway), Count::Observed),
    ("TRP_003", Group::Feed, Count::Observed),
    ("TRP_026", Group::Calendar, Count::Detail("affected_trips")),
    ("TRN_001", Group::Feed, Count::Observed),
    ("STP_004", Group::Feed, Count::Observed),
    ("STP_005", Group::Feed, Count::Observed),
    ("TRF_005", Group::Feed, Count::Observed),
    ("PTH_012", Group::Feed, Count::Observed),
    ("STP_042", Group::Feed, Count::Observed),
    ("STP_032", Group::Feed, Count::Observed),
    ("TRP_005", Group::Feed, Count::Observed),
    ("STM_022", Group::Feed, Count::Observed),
    ("STM_021", Group::StopPair, Count::Detail("affected_rows")),
    ("STM_035", Group::RouteStop, Count::Detail("affected_rows")),
    ("FRQ_007", Group::Feed, Count::Observed),
    ("TRF_019", Group::Feed, Count::Observed),
    ("CAL_008", Group::Observed, Count::Detail("affected_services")),
    ("GGL_001", Group::Feed, Count::Observed),
    ("TRP_022", Group::Feed, Count::Observed),
];

/// Raw notice with a `group` key. `row` produces a row and distinct entity identity.
fn raw(rule_id: &str, group: Group, key: &str, row: u64) -> Notice {
    let meta = gtfs_rules::get_rule(rule_id).expect("registry'de olmayan kural");
    let (entity_type, entity_id) = match group {
        Group::Entity(kind) => (kind, key.to_string()),
        Group::StopPair | Group::RouteStop | Group::Calendar => {
            (EntityType::Trip, format!("{rule_id}-{row}"))
        }
        _ => (EntityType::Row, format!("{rule_id}-{row}")),
    };
    let details = match group {
        Group::StopPair => {
            let (a, b) = key.split_once('|').expect("StopPair anahtarı A|B");
            let (a, b) = if row.is_multiple_of(2) { (b, a) } else { (a, b) };
            Some(
                BTreeMap::from([
                    ("stop_a".to_string(), a.to_string()),
                    ("stop_b".to_string(), b.to_string()),
                ])
                .into(),
            )
        }
        Group::RouteStop => {
            let (route, stop) = key.split_once('|').expect("RouteStop anahtarı R|S");
            Some(
                BTreeMap::from([
                    ("route_id".to_string(), route.to_string()),
                    ("stop_id".to_string(), stop.to_string()),
                ])
                .into(),
            )
        }
        // Only overlaps between trips of two agencies are summarised.
        _ if rule_id == "TRP_022" => {
            Some(BTreeMap::from([("other_agency_id".to_string(), "2".to_string())]).into())
        }
        _ => None,
    };
    Notice {
        id: format!("raw/{rule_id}#{row}"),
        rule_id: rule_id.to_string(),
        severity: meta.severity,
        rule_class: meta.rule_class,
        entity_type,
        entity_id: Some(entity_id.clone()),
        scope_key: Some(entity_id),
        file: Some(match group {
            Group::File => key.to_string(),
            _ => "stop_times.txt".to_string(),
        }),
        line: Some(row),
        field: Some("field".to_string()),
        observed_value: Some(match group {
            Group::Observed | Group::Calendar => key.to_string(),
            _ => "raw".to_string(),
        }),
        expected_value: None,
        details,
        whitespace_derived: false,
        whitespace_candidate: false,
        title: meta.title.to_string().into(),
        message: "raw".to_string(),
        remediation: "raw".to_string().into(),
        blocks: Vec::new(),
        base_effort: meta.base_effort,
        service_id: None,
        agency_distribution: None,
    }
}

fn count_of(notice: &Notice, count: Count) -> Option<&str> {
    match count {
        Count::Observed => notice.observed_value.as_deref(),
        Count::Detail(key) => notice.details.as_ref()?.get(key).map(String::as_str),
    }
}

fn aggregate(mut notices: Vec<Notice>) -> Vec<Notice> {
    aggregate_feed_level_notices(
        &mut notices,
        &EntityRecords::default(),
        &DerivedData::default(),
    );
    notices
}

/// A notice from an unrelated rule must not be affected by aggregation.
fn bystander() -> Notice {
    let mut n = raw("STM_054", Group::Feed, "", 999);
    n.entity_type = EntityType::Trip;
    n.entity_id = Some("bystander".to_string());
    n
}

#[test]
fn every_aggregated_rule_carries_the_affected_count() {
    for &(rule_id, group, count) in CASES {
        let key = match group {
            Group::File => "stop_times.txt",
            Group::Observed => "20260601",
            Group::Calendar => "SVC1",
            Group::StopPair => "S1|S2",
            Group::RouteStop => "R1|S1",
            _ => "K1",
        };
        let mut input: Vec<Notice> = (1..=3).map(|row| raw(rule_id, group, key, row)).collect();
        input.push(bystander());
        let out = aggregate(input);

        let summaries: Vec<&Notice> = out.iter().filter(|n| n.rule_id == rule_id).collect();
        assert_eq!(summaries.len(), 1, "{rule_id}: tek grup tek özet olmalı");
        assert_eq!(
            count_of(summaries[0], count),
            Some("3"),
            "{rule_id}: etkilenen kayıt sayısı taşınmalı"
        );
        if matches!(group, Group::Calendar) {
            assert_eq!(summaries[0].entity_type, EntityType::Trip, "{rule_id}: takvimin ilk seferi");
            assert_eq!(summaries[0].entity_id.as_deref(), Some("TRP_026-1"), "{rule_id}: takvimin ilk seferi");
        }
        if matches!(group, Group::Feed | Group::Observed) {
            assert_eq!(summaries[0].entity_type, EntityType::Feed, "{rule_id}: feed özeti");
            assert_eq!(summaries[0].entity_id, None, "{rule_id}: feed özeti varlık taşımaz");
        }
        let kept: Vec<&Notice> = out.iter().filter(|n| n.rule_id == "STM_054").collect();
        assert_eq!(kept.len(), 1, "{rule_id}: başka kuralın notice'ı korunmalı");
        assert!(kept[0].agency_distribution.is_none(), "{rule_id}: toplulanmayan notice dağılım taşımaz");
        // #2201: the summary carries the agency distribution of its raw notices; the total is the count.
        let distribution = summaries[0]
            .agency_distribution
            .as_ref()
            .unwrap_or_else(|| panic!("{rule_id}: özet agency dağılımı taşımalı"));
        assert_eq!(distribution.values().sum::<u64>(), 3, "{rule_id}: dağılım toplamı = sayı");
    }
}

#[test]
fn grouped_rules_summarise_each_group_separately() {
    for &(rule_id, group, count) in CASES {
        let keys: [&str; 2] = match group {
            Group::Feed => continue,
            Group::File => ["stop_times.txt", "trips.txt"],
            Group::Observed => ["20260601", "20260615"],
            Group::Calendar => ["SVC1", "SVC2"],
            Group::Entity(_) => ["K1", "K2"],
            Group::StopPair => ["S1|S2", "S3|S4"],
            Group::RouteStop => ["R1|S1", "R2|S1"],
        };
        let input = vec![
            raw(rule_id, group, keys[0], 1),
            raw(rule_id, group, keys[0], 2),
            raw(rule_id, group, keys[1], 3),
        ];
        let out = aggregate(input);
        let mut counts: Vec<&str> = out
            .iter()
            .filter(|n| n.rule_id == rule_id)
            .map(|n| {
                let c = count_of(n, count).expect("özet sayı taşımalı");
                let total: u64 = n.agency_distribution.as_ref().map_or(0, |d| d.values().sum());
                assert_eq!(total.to_string(), c, "{rule_id}: grup dağılımı toplamı = grup sayısı");
                c
            })
            .collect();
        counts.sort_unstable();
        assert_eq!(counts, ["1", "2"], "{rule_id}: grup başına ayrı özet");
    }
}

/// The test table and actual call list must stay in sync: a new aggregator omitted here
/// would remain untested.
#[test]
fn case_table_matches_the_aggregation_calls() {
    let src = include_str!("../src/lib.rs");
    let body_start = src
        .find("pub fn aggregate_feed_level_notices(")
        .expect("aggregate_feed_level_notices bulunamadı");
    let body = &src[body_start..];
    let body = &body[..body.find("\n}\n").expect("fonksiyon sonu yok")];
    let called: Vec<&str> = body
        .lines()
        .filter_map(|l| l.trim().strip_prefix("timed_aggregate!(\""))
        .filter_map(|l| l.split('"').next())
        .collect();
    let tabled: Vec<&str> = CASES.iter().map(|(id, _, _)| *id).collect();
    assert_eq!(called, tabled, "toplulama çağrıları ile test tablosu ayrıştı");

    let unique: BTreeMap<&str, ()> = tabled.iter().map(|id| (*id, ())).collect();
    assert_eq!(unique.len(), tabled.len(), "tabloda tekrar eden kural");
}
