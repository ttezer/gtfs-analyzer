//! Reference findings that exist only because of whitespace around an ID.
//!
//! IDs are compared raw (#85), so `routes.route_id = "R1 "` breaks every reference to `R1`. The
//! padding is `DQ_016`'s finding; K7 declares the broken references under it instead of reporting
//! them as missing records. A reference that is missing even after trimming stays a finding.
//!
//! One table maps each reference rule to the ID it looks up. `TRP_003`, `TRP_004` and `STM_002`
//! are resolved in `k7_reporting::JoinWhitespace`, together with their derived findings. `XFL_025`
//! is marked where it is raised (K4): `EntityRecords` does not hold the IDs of locations.geojson.
//! So are the summaries `XFL_014` and `XFL_015`: the finding's own list is cut at 4096 characters.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::k2::transfers::TransferRecord;
use crate::k2::EntityRecords;
use gtfs_core::Notice;

/// The ID without the whitespace around it. Whitespace before an opening quote (`, "CMO"`) makes
/// the quotes part of the value (RFC 4180, `ARC_033`), so they go with the whitespace. Quotes
/// without outer whitespace are the producer's own characters and stay.
pub(crate) fn bare(id: &str) -> &str {
    let trimmed = id.trim();
    if trimmed.len() == id.len() {
        return id;
    }
    match trimmed.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        Some(inner) => inner.trim(),
        None => trimmed,
    }
}

/// The ID a reference rule looks up.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    Agency,
    Area,
    BookingRule,
    Fare,
    FareMedia,
    FareProduct,
    LegGroup,
    Level,
    LocationGroup,
    /// `networks.txt` only (NET_002).
    Network,
    /// `networks.txt`, `routes.network_id` and `route_networks.txt` (as `EntityMap::network_ids`).
    NetworkAnywhere,
    Office,
    Pattern,
    RiderCategory,
    RiderNotice,
    Route,
    Service,
    Stop,
    Timeframe,
    Trip,
    TripSegment,
    Zone,
}

/// How a rule's finding names its target.
enum Reference {
    /// The finding's observed value is the missing ID.
    Id(Target),
    /// The row's `table_name` selects the target.
    ByTable,
}

fn reference_of(rule_id: &str) -> Option<Reference> {
    use Target::*;
    Some(Reference::Id(match rule_id {
        "RTS_002" | "FAR_008" | "ATR_010" | "JPN_003" => Agency,
        "FLG_003" | "FLG_004" | "SAR_001" => Area,
        "BKR_017" | "BKR_018" => BookingRule,
        "FRL_001" => Fare,
        "FPD_004" => FareMedia,
        "FLG_001" | "FTR_004" => FareProduct,
        "FTR_002" | "FTR_003" => LegGroup,
        "STP_015" => Level,
        "XFL_022" | "XFL_024" => LocationGroup,
        "NET_002" => Network,
        "FLG_002" | "FLJ_001" | "FLJ_002" => NetworkAnywhere,
        "JPN_002" => Office,
        "JPN_018" => Pattern,
        "FPD_005" => RiderCategory,
        "NTC_004" => RiderNotice,
        "TRP_002" | "FRL_002" | "NET_003" | "TRF_008" | "TRF_009" | "ATR_011"
        | "JPN_015" => Route,
        "TFR_002" | "BKR_015" => Service,
        "STP_009" | "TRF_003" | "PTH_002" | "PTH_003" | "SAR_002" | "XFL_023" | "FLJ_003"
        | "FLJ_004" => Stop,
        "FLG_005" | "FLG_006" => Timeframe,
        "STM_001" | "FRQ_001" | "TRF_006" | "TRF_007" | "NTC_008" | "ATR_012" => Trip,
        "FRL_003" | "FRL_004" | "FRL_005" => Zone,
        "TRN_004" | "NTC_006" => return Some(Reference::ByTable),
        _ => return None,
    }))
}

/// Whether this table or `JoinWhitespace` knows the rule's defining file.
pub(crate) fn is_reference_rule(rule_id: &str) -> bool {
    matches!(
        rule_id,
        "TRP_003" | "TRP_004" | "STM_002" | "XFL_014" | "XFL_015" | "XFL_025"
    ) || reference_of(rule_id).is_some()
}

/// Target of a `table_name` value, or of a field name in the `XFL_015` summary.
fn target_of_key(key: &str) -> Option<Target> {
    use Target::*;
    Some(match key {
        "agency" | "agency_id" => Agency,
        "areas" => Area,
        "booking_rules" => BookingRule,
        "calendar" | "calendar_dates" => Service,
        "fare_attributes" => Fare,
        "fare_media" => FareMedia,
        "levels" => Level,
        "location_groups" => LocationGroup,
        "networks" => Network,
        "notices" => RiderNotice,
        "rider_categories" => RiderCategory,
        "routes" | "route_id" => Route,
        "stops" => Stop,
        "trips" | "trip_id" => Trip,
        "trip_segments" => TripSegment,
        _ => return None,
    })
}

