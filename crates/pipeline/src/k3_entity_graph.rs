use std::collections::{HashMap, HashSet};

use gtfs_core::{EntityType, Notice};

use crate::k2::EntityRecords;

// ── Helper ────────────────────────────────────────────────────────────────────

// Build K3 notices in the same order as the canonical emit table; the parameter
// struct keeps the uniqueness-check source fields explicit at the call site.
#[allow(clippy::too_many_arguments)]
fn make_notice(
    counter: &mut u32,
    rule_id: &str,
    entity_type: EntityType,
    entity_id: Option<String>,
    scope_key: Option<String>,
    file: &str,
    line: u64,
    field: &str,
    observed_value: Option<String>,
    message: String,
    remediation: &str,
) -> Notice {
    // K3 emits only uniqueness (duplicate-PK) violations → expected_value is always "unique".
    crate::notice_factory::build(
        "K3",
        Some("k3"),
        counter,
        rule_id,
        entity_type,
        entity_id,
        scope_key,
        Some(file.to_string()),
        Some(line),
        Some(field.to_string()),
        observed_value,
        Some("unique".to_string()),
        message,
        remediation,
    )
}

// ── Type definitions ──────────────────────────────────────────────────────────

/// Entity lookup indexes derived from K2 records.
///
/// Each map is canonical entity ID → index in the K2 records Vec (first occurrence).
/// A duplicate PK emits a notice; only the first record is added to EntityMap.
/// shape_id → shape point indexes in ascending shape_pt_sequence order.
///
/// All indexes live in one flat `u32` array sized exactly once (count, then fill); each
/// shape keeps only its `[start, end)` range. A `Vec<usize>` per shape cost 8 bytes per
/// point plus growth slack and a header per shape (BODS: ~1 GB at K3).
#[derive(Debug, Default)]
pub struct ShapePointIndex {
    order: Vec<u32>,
    ranges: HashMap<String, (u32, u32)>,
}

impl ShapePointIndex {
    fn build(records: &EntityRecords) -> Self {
        // Count points per interned shape (index 0 = no shape_id, skipped).
        let mut counts: Vec<u32> = Vec::new();
        for rec in &records.shapes {
            let s = rec.shape_idx() as usize;
            if s == 0 {
                continue;
            }
            if counts.len() <= s {
                counts.resize(s + 1, 0);
            }
            counts[s] += 1;
        }
        let mut starts: Vec<u32> = Vec::with_capacity(counts.len() + 1);
        let mut total: u32 = 0;
        for &c in &counts {
            starts.push(total);
            total += c;
        }
        starts.push(total);
        let mut order: Vec<u32> = vec![0; total as usize];
        let mut cursor: Vec<u32> = starts[..counts.len()].to_vec();
        for (idx, rec) in records.shapes.iter().enumerate() {
            let s = rec.shape_idx() as usize;
            if s == 0 {
                continue;
            }
            order[cursor[s] as usize] = idx as u32;
            cursor[s] += 1;
        }
        drop(cursor);
        let mut ranges: HashMap<String, (u32, u32)> = HashMap::with_capacity(counts.len());
        for s in 1..counts.len() {
            if counts[s] == 0 {
                continue;
            }
            let (start, end) = (starts[s], starts[s + 1]);
            order[start as usize..end as usize]
                .sort_by_key(|&i| records.shapes[i as usize].shape_pt_sequence().unwrap_or(u32::MAX));
            let id = records.shape_interns.id_at(s as u32);
            ranges.insert(id.to_string(), (start, end));
        }
        Self { order, ranges }
    }

    pub fn get(&self, shape_id: &str) -> Option<&[u32]> {
        self.ranges.get(shape_id).map(|&(a, b)| &self.order[a as usize..b as usize])
    }

    pub fn contains_key(&self, shape_id: &str) -> bool {
        self.ranges.contains_key(shape_id)
    }

    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.ranges.keys()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &[u32])> {
        self.ranges.iter().map(|(k, &(a, b))| (k, &self.order[a as usize..b as usize]))
    }

    /// Test/helper insertion of an already ordered index list.
    pub fn insert(&mut self, shape_id: String, indices: Vec<usize>) {
        let start = self.order.len() as u32;
        self.order.extend(indices.into_iter().map(|i| i as u32));
        self.ranges.insert(shape_id, (start, self.order.len() as u32));
    }
}