/// Every definition of one target: raw IDs, and bare ID → the file that defines it. When the
/// same ID is written both clean and padded, the padded definition's file wins.
#[derive(Default)]
struct Definitions<'a> {
    raw: FxHashSet<&'a str>,
    bare: FxHashMap<&'a str, &'static str>,
}

impl<'a> Definitions<'a> {
    fn add(&mut self, file: &'static str, ids: impl Iterator<Item = &'a str>) {
        for id in ids {
            let bare = bare(id);
            if bare.is_empty() {
                continue;
            }
            self.raw.insert(id);
            let entry = self.bare.entry(bare).or_insert(file);
            if id != bare {
                *entry = file;
            }
        }
    }

    fn of(target: Target, r: &'a EntityRecords) -> Self {
        let mut d = Self::default();
        match target {
            Target::Agency => d.add(
                "agency.txt",
                r.agencies.iter().filter_map(|x| x.agency_id.as_deref()),
            ),
            Target::Area => d.add("areas.txt", r.areas.iter().map(|x| x.area_id.as_str())),
            Target::BookingRule => d.add(
                "booking_rules.txt",
                r.booking_rules.iter().map(|x| x.booking_rule_id.as_str()),
            ),
            Target::Fare => d.add(
                "fare_attributes.txt",
                r.fare_attributes.iter().map(|x| x.fare_id.as_str()),
            ),
            Target::FareMedia => d.add(
                "fare_media.txt",
                r.fare_media.iter().map(|x| x.fare_media_id.as_str()),
            ),
            Target::FareProduct => d.add(
                "fare_products.txt",
                r.fare_products.iter().map(|x| x.fare_product_id.as_str()),
            ),
            Target::LegGroup => d.add(
                "fare_leg_rules.txt",
                r.fare_leg_rules
                    .iter()
                    .filter_map(|x| x.leg_group_id.as_deref()),
            ),
            Target::Level => d.add("levels.txt", r.levels.iter().map(|x| x.level_id.as_str())),
            Target::LocationGroup => d.add(
                "location_groups.txt",
                r.location_groups
                    .iter()
                    .map(|x| x.location_group_id.as_str()),
            ),
            Target::Network | Target::NetworkAnywhere => {
                d.add(
                    "networks.txt",
                    r.networks.iter().map(|x| x.network_id.as_str()),
                );
                if target == Target::NetworkAnywhere {
                    d.add(
                        "routes.txt",
                        r.routes.iter().filter_map(|x| x.network_id.as_deref()),
                    );
                    d.add(
                        "route_networks.txt",
                        r.route_networks.iter().map(|x| x.network_id.as_str()),
                    );
                }
            }
            Target::Office => d.add(
                "office_jp.txt",
                r.office_jp.iter().map(|x| x.office_id.as_str()),
            ),
            Target::Pattern => d.add(
                "pattern_jp.txt",
                r.pattern_jp.iter().map(|x| x.jp_pattern_id.as_str()),
            ),
            Target::RiderCategory => d.add(
                "rider_categories.txt",
                r.rider_categories
                    .iter()
                    .map(|x| x.rider_category_id.as_str()),
            ),
            Target::RiderNotice => d.add(
                "notices.txt",
                r.rider_notices.iter().map(|x| x.id("notice_id")),
            ),
            Target::Route => d.add("routes.txt", r.routes.iter().map(|x| x.route_id.as_str())),
            Target::Service => {
                d.add(
                    "calendar.txt",
                    r.calendars.iter().map(|x| x.service_id.as_str()),
                );
                d.add(
                    "calendar_dates.txt",
                    r.calendar_dates.exception_count.keys().map(|k| k.as_str()),
                );
            }
            Target::Stop => d.add("stops.txt", r.stops.iter().map(|x| x.stop_id.as_str())),
            Target::Timeframe => d.add(
                "timeframes.txt",
                r.timeframes.iter().map(|x| x.timeframe_group_id.as_str()),
            ),
            Target::Trip => d.add("trips.txt", r.trips.iter().map(|x| x.trip_id.as_str())),
            Target::TripSegment => d.add(
                "trip_segments.txt",
                r.trip_segments.iter().map(|x| x.id("trip_segment_id")),
            ),
            Target::Zone => {
                d.add(
                    "stops.txt",
                    r.stops.iter().filter_map(|x| x.row.get("zone_id")),
                );
                // K3 trims the zones it defines, so only the trimmed form counts as defined.
                d.raw = d.raw.iter().map(|id| id.trim()).collect();
            }
        }
        d
    }
}

/// Finds the file whose padding broke a reference. ID sets are built on first use, so a feed
/// pays only for the targets its findings name.
pub(crate) struct PaddedReferences<'a> {
    records: &'a EntityRecords,
    definitions: FxHashMap<Target, Definitions<'a>>,
    /// line → table_name, for translations.txt and notice_assignments.txt
    translation_tables: Option<FxHashMap<u64, &'a str>>,
    assignment_tables: Option<FxHashMap<u64, &'a str>>,
    /// For XFL_021: line → transfers.txt row, and bare → raw IDs of the trips written with
    /// whitespace in stop_times.txt.
    transfers: Option<FxHashMap<u64, &'a TransferRecord>>,
    padded_stop_time_trips: Option<FxHashMap<&'a str, Vec<&'a str>>>,
}