#[derive(Debug, Default)]
pub struct EntityMap {
    /// agency_id → agencies indeksi
    pub agencies: HashMap<String, usize>,
    /// stop_id → stops indeksi
    pub stops: HashMap<String, usize>,
    /// route_id → routes indeksi
    pub routes: HashMap<String, usize>,
    /// trip_id → trips indeksi
    pub trips: HashMap<String, usize>,
    /// Valid service_id set (the union of calendar and calendar_dates).
    pub services: HashSet<String>,
    /// shape_id → ordered index list for shape points (ascending shape_pt_sequence).
    pub shape_points: ShapePointIndex,
    /// pathway_id → pathways indeksi
    pub pathways: HashMap<String, usize>,
    /// level_id → levels indeksi
    pub levels: HashMap<String, usize>,
    /// fare_id → fare_attributes indeksi
    pub fare_attrs: HashMap<String, usize>,
    /// zone_id set defined in stops.txt (for fare_rules cross-reference).
    pub zone_ids: HashSet<String>,
    // ── Fares v2 ──────────────────────────────────────────────────────────────
    /// area_id → index in areas.
    pub areas: HashMap<String, usize>,
    /// network_id set.
    pub network_ids: HashSet<String>,
    /// rider_category_id set.
    pub rider_category_ids: HashSet<String>,
    /// fare_media_id → index in fare_media.
    pub fare_media_ids: HashMap<String, usize>,
    /// fare_product_id → index in fare_products.
    pub fare_product_ids: HashMap<String, usize>,
    /// leg_group_id set collected from fare_leg_rules.
    pub leg_group_ids: HashSet<String>,
    /// timeframe_group_id set collected from timeframes.
    pub timeframe_group_ids: HashSet<String>,
    /// location_group_id set collected from location_groups (GTFS-Flex).
    pub location_group_ids: HashSet<String>,
    /// locations.geojson feature ID set (XFL_025; injected by lib.rs from K1).
    pub geojson_location_ids: HashSet<String>,
    /// locations.geojson ID → geometry (Pa1fdaa0d, used by K6 overlap checks).
    pub geojson_geometries: HashMap<String, crate::k1_parse::LocationGeometry>,
}

/// K3 output.
#[derive(Debug, Default)]
pub struct K3Result {
    pub entity_map: EntityMap,
    pub notices: Vec<Notice>,
}

// ── Main function ──────────────────────────────────────────────────────────────

/// Builds lookup indexes from K2 entity records and emits notices for duplicate PKs.
pub fn build(records: &EntityRecords) -> K3Result {
    let mut map = EntityMap::default();
    let mut notices = Vec::new();
    let mut ctr = 0u32;

    build_agencies(records, &mut map, &mut notices, &mut ctr);
    build_stops(records, &mut map, &mut notices, &mut ctr);
    build_routes(records, &mut map, &mut notices, &mut ctr);
    build_trips(records, &mut map, &mut notices, &mut ctr);
    build_services(records, &mut map, &mut notices, &mut ctr);
    build_shapes(records, &mut map);
    build_pathways(records, &mut map, &mut notices, &mut ctr);
    build_levels(records, &mut map, &mut notices, &mut ctr);
    build_fare_attrs(records, &mut map, &mut notices, &mut ctr);
    build_fares_v2(records, &mut map, &mut notices, &mut ctr);
    build_location_groups(records, &mut map);

    K3Result {
        entity_map: map,
        notices,
    }
}

/// Collects valid location_group_id values from location_groups.txt (for XFL_022/024).
fn build_location_groups(records: &EntityRecords, map: &mut EntityMap) {
    for rec in &records.location_groups {
        if !rec.location_group_id.is_empty() {
            map.location_group_ids.insert(rec.location_group_id.clone());
        }
    }
}

// ── AGN_010: agency_id uniqueness ─────────────────────────────────────────────

fn build_agencies(
    records: &EntityRecords,
    map: &mut EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    for (idx, rec) in records.agencies.iter().enumerate() {
        let Some(ref aid) = rec.agency_id else {
            // Missing agency_id → do not add to the duplicate (AGN_010) index (no uniqueness key).
            continue;
        };
        if let Some(&prev_idx) = map.agencies.get(aid.as_str()) {
            let prev_line = records.agencies[prev_idx].line;
            notices.push(make_notice(
                ctr,
                "AGN_010",
                EntityType::Agency,
                Some(aid.clone()),
                Some(aid.clone()),
                "agency.txt",
                rec.line,
                "agency_id",
                Some(aid.clone()),
                format!("agency_id '{aid}' repeats (first seen: line {prev_line})."),
                "Assign a unique agency_id to each agency.",
            ));
        } else {
            map.agencies.insert(aid.clone(), idx);
        }
    }
}

// ── STP_001: stop_id uniqueness ───────────────────────────────────────────────

fn build_stops(
    records: &EntityRecords,
    map: &mut EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    for (idx, rec) in records.stops.iter().enumerate() {
        let sid = &rec.stop_id;
        if sid.is_empty() {
            continue;
        }
        // zone_id indeksi (fare cross-ref)
        if let Some(ref zid) = rec.row.get("zone_id").and_then(|v| {
            let t = v.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }) {
            map.zone_ids.insert(zid.clone());
        }
        if let Some(&prev_idx) = map.stops.get(sid.as_str()) {
            let prev_line = records.stops[prev_idx].line;
            let mut n = make_notice(
                ctr,
                "STP_001",
                EntityType::Stop,
                Some(sid.clone()),
                Some(sid.clone()),
                "stops.txt",
                rec.line,
                "stop_id",
                Some(sid.clone()),
                format!(
                    "Stop '{}' repeats (first seen: line {prev_line}).",
                    sid
                ),
                "Assign a unique stop_id to each stop.",
            );
            // Planner context: both rows' names and positions, so the card can show and map
            // the two places one code points to.
            let first = &records.stops[prev_idx];
            let mut d = std::collections::BTreeMap::new();
            d.insert("first_line".to_string(), prev_line.to_string());
            for (prefix, stop) in [("first_", first), ("", rec)] {
                if let Some(name) = stop.stop_name.as_deref().filter(|v| !v.trim().is_empty()) {
                    d.insert(format!("{prefix}name"), name.to_string());
                }
                if let (Some(lat), Some(lon)) = (stop.stop_lat, stop.stop_lon) {
                    d.insert(format!("{prefix}lat"), lat.to_string());
                    d.insert(format!("{prefix}lon"), lon.to_string());
                }
            }
            n.details = Some(d.into());
            notices.push(n);
        } else {
            map.stops.insert(sid.clone(), idx);
        }
    }
}

// ── RTS_001: route_id uniqueness ──────────────────────────────────────────────

fn build_routes(
    records: &EntityRecords,
    map: &mut EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    for (idx, rec) in records.routes.iter().enumerate() {
        let rid = &rec.route_id;
        if rid.is_empty() {
            continue;
        }
        if let Some(&prev_idx) = map.routes.get(rid.as_str()) {
            let prev_line = records.routes[prev_idx].line;
            let mut n = make_notice(
                ctr,
                "RTS_001",
                EntityType::Route,
                Some(rid.clone()),
                Some(rid.clone()),
                "routes.txt",
                rec.line,
                "route_id",
                Some(rid.clone()),
                format!(
                    "Route '{}' repeats (first seen: line {prev_line}).",
                    rid
                ),
                "Assign a unique route_id to each route record.",
            );
            // Planner context: what each of the two rows says the route is.
            let first = &records.routes[prev_idx];
            let mut d = std::collections::BTreeMap::new();
            d.insert("first_line".to_string(), prev_line.to_string());
            for (prefix, route) in [("first_", first), ("", rec)] {
                if let Some(v) = route.route_short_name.as_deref() {
                    d.insert(format!("{prefix}short_name"), v.to_string());
                }
                if let Some(v) = route.route_long_name.as_deref() {
                    d.insert(format!("{prefix}long_name"), v.to_string());
                }
                if let Some(v) = route.route_type {
                    d.insert(format!("{prefix}type"), v.to_string());
                }
            }
            n.details = Some(d.into());
            notices.push(n);
        } else {
            map.routes.insert(rid.clone(), idx);
        }
    }
}

// ── TRP_001: trip_id uniqueness ───────────────────────────────────────────────

fn build_trips(
    records: &EntityRecords,
    map: &mut EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    for (idx, rec) in records.trips.iter().enumerate() {
        let tid = &rec.trip_id;
        // Trimmed like K2's TRP_001: a whitespace-only id is missing (reported per row in K2), not
        // a repeated code, and must not enter the trip map (2026-12-17).
        if tid.trim().is_empty() {
            continue;
        }
        if let Some(&prev_idx) = map.trips.get(tid.as_str()) {
            let prev_line = records.trips[prev_idx].line;
            let tid_s = tid.to_string();
            let mut n = make_notice(
                ctr,
                "TRP_001",
                EntityType::Trip,
                Some(tid_s.clone()),
                Some(tid_s.clone()),
                "trips.txt",
                rec.line,
                "trip_id",
                Some(tid_s),
                format!(
                    "Trip code '{}' repeats (first seen: line {prev_line}).",
                    tid
                ),
                "Assign a unique trip_id to each trip.",
            );
            // Planner context: the line where the trip code was first written.
            n.details
                .get_or_insert_with(Default::default)
                .insert("first_line", prev_line.to_string());
            notices.push(n);
        } else {
            map.trips.insert(tid.to_string(), idx);
        }
    }
}

// ── Service ID set (calendar + calendar_dates) ────────────────────────────────

fn build_services(
    records: &EntityRecords,
    map: &mut EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    // CAL_001: service_id uniqueness (calendar.txt).
    let mut seen_cal: HashMap<String, u64> = HashMap::new();
    for rec in &records.calendars {
        let sid = &rec.service_id;
        if sid.is_empty() {
            continue;
        }
        if let Some(&prev_line) = seen_cal.get(sid.as_str()) {
            let mut n = make_notice(
                ctr,
                "CAL_001",
                EntityType::Service,
                Some(sid.clone()),
                Some(sid.clone()),
                "calendar.txt",
                rec.line,
                "service_id",
                Some(sid.clone()),
                format!(
                    "Calendar code '{}' repeats (first seen: line {prev_line}).",
                    sid
                ),
                "Assign a unique service_id to each calendar record.",
            );
            // Planner context: the line where the calendar was first written.
            n.details
                .get_or_insert_with(Default::default)
                .insert("first_line", prev_line.to_string());
            notices.push(n);
        } else {
            seen_cal.insert(sid.clone(), rec.line);
            map.services.insert(sid.clone());
        }
    }

    // Add service_id values from calendar_dates (CLD_001 is already checked in K2).
    // exception_count covers every non-empty service_id, including invalid date/type values.
    for svc in records.calendar_dates.exception_count.keys() {
        map.services.insert(svc.to_string());
    }
}