impl<'a> PaddedReferences<'a> {
    pub(crate) fn new(records: &'a EntityRecords) -> Self {
        Self {
            records,
            definitions: FxHashMap::default(),
            translation_tables: None,
            assignment_tables: None,
            transfers: None,
            padded_stop_time_trips: None,
        }
    }

    /// The file carrying the whitespace, when trimming alone repairs the finding's reference:
    /// the finding's own file if the reference is padded, otherwise the defining file. `None`
    /// keeps the finding: it is no reference finding, or the ID is missing however it is written.
    pub(crate) fn declaration_file(&mut self, notice: &Notice) -> Option<String> {
        if notice.rule_id == "XFL_021" {
            return self.transfer_stop_file(notice).map(str::to_string);
        }
        // The transfer's route (observed) is not the route of its trip (expected).
        if matches!(notice.rule_id.as_str(), "XFL_020" | "TRF_017") {
            let given = notice.observed_value.as_deref()?;
            let actual = notice.expected_value.as_deref()?;
            let file = if bare(given) != given { "transfers.txt" } else { "trips.txt" };
            return (bare(given) == bare(actual)).then(|| file.to_string());
        }
        let reference = reference_of(&notice.rule_id)?;
        let own_file = notice.file.as_deref()?;
        let observed = notice.observed_value.as_deref()?;
        match reference {
            Reference::Id(target) => self.padded_file(target, observed, own_file),
            Reference::ByTable => {
                let target = target_of_key(self.table_name(own_file, notice.line?)?)?;
                self.padded_file(target, observed, own_file)
            }
        }
    }

    /// `declaration_file` for a feed summary of missing IDs, each written `<key>:<id>`. One
    /// genuinely missing ID keeps the whole summary.
    pub(crate) fn summary_file(&mut self, missing: &[&str], own_file: &str) -> Option<String> {
        let mut file = None;
        for entry in missing {
            let (key, id) = entry.split_once(':')?;
            let padded = self.padded_file(target_of_key(key)?, id, own_file)?;
            file.get_or_insert(padded);
        }
        file
    }

    fn padded_file(&mut self, target: Target, id: &str, own_file: &str) -> Option<String> {
        let records = self.records;
        let definitions = self
            .definitions
            .entry(target)
            .or_insert_with(|| Definitions::of(target, records));
        // Defined as written: the finding is about something else (a wrong location_type…).
        if definitions.raw.contains(id) {
            return None;
        }
        let defining_file = definitions.bare.get(bare(id))?;
        Some(if id == id.trim() { defining_file } else { own_file }.to_string())
    }

    /// XFL_021 says the trip does not serve the transfer's stop. The file carrying the whitespace
    /// when it does serve it once trip and stop IDs are compared without whitespace.
    fn transfer_stop_file(&mut self, notice: &Notice) -> Option<&'static str> {
        let records = self.records;
        let transfers = self.transfers.get_or_insert_with(|| {
            records.transfers.iter().map(|r| (r.line, r)).collect()
        });
        let row = transfers.get(&notice.line?)?;
        let (trip, stop) = match notice.field.as_deref()? {
            "from_stop_id" => (row.from_trip_id.as_deref()?, row.from_stop_id.as_str()),
            "to_stop_id" => (row.to_trip_id.as_deref()?, row.to_stop_id.as_str()),
            _ => return None,
        };
        let index = &records.stop_times_index;
        let padded_trips = self.padded_stop_time_trips.get_or_insert_with(|| {
            let mut map: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
            for id in index.trip_id_set.iter().map(|id| id.as_str()) {
                if bare(id) != id {
                    map.entry(bare(id)).or_default().push(id);
                }
            }
            map
        });
        let written = padded_trips.get(bare(trip)).into_iter().flatten().copied();
        for in_stop_times in [trip, bare(trip)].into_iter().chain(written) {
            let rows = index.sorted_stops(in_stop_times).unwrap_or_default();
            let Some(served) = rows
                .iter()
                .map(|r| index.stop_id_of(r))
                .find(|id| bare(id) == bare(stop))
            else {
                continue;
            };
            let padded = |id: &str| bare(id) != id;
            let stop_differs = padded(served) && served != stop;
            let trip_differs = padded(in_stop_times) && in_stop_times != trip;
            return Some(if stop_differs || trip_differs {
                "stop_times.txt"
            } else {
                "transfers.txt"
            });
        }
        None
    }

    fn table_name(&mut self, file: &str, line: u64) -> Option<&'a str> {
        let records = self.records;
        let tables = if file == "translations.txt" {
            self.translation_tables.get_or_insert_with(|| {
                let rows = records.translations.iter();
                rows.map(|r| (r.line, r.table_name.as_str())).collect()
            })
        } else {
            self.assignment_tables.get_or_insert_with(|| {
                let rows = records.notice_assignments.iter();
                rows.map(|r| (r.line, r.id("table_name").trim())).collect()
            })
        };
        tables.get(&line).copied()
    }
}