// ── Shape point index (ordered by sequence) ───────────────────────────────────

fn build_shapes(records: &EntityRecords, map: &mut EntityMap) {
    map.shape_points = ShapePointIndex::build(records);
}

// ── PTH_001: pathway_id uniqueness ────────────────────────────────────────────

fn build_pathways(
    records: &EntityRecords,
    map: &mut EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    for (idx, rec) in records.pathways.iter().enumerate() {
        let pid = &rec.pathway_id;
        if pid.is_empty() {
            continue;
        }
        if let Some(&prev_idx) = map.pathways.get(pid.as_str()) {
            let prev_line = records.pathways[prev_idx].line;
            notices.push(make_notice(
                ctr,
                "PTH_001",
                EntityType::Pathway,
                Some(pid.clone()),
                Some(pid.clone()),
                "pathways.txt",
                rec.line,
                "pathway_id",
                Some(pid.clone()),
                format!("pathway_id '{pid}' repeats (first seen: line {prev_line})."),
                "Assign a unique pathway_id to each pathway record.",
            ));
        } else {
            map.pathways.insert(pid.clone(), idx);
        }
    }
}

// ── LVL_001: level_id uniqueness ──────────────────────────────────────────────

fn build_levels(
    records: &EntityRecords,
    map: &mut EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    for (idx, rec) in records.levels.iter().enumerate() {
        let lid = &rec.level_id;
        if lid.is_empty() {
            continue;
        }
        if let Some(&prev_idx) = map.levels.get(lid.as_str()) {
            let prev_line = records.levels[prev_idx].line;
            notices.push(make_notice(
                ctr,
                "LVL_001",
                EntityType::Level,
                Some(lid.clone()),
                Some(lid.clone()),
                "levels.txt",
                rec.line,
                "level_id",
                Some(lid.clone()),
                format!("level_id '{lid}' repeats (first seen: line {prev_line})."),
                "Assign a unique level_id to each level.",
            ));
            let at = notices.len() - 1;
            crate::k2::common::add_row_fields(
                &rec.row,
                crate::k2::levels::LEVEL_FIELDS,
                &mut notices[at..],
            );
        } else {
            map.levels.insert(lid.clone(), idx);
        }
    }
}

// ── FAR_001: fare_id uniqueness ───────────────────────────────────────────────

fn build_fare_attrs(
    records: &EntityRecords,
    map: &mut EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    for (idx, rec) in records.fare_attributes.iter().enumerate() {
        let fid = &rec.fare_id;
        if fid.is_empty() {
            continue;
        }
        if let Some(&prev_idx) = map.fare_attrs.get(fid.as_str()) {
            let prev_line = records.fare_attributes[prev_idx].line;
            notices.push(make_notice(
                ctr,
                "FAR_001",
                EntityType::Fare,
                Some(fid.clone()),
                Some(fid.clone()),
                "fare_attributes.txt",
                rec.line,
                "fare_id",
                Some(fid.clone()),
                format!(
                    "Fare '{}' repeats (first seen: line {prev_line}).",
                    fid
                ),
                "Assign a unique fare_id to each fare record.",
            ));
        } else {
            map.fare_attrs.insert(fid.clone(), idx);
        }
    }
}

// ── Fares v2: areas, networks, rider_categories, fare_media, fare_products ────

fn build_fares_v2(
    records: &EntityRecords,
    map: &mut EntityMap,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    // ARS_001: area_id uniqueness.
    for (idx, rec) in records.areas.iter().enumerate() {
        if rec.area_id.is_empty() {
            continue;
        }
        if let Some(&prev_idx) = map.areas.get(rec.area_id.as_str()) {
            let prev_line = records.areas[prev_idx].line;
            notices.push(make_notice(
                ctr,
                "ARS_001",
                EntityType::Row,
                Some(rec.area_id.clone()),
                Some(rec.area_id.clone()),
                "areas.txt",
                rec.line,
                "area_id",
                Some(rec.area_id.clone()),
                format!(
                    "Area code '{}' repeats (first seen: line {prev_line}).",
                    rec.area_id
                ),
                "Assign a unique area_id to each area record.",
            ));
            let at = notices.len() - 1;
            crate::k2::common::add_row_fields(
                &rec.row,
                crate::k2::areas::AREA_FIELDS,
                &mut notices[at..],
            );
        } else {
            map.areas.insert(rec.area_id.clone(), idx);
        }
    }

    // NET_001: network_id uniqueness.
    for rec in &records.networks {
        if rec.network_id.is_empty() {
            continue;
        }
        if map.network_ids.contains(rec.network_id.as_str()) {
            notices.push(make_notice(
                ctr,
                "NET_001",
                EntityType::Row,
                Some(rec.network_id.clone()),
                Some(rec.network_id.clone()),
                "networks.txt",
                rec.line,
                "network_id",
                Some(rec.network_id.clone()),
                format!("Network code '{}' repeats.", rec.network_id),
                "Assign a unique network_id to each network record.",
            ));
            let at = notices.len() - 1;
            crate::k2::common::add_row_fields(
                &rec.row,
                crate::k2::networks::NETWORK_FIELDS,
                &mut notices[at..],
            );
        } else {
            map.network_ids.insert(rec.network_id.clone());
        }
    }

    // network_id can be defined not only in networks.txt, but also by the network_id column
    // in routes.txt and by route_networks.txt rows (GTFS Fares v2). Add them AFTER the NET_001
    // loop so that NET_001 checks uniqueness only among networks.txt rows, while FLG_002 sees
    // the complete set.
    for rec in &records.routes {
        if let Some(nid) = rec.network_id.as_deref().filter(|s| !s.is_empty()) {
            map.network_ids.insert(nid.to_string());
        }
    }
    for rec in &records.route_networks {
        if !rec.network_id.is_empty() {
            map.network_ids.insert(rec.network_id.clone());
        }
    }

    // RCT_001: rider_category_id uniqueness.
    for rec in &records.rider_categories {
        if rec.rider_category_id.is_empty() {
            continue;
        }
        if map
            .rider_category_ids
            .contains(rec.rider_category_id.as_str())
        {
            notices.push(make_notice(
                ctr,
                "RCT_001",
                EntityType::Row,
                Some(rec.rider_category_id.clone()),
                Some(rec.rider_category_id.clone()),
                "rider_categories.txt",
                rec.line,
                "rider_category_id",
                Some(rec.rider_category_id.clone()),
                format!(
                    "Rider category '{}' repeats.",
                    rec.rider_category_id
                ),
                "Assign a unique rider_category_id to each rider category.",
            ));
            let at = notices.len() - 1;
            crate::k2::common::add_row_fields(
                &rec.row,
                crate::k2::rider_categories::RIDER_CATEGORY_FIELDS,
                &mut notices[at..],
            );
        } else {
            map.rider_category_ids.insert(rec.rider_category_id.clone());
        }
    }

    // FMD_001: fare_media_id uniqueness.
    for (idx, rec) in records.fare_media.iter().enumerate() {
        if rec.fare_media_id.is_empty() {
            continue;
        }
        if let Some(&prev_idx) = map.fare_media_ids.get(rec.fare_media_id.as_str()) {
            let prev_line = records.fare_media[prev_idx].line;
            notices.push(make_notice(
                ctr,
                "FMD_001",
                EntityType::Row,
                Some(rec.fare_media_id.clone()),
                Some(rec.fare_media_id.clone()),
                "fare_media.txt",
                rec.line,
                "fare_media_id",
                Some(rec.fare_media_id.clone()),
                format!(
                    "Fare media '{}' repeats (first seen: line {prev_line}).",
                    rec.fare_media_id
                ),
                "Assign a unique fare_media_id to each fare media record.",
            ));
            let at = notices.len() - 1;
            crate::k2::common::add_row_fields(
                &rec.row,
                crate::k2::fare_media::FARE_MEDIA_FIELDS,
                &mut notices[at..],
            );
        } else {
            map.fare_media_ids.insert(rec.fare_media_id.clone(), idx);
        }
    }

    // FPD_001: fare_products PK = (fare_product_id, rider_category_id, fare_media_id) is COMPOSITE.
    // The same fare_product_id may LEGITIMATELY repeat with different rider_category_id/fare_media_id (GTFS spec:
    // "Multiple records sharing the same fare_product_id are permitted as long as they contain
    // different fare_media_ids or rider_category_ids"). Only a duplicate of the FULL composite key is an error.
    // The FK entity map (map.fare_product_ids) is SEPARATE: id→first index; FLG_001/FTR_004
    // look up by ID, so it remains keyed by ID.
    let mut seen_pk: HashMap<(&str, &str, &str), u64> = HashMap::new();
    for (idx, rec) in records.fare_products.iter().enumerate() {
        if rec.fare_product_id.is_empty() {
            continue;
        }
        map.fare_product_ids
            .entry(rec.fare_product_id.clone())
            .or_insert(idx);
        let pk = (
            rec.fare_product_id.as_str(),
            rec.rider_category_id.as_deref().unwrap_or(""),
            rec.fare_media_id.as_deref().unwrap_or(""),
        );
        if let Some(&prev_line) = seen_pk.get(&pk) {
            notices.push(make_notice(
                ctr, "FPD_001", EntityType::Row,
                Some(rec.fare_product_id.clone()), Some(rec.fare_product_id.clone()),
                "fare_products.txt", rec.line, "fare_product_id|rider_category_id|fare_media_id",
                Some(rec.fare_product_id.clone()),
                format!("Fare product '{}' repeats with the same (rider_category_id, fare_media_id) combination (first seen: line {prev_line}).", rec.fare_product_id),
                "Each (fare_product_id, rider_category_id, fare_media_id) combination must be unique; the same fare_product_id may repeat with a different rider category or media.",
            ));
            let at = notices.len() - 1;
            crate::k2::common::add_row_fields(
                &rec.row,
                crate::k2::fare_products::FARE_PRODUCT_FIELDS,
                &mut notices[at..],
            );
        } else {
            seen_pk.insert(pk, rec.line);
        }
    }

    // Collect leg_group_id and timeframe_group_id sets (for K4 cross-reference).
    for rec in &records.fare_leg_rules {
        if let Some(ref lgid) = rec.leg_group_id {
            if !lgid.is_empty() {
                map.leg_group_ids.insert(lgid.clone());
            }
        }
    }

    for rec in &records.timeframes {
        if !rec.timeframe_group_id.is_empty() {
            map.timeframe_group_ids
                .insert(rec.timeframe_group_id.clone());
        }
    }
}

// ── Testler ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k2::agency::AgencyRecord;
    use crate::k2::calendar::CalendarRecord;
    use crate::k2::calendar_dates::CalendarDateIndex;
    use crate::k2::fare_attributes::FareAttributeRecord;
    use crate::k2::levels::LevelRecord;
    use crate::k2::pathways::PathwayRecord;
    use crate::k2::routes::RouteRecord;
    use crate::k2::shapes::ShapeInternTable;
    use crate::k2::shapes::ShapePointRecord;
    use crate::k2::stops::StopRecord;
    use crate::k2::trips::TripRecord;

    fn empty_records() -> EntityRecords {
        EntityRecords::default()
    }

    // ── AGN_010 ────────────────────────────────────────────────────────────────

    #[test]
    fn duplicate_agency_id_produces_agn_010() {
        let mut records = empty_records();
        records.agencies = vec![
            AgencyRecord {
                agency_id: Some("A1".into()),
                agency_name: "Agency One".into(),
                agency_url: "https://example.com".into(),
                agency_timezone: "Europe/Istanbul".into(),
                agency_lang: None,
                agency_phone: None,
                agency_fare_url: None,
                agency_email: None,
                agency_cemv_support: None,
                row: Default::default(),
                line: 2,
            },
            AgencyRecord {
                agency_id: Some("A1".into()),
                agency_name: "Agency Duplicate".into(),
                agency_url: "https://example.com".into(),
                agency_timezone: "Europe/Istanbul".into(),
                agency_lang: None,
                agency_phone: None,
                agency_fare_url: None,
                agency_email: None,
                agency_cemv_support: None,
                row: Default::default(),
                line: 3,
            },
        ];
        let result = build(&records);
        assert!(result.notices.iter().any(|n| n.rule_id == "AGN_010"));
        // Canonical: the first record must be in the index.
        assert_eq!(*result.entity_map.agencies.get("A1").unwrap(), 0);
    }

    #[test]
    fn fare_product_composite_key_not_flagged_fpd_001() {
        use crate::k2::fare_products::FareProductRecord;
        let mk = |id: &str, rc: Option<&str>, fm: Option<&str>, line: u64| FareProductRecord {
            fare_product_id: id.into(),
            fare_product_name: None,
            rider_category_id: rc.map(|s| s.into()),
            fare_media_id: fm.map(|s| s.into()),
            amount: Some(2.0),
            currency: "USD".into(),
            row: Default::default(),
            line,
        };
        // Same fare_product_id, DIFFERENT rider_category → different composite PK → LEGITIMATE, no FPD_001.
        let mut records = empty_records();
        records.fare_products = vec![
            mk("P1", Some("adult"), None, 2),
            mk("P1", Some("child"), None, 3),
        ];
        let r = build(&records);
        assert!(
            !r.notices.iter().any(|n| n.rule_id == "FPD_001"),
            "aynı id farklı rider_category → FPD_001 olmamalı (bileşik PK)"
        );
        assert!(
            r.entity_map.fare_product_ids.contains_key("P1"),
            "FK varlık haritası id'yi içermeli (FLG/FTR lookup)"
        );

        // FULL composite-key duplicate (same id+rider+media) → FPD_001.
        let mut records2 = empty_records();
        records2.fare_products = vec![
            mk("P1", Some("adult"), Some("card"), 2),
            mk("P1", Some("adult"), Some("card"), 3),
        ];
        let r2 = build(&records2);
        assert!(
            r2.notices.iter().any(|n| n.rule_id == "FPD_001"),
            "tam bileşik anahtar tekrarı → FPD_001"
        );
    }

    #[test]
    fn unique_agency_ids_build_index_without_notices() {
        let mut records = empty_records();
        records.agencies = vec![
            AgencyRecord {
                agency_id: Some("A1".into()),
                agency_name: "Agency One".into(),
                agency_url: "https://example.com".into(),
                agency_timezone: "Europe/Istanbul".into(),
                agency_lang: None,
                agency_phone: None,
                agency_fare_url: None,
                agency_email: None,
                agency_cemv_support: None,
                row: Default::default(),
                line: 2,
            },
            AgencyRecord {
                agency_id: Some("A2".into()),
                agency_name: "Agency Two".into(),
                agency_url: "https://example.com".into(),
                agency_timezone: "Europe/Istanbul".into(),
                agency_lang: None,
                agency_phone: None,
                agency_fare_url: None,
                agency_email: None,
                agency_cemv_support: None,
                row: Default::default(),
                line: 3,
            },
        ];
        let result = build(&records);
        assert!(result.notices.is_empty());
        assert_eq!(result.entity_map.agencies.len(), 2);
    }

    // ── STP_001 ────────────────────────────────────────────────────────────────

    #[test]
    fn duplicate_stop_id_produces_stp_001() {
        let mut records = empty_records();
        let base = StopRecord {
            stop_id: "S1".into(),
            stop_code: None,
            stop_name: None,
            stop_lat: None,
            stop_lon: None,
            location_type: None,
            stop_timezone: None,
            wheelchair_boarding: None,
            stop_access: None,
            level_id: None,
            tts_stop_name: None,
            row: Default::default(),
            line: 2,
            ..Default::default()
        };
        records.stops = vec![base.clone(), StopRecord { line: 3, ..base }];
        let result = build(&records);
        assert!(result.notices.iter().any(|n| n.rule_id == "STP_001"));
        assert_eq!(*result.entity_map.stops.get("S1").unwrap(), 0);
    }

    // ── RTS_001 ────────────────────────────────────────────────────────────────

    #[test]
    fn duplicate_route_id_produces_rts_001() {
        let mut records = empty_records();
        let base = RouteRecord {
            route_id: "R1".into(),
            agency_id: None,
            route_short_name: None,
            route_long_name: None,
            route_desc: None,
            route_type: Some(3),
            route_url: None,
            route_color: None,
            route_text_color: None,
            route_sort_order: None,
            continuous_pickup: None,
            continuous_drop_off: None,
            network_id: None,
            route_cemv_support: None,
            jp_office_id: None,
            row: Default::default(),
            line: 2,
        };
        records.routes = vec![base.clone(), RouteRecord { line: 3, ..base }];
        let result = build(&records);
        assert!(result.notices.iter().any(|n| n.rule_id == "RTS_001"));
    }

    // ── TRP_001 ────────────────────────────────────────────────────────────────

    #[test]
    fn duplicate_trip_id_produces_trp_001() {
        let mut records = empty_records();
        let base = TripRecord {
            trip_id: "T1".into(),
            route_idx: 0,
            service_idx: 0,
            shape_idx: 0,
            headsign_idx: 0,
            short_name_idx: 0,
            block_idx: 0,
            jp_office_idx: 0,
            jp_pattern_idx: 0,
            direction_id: None,
            wheelchair_accessible: None,
            bikes_allowed: None,
            cars_allowed: None,
            safe_duration_factor: None,
            safe_duration_offset: None,
            line: 2,
        };
        records.trips = vec![base.clone(), TripRecord { line: 3, ..base }];
        let result = build(&records);
        assert!(result.notices.iter().any(|n| n.rule_id == "TRP_001"));
    }

    /// A whitespace-only trip_id is a missing id (K2 TRP_001 per row), not a repeated one: two
    /// such rows must not add a K3 "trip code ' ' repeats" finding, nor enter the trip map.
    #[test]
    fn whitespace_only_trip_ids_are_not_a_duplicate() {
        let mut records = empty_records();
        let base = TripRecord {
            trip_id: " ".into(),
            route_idx: 0,
            service_idx: 0,
            shape_idx: 0,
            headsign_idx: 0,
            short_name_idx: 0,
            block_idx: 0,
            jp_office_idx: 0,
            jp_pattern_idx: 0,
            direction_id: None,
            wheelchair_accessible: None,
            bikes_allowed: None,
            cars_allowed: None,
            safe_duration_factor: None,
            safe_duration_offset: None,
            line: 2,
        };
        records.trips = vec![base.clone(), TripRecord { line: 3, ..base }];
        let result = build(&records);
        assert!(!result.notices.iter().any(|n| n.rule_id == "TRP_001"));
        assert!(result.entity_map.trips.is_empty());
    }

    // ── CAL_001 ────────────────────────────────────────────────────────────────

    #[test]
    fn duplicate_service_id_in_calendar_produces_cal_001() {
        let mut records = empty_records();
        let base = CalendarRecord {
            service_id: "WKD".into(),
            days: [Some(1); 7],
            start_date: None,
            end_date: None,
            row: Default::default(),
            line: 2,
        };
        records.calendars = vec![base.clone(), CalendarRecord { line: 3, ..base }];
        let result = build(&records);
        assert!(result.notices.iter().any(|n| n.rule_id == "CAL_001"));
    }

    // ── Service set ───────────────────────────────────────────────────────────

    #[test]
    fn services_merged_from_calendar_and_calendar_dates() {
        let mut records = empty_records();
        records.calendars = vec![CalendarRecord {
            service_id: "WKD".into(),
            days: [Some(1); 7],
            start_date: None,
            end_date: None,
            row: Default::default(),
            line: 2,
        }];
        // "HOL": exception_type=None → only in exception_count (not added/removed).
        // Empty service_id: not included in exception_count → must not enter the services set.
        let mut idx = CalendarDateIndex::default();
        idx.exception_count.insert("HOL".into(), 1);
        records.calendar_dates = idx;
        let result = build(&records);
        assert!(result.entity_map.services.contains("WKD"));
        assert!(result.entity_map.services.contains("HOL"));
        assert!(!result.entity_map.services.contains(""));
    }

    // ── Shape indeksi ─────────────────────────────────────────────────────────

    #[test]
    fn shape_points_sorted_by_sequence() {
        let mut shape_ti = ShapeInternTable::new();
        let mut records = empty_records();
        records.shapes = vec![
            ShapePointRecord::new(
                shape_ti.intern("SHP1"),
                Some(41.0),
                Some(29.0),
                Some(2),
                None,
                3,
            ),
            ShapePointRecord::new(
                shape_ti.intern("SHP1"),
                Some(41.1),
                Some(29.1),
                Some(1),
                None,
                2,
            ),
        ].into();
        records.shape_interns = shape_ti.clone();
        let result = build(&records);
        let pts = result.entity_map.shape_points.get("SHP1").unwrap();
        // Sequence 1 → records.shapes[1], sequence 2 → records.shapes[0]
        assert_eq!(pts[0], 1);
        assert_eq!(pts[1], 0);
    }

    // ── PTH_001 ────────────────────────────────────────────────────────────────

    #[test]
    fn duplicate_pathway_id_produces_pth_001() {
        let mut records = empty_records();
        let base = PathwayRecord {
            pathway_id: "P1".into(),
            from_stop_id: "S1".into(),
            to_stop_id: "S2".into(),
            pathway_mode: Some(1),
            is_bidirectional: Some(1),
            length: None,
            traversal_time: None,
            stair_count: None,
            max_slope: None,
            min_width: None,
            row: Default::default(),
            line: 2,
        };
        records.pathways = vec![base.clone(), PathwayRecord { line: 3, ..base }];
        let result = build(&records);
        assert!(result.notices.iter().any(|n| n.rule_id == "PTH_001"));
    }

    // ── LVL_001 ────────────────────────────────────────────────────────────────

    #[test]
    fn duplicate_level_id_produces_lvl_001() {
        let mut records = empty_records();
        let base = LevelRecord {
            level_id: "L1".into(),
            level_index: Some(0.0),
            level_name: None,
            row: Default::default(),
            line: 2,
        };
        records.levels = vec![base.clone(), LevelRecord { line: 3, ..base }];
        let result = build(&records);
        assert!(result.notices.iter().any(|n| n.rule_id == "LVL_001"));
    }

    // ── FAR_001 ────────────────────────────────────────────────────────────────

    #[test]
    fn duplicate_fare_id_produces_far_001() {
        let mut records = empty_records();
        let base = FareAttributeRecord {
            fare_id: "F1".into(),
            price: Some(2.0),
            currency_type: "TRY".into(),
            payment_method: Some(0),
            transfers: None,
            transfer_duration: None,
            agency_id: None,
            columns: Default::default(),
            values: Default::default(),
            line: 2,
        };
        records.fare_attributes = vec![base.clone(), FareAttributeRecord { line: 3, ..base }];
        let result = build(&records);
        assert!(result.notices.iter().any(|n| n.rule_id == "FAR_001"));
    }

    // ── Empty record set ──────────────────────────────────────────────────────

    #[test]
    fn empty_records_produces_empty_result() {
        let result = build(&empty_records());
        assert!(result.notices.is_empty());
        assert!(result.entity_map.agencies.is_empty());
        assert!(result.entity_map.stops.is_empty());
        assert!(result.entity_map.services.is_empty());
    }

    // ── zone_id set ────────────────────────────────────────────────────────────

    #[test]
    fn zone_ids_collected_from_stops() {
        let mut records = empty_records();
        let mut row = crate::k2::common::RowMap::default();
        row.insert("zone_id".into(), "ZoneA".into());
        records.stops = vec![StopRecord {
            stop_id: "S1".into(),
            stop_code: None,
            stop_name: None,
            stop_lat: None,
            stop_lon: None,
            location_type: None,
            stop_timezone: None,
            wheelchair_boarding: None,
            stop_access: None,
            level_id: None,
            tts_stop_name: None,
            row,
            line: 2,
            ..Default::default()
        }];
        let result = build(&records);
        assert!(result.entity_map.zone_ids.contains("ZoneA"));
    }
}
