//! OPR_001/003: evaluate one timetable for each distinct active service-day profile.
//! The index holds trip first departures; exact frequency slots are expanded locally.
//! A profile is analysed once regardless of how many dates share its active service set.

use crate::service_days::{days_by_sets, DateSet};
use super::*;
use std::rc::Rc;

#[derive(Default)]
struct ServiceSchedule<'a> {
    departures: Vec<Departure<'a>>,
    patterns: HashMap<(&'a str, &'a str), Vec<Departure<'a>>>,
    windows: Vec<frequency_schedule::Window>,
    pattern_windows: HashMap<(&'a str, &'a str), Vec<frequency_schedule::Window>>,
    unknown_patterns: HashSet<(&'a str, &'a str)>,
    has_unknown: bool,
}

struct Candidate<'a> {
    notice: Notice,
    interval: u32,
    first_date: u32,
    services: Rc<[&'a str]>,
    before: String,
    after: String,
    direction: &'a str,
}

impl Candidate<'_> {
    fn better_than(&self, other: &Self, largest: bool) -> bool {
        if self.interval != other.interval {
            return if largest {
                self.interval > other.interval
            } else {
                self.interval < other.interval
            };
        }
        (
            self.first_date,
            &self.services,
            &self.before,
            &self.after,
            self.direction,
        ) < (
            other.first_date,
            &other.services,
            &other.before,
            &other.after,
            other.direction,
        )
    }
}

struct Finding<'a> {
    best: Candidate<'a>,
    affected_dates: Vec<Rc<[u32]>>,
}

fn record_finding<'a>(
    findings: &mut BTreeMap<(&'a str, &'static str), Finding<'a>>,
    route: &'a str,
    rule: &'static str,
    candidate: Candidate<'a>,
    dates: &Rc<[u32]>,
) {
    use std::collections::btree_map::Entry;
    match findings.entry((route, rule)) {
        Entry::Vacant(v) => {
            v.insert(Finding {
                best: candidate,
                affected_dates: vec![dates.clone()],
            });
        }
        Entry::Occupied(mut o) => {
            let finding = o.get_mut();
            finding.affected_dates.push(dates.clone());
            if candidate.better_than(&finding.best, rule == "OPR_001") {
                finding.best = candidate;
            }
        }
    }
}

fn notice_context(
    notice: &mut Notice,
    departures: &[Departure<'_>],
    pair: (u32, u32),
    direction: &str,
    service_ids: &[&str],
    sample_date: u32,
    unique_departures: usize,
) {
    headway_details(
        notice,
        departures,
        pair.0,
        pair.1,
        direction,
        unique_departures,
    );
    notice.service_id = (service_ids.len() == 1).then(|| service_ids[0].to_string());
    let details = notice.details.get_or_insert_with(Default::default);
    details.insert("sample_date", sample_date.to_string());
    details.insert("service_ids", serde_json::to_string(service_ids).unwrap());
}

fn ymd(date: (u32, u32, u32)) -> u32 {
    date.0 * 10_000 + date.1 * 100 + date.2
}

/// Interval in minutes for OPR_003 text and `observed_value`. Whole minutes as before; an
/// interval under one minute keeps two decimals, so 15 s reads "0.25" instead of "0".
fn interval_minutes(seconds: u32) -> String {
    if seconds < 60 {
        format!("{:.2}", seconds as f64 / 60.0)
    } else {
        format!("{:.0}", seconds as f64 / 60.0)
    }
}

pub(super) fn sample_date(records: &EntityRecords, dates: &[u32]) -> u32 {
    if let Some(info) = records.feed_info.first() {
        let start = info.feed_start_date.map(ymd).unwrap_or(0);
        let end = info.feed_end_date.map(ymd).unwrap_or(u32::MAX);
        if let Some(&date) = dates.iter().find(|&&date| date >= start && date <= end) {
            return date;
        }
    }
    dates[0]
}

pub(super) fn direction_key(direction: Option<u32>) -> &'static str {
    match direction {
        Some(0) => "0",
        Some(1) => "1",
        _ => "",
    }
}

/// Group calendar dates by the active services present in one route/direction.
/// Only date and service IDs are indexed; no trip rows are copied for each day.
pub(super) fn active_service_profiles<'a>(
    services: impl IntoIterator<Item = &'a str>,
    active_dates: &HashMap<String, DateSet>,
) -> BTreeMap<Vec<&'a str>, Vec<u32>> {
    let mut services: Vec<&str> = services.into_iter().collect();
    services.sort_unstable();
    services.dedup();
    services.retain(|&service| active_dates.contains_key(service));
    let sets: Vec<&DateSet> = services.iter().map(|&service| &active_dates[service]).collect();
    days_by_sets(&sets)
        .into_iter()
        .map(|(members, days)| (members.into_iter().map(|i| services[i]).collect(), days))
        .collect()
}

/// The days on which one set of services is active together.
pub(super) struct DayProfile<'a> {
    pub services: Rc<[&'a str]>,
    /// Ascending.
    pub dates: Rc<[u32]>,
}

type SharedProfiles<'a> = Rc<[DayProfile<'a>]>;

/// [`active_service_profiles`] of each route's service list, computed once per distinct list.
/// Some calendars run to 2099 (29,219 days) and are shared by thousands of routes: spreading
/// their days again for each route took over 10 s (mdb-1924, mdb-2933). A list is kept only until
/// its last use.
pub(super) struct DayProfiles<'a> {
    active_dates: &'a HashMap<String, DateSet>,
    /// Service list → (uses left, profiles once computed).
    lists: HashMap<Vec<&'a str>, (usize, Option<SharedProfiles<'a>>)>,
}

impl<'a> DayProfiles<'a> {
    /// `lists` holds one entry per later [`DayProfiles::take`] call.
    pub(super) fn new(
        active_dates: &'a HashMap<String, DateSet>,
        lists: impl Iterator<Item = Vec<&'a str>>,
    ) -> Self {
        let mut counted = HashMap::new();
        for list in lists {
            counted.entry(Self::key(list)).or_insert((0, None)).0 += 1;
        }
        Self { active_dates, lists: counted }
    }

    fn key(mut services: Vec<&'a str>) -> Vec<&'a str> {
        services.sort_unstable();
        services.dedup();
        services
    }

    pub(super) fn take(&mut self, services: Vec<&'a str>) -> SharedProfiles<'a> {
        let key = Self::key(services);
        let compute = |key: &[&'a str]| -> SharedProfiles<'a> {
            active_service_profiles(key.iter().copied(), self.active_dates)
                .into_iter()
                .map(|(services, dates)| DayProfile { services: services.into(), dates: dates.into() })
                .collect()
        };
        let Some((left, known)) = self.lists.get_mut(&key) else {
            return compute(&key);
        };
        let profiles = known.take().unwrap_or_else(|| compute(&key));
        *left = left.saturating_sub(1);
        if *left > 0 {
            *known = Some(profiles.clone());
        }
        profiles
    }
}

/// Number of distinct days in the lists.
pub(super) fn distinct_days(mut lists: Vec<Rc<[u32]>>) -> usize {
    // Routes with the same services share the lists themselves.
    lists.sort_unstable_by_key(|dates| dates.as_ptr() as usize);
    lists.dedup_by(|a, b| Rc::ptr_eq(a, b));
    match lists.as_slice() {
        [] => 0,
        [one] => one.len(),
        _ => {
            let mut days = lists.concat();
            days.sort();
            days.dedup();
            days.len()
        }
    }
}

fn distinct_times(departures: &[Departure<'_>]) -> Vec<u32> {
    let mut times: Vec<u32> = departures.iter().map(|&(time, _)| time).collect();
    times.sort_unstable();
    times.dedup();
    times
}

fn profile_departures<'a>(
    services: &[&str],
    schedules: &HashMap<&str, ServiceSchedule<'a>>,
) -> Vec<Departure<'a>> {
    let mut departures = Vec::new();
    for service in services {
        departures.extend_from_slice(&schedules[service].departures);
    }
    departures
}

fn trip_at(departures: &[Departure<'_>], time: u32) -> String {
    departures
        .iter()
        .filter(|&&(t, _)| t == time)
        .map(|&(_, trip)| trip)
        .min()
        .unwrap_or("")
        .to_string()
}

pub(super) fn check_route_headway<'a>(
    records: &'a EntityRecords,
    derived: &DerivedData,
    config: &ValidatorConfig,
    idx: &StopTimesIndex<'a>,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) -> HeadwayCoverage {
    let ti = &records.trip_interns;
    let frequency_index = frequency_schedule::FrequencyIndex::new(records);
    let labels: HashMap<&str, &str> = records
        .routes
        .iter()
        .map(|r| {
            (
                r.route_id.as_str(),
                r.route_short_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(r.route_id.as_str()),
            )
        })
        .collect();
    let rail_routes: HashSet<&str> = records
        .routes
        .iter()
        .filter(|r| r.route_type.is_some_and(is_rail_route_type))
        .map(|r| r.route_id.as_str())
        .collect();
    let raw_routes: HashSet<&str> = records.routes.iter().map(|r| r.route_id.as_str()).collect();
    let rail_trimmed: HashMap<&str, bool> = records
        .routes
        .iter()
        .filter(|r| r.route_type.is_some_and(is_rail_route_type))
        .map(|r| (r.route_id.trim(), r.route_id != r.route_id.trim()))
        .collect();

    // Route locality keeps the temporary merged departures bounded by the largest
    // route/direction/profile, rather than the entire feed or every calendar day.
    let mut routes: BTreeMap<(&str, &str), HashMap<&str, ServiceSchedule<'_>>> = BTreeMap::new();
    for trip in &records.trips {
        let route = ti.route_id(trip);
        let service = ti.service_id(trip);
        if route.is_empty()
            || !derived
                .calendar_bitmap
                .active_dates
                .get(service)
                .is_some_and(|dates| !dates.is_empty())
        {
            continue;
        }
        let Some(&departure) = idx.trip_first_dep.get(trip.trip_id.as_str()) else {
            continue;
        };
        let direction = direction_key(trip.direction_id);
        let stops = idx.by_trip.get(trip.trip_id.as_str());
        let first_stop = stops
            .and_then(|v| v.first())
            .map(|s| idx.stop_id_of(s))
            .unwrap_or("");
        let pattern = ti
            .shape_id(trip)
            .filter(|s| !s.is_empty())
            .or_else(|| stops.and_then(|v| v.last()).map(|s| idx.stop_id_of(s)))
            .unwrap_or("");
        let schedule = routes
            .entry((route, direction))
            .or_default()
            .entry(service)
            .or_default();
        let model = frequency_index.resolve(trip.trip_id.as_str(), departure);
        let key = (first_stop, pattern);
        let pattern_departures = schedule.patterns.entry(key).or_default();
        if !model.valid {
            schedule.has_unknown = true;
            schedule.unknown_patterns.insert(key);
            continue;
        }
        for time in model.exact {
            let value = (time, trip.trip_id.as_str());
            schedule.departures.push(value);
            pattern_departures.push(value);
        }
        schedule.windows.extend_from_slice(&model.windows);
        schedule.pattern_windows.entry(key).or_default().extend(model.windows);
    }

    let mut coverage = HeadwayCoverage::default();
    let mut skipped_days: Vec<Rc<[u32]>> = Vec::new();
    let mut day_profiles = DayProfiles::new(
        &derived.calendar_bitmap.active_dates,
        routes.values().map(|schedules| schedules.keys().copied().collect()),
    );
    let mut findings: BTreeMap<(&str, &'static str), Finding<'_>> = BTreeMap::new();

    for ((route, direction), schedules) in routes {
        // Date -> active services is only a small calendar index. The departure rows
        // are never copied per date; equal signatures share one analysis.
        let profiles = day_profiles.take(schedules.keys().copied().collect());
        for DayProfile { services, dates } in profiles.iter() {
            coverage.route_direction_profiles += 1;
            let example = sample_date(records, dates);
            let label = labels.get(route).copied().unwrap_or(route);
            let dir_label = if direction.is_empty() { "-" } else { direction };
            let service_label = services.join(", ");
            let unknown_in_route = services.iter().any(|s| schedules[s].has_unknown);
            let windows: Vec<_> = services.iter().flat_map(|s| schedules[s].windows.iter().copied()).collect();

            if unknown_in_route {
                coverage.opr_001_skipped_profiles += 1;
                skipped_days.push(dates.clone());
            } else {
                if !windows.is_empty() {
                    coverage.opr_001_window_profiles += 1;
                }
                let departures = profile_departures(services, &schedules);
                coverage.merged_departure_rows += departures.len() as u64;
                coverage.largest_merged_departures = coverage
                    .largest_merged_departures
                    .max(departures.len() as u32);
                let times = distinct_times(&departures);
                if times.len() + windows.len() >= 2 {
                    let bounds = frequency_schedule::service_gap_bounds(&times, &windows);
                    let gaps: Vec<u32> = bounds.iter().map(|gap| gap.to - gap.from).collect();
                    let maximum = gaps.iter().copied().max().unwrap_or(0);
                    // A window's declared headway supplies the regular-service reference
                    // when a guaranteed boundary gap has no second fixed comparison gap.
                    let mut regularity_gaps = gaps.clone();
                    regularity_gaps.extend(windows.iter().map(|window| window.headway));
                    let threshold = if rail_routes.contains(route) {
                        config.max_headway_warning_min_rail * 60
                    } else {
                        config.max_headway_warning_min * 60
                    };
                    if maximum > threshold
                        && !config.rural_route_ids.iter().any(|r| r == route)
                        && !is_regular_headway(&regularity_gaps)
                    {
                        let at = gaps.iter().position(|&g| g == maximum).unwrap();
                        let bound = bounds[at];
                        let pair = (bound.from, bound.to);
                        let message = if bound.lower_bound {
                            format!("Route '{label}' direction {dir_label}, service day {example} ({service_label}): guaranteed service gap of at least {:.0} min between frequency-window or fixed-departure boundaries — threshold {} min.", maximum as f64 / 60.0, threshold / 60)
                        } else if !windows.is_empty() {
                            format!("Route '{label}' direction {dir_label}, service day {example} ({service_label}): a fixed-departure gap outside frequency windows is {:.0} min — threshold {} min.", maximum as f64 / 60.0, threshold / 60)
                        } else if services.len() == 1 {
                            format!("Route '{label}' direction {dir_label}, calendar {}: maximum headway {:.0} min — threshold {} min.", services[0], maximum as f64 / 60.0, threshold / 60)
                        } else {
                            format!("Route '{label}' direction {dir_label}, service day {example} ({service_label}): maximum headway {:.0} min — threshold {} min.", maximum as f64 / 60.0, threshold / 60)
                        };
                        let mut notice = k6_notice(
                            ctr,
                            "OPR_001",
                            EntityType::Route,
                            Some(route.to_string()),
                            Some(route.to_string()),
                            "stop_times.txt",
                            None,
                            None,
                            Some(format!("{:.0}", maximum as f64 / 60.0)),
                            Some(format!("≤ {}", threshold / 60)),
                            message,
                            "Increase peak/off-peak trip frequency or close large service gaps.",
                        );
                        notice_context(
                            &mut notice,
                            &departures,
                            pair,
                            direction,
                            services,
                            example,
                            times.len(),
                        );
                        if !windows.is_empty() {
                            let details = notice.details.get_or_insert_with(Default::default);
                            details.insert("frequency_window_basis", if bound.lower_bound { "lower_bound" } else { "fixed_gap_outside_windows" }.to_string());
                            details.remove("departures");
                            details.insert("exact_departure_times", times.len().to_string());
                            details.insert("frequency_windows", windows.len().to_string());
                            if bound.lower_bound {
                                details.remove("trip_before");
                                details.remove("trip_after");
                            }
                        }
                        if !raw_routes.contains(route)
                            && maximum <= config.max_headway_warning_min_rail * 60
                        {
                            if let Some(&padded) = rail_trimmed.get(route.trim()) {
                                mark_whitespace_join(
                                    &mut notice,
                                    if padded { "routes.txt" } else { "trips.txt" },
                                );
                            }
                        }
                        let candidate = Candidate {
                            notice,
                            interval: maximum,
                            first_date: dates[0],
                            services: services.clone(),
                            before: trip_at(&departures, pair.0),
                            after: trip_at(&departures, pair.1),
                            direction,
                        };
                        record_finding(&mut findings, route, "OPR_001", candidate, dates);
                    }
                }
            }

            let mut patterns: HashMap<(&str, &str), Vec<Departure<'_>>> = HashMap::new();
            let mut unknown_patterns: HashSet<(&str, &str)> = HashSet::new();
            let mut window_patterns: HashSet<(&str, &str)> = HashSet::new();
            for service in services.iter() {
                for (&key, departures) in &schedules[service].patterns {
                    patterns
                        .entry(key)
                        .or_default()
                        .extend_from_slice(departures);
                }
                unknown_patterns.extend(&schedules[service].unknown_patterns);
                window_patterns.extend(schedules[service].pattern_windows.iter().filter(|(_, windows)| !windows.is_empty()).map(|(&key, _)| key));
            }
            let mut patterns: Vec<_> = patterns.into_iter().collect();
            coverage.pattern_profiles += patterns.len() as u32;
            patterns.sort_unstable_by_key(|(key, _)| *key);
            for ((first_stop, pattern), departures) in patterns {
                if unknown_patterns.contains(&(first_stop, pattern)) {
                    coverage.opr_003_skipped_pattern_profiles += 1;
                    continue;
                }
                let has_window = window_patterns.contains(&(first_stop, pattern));
                if has_window {
                    coverage.opr_003_window_pattern_profiles += 1;
                }
                coverage.merged_departure_rows += departures.len() as u64;
                coverage.largest_merged_departures = coverage
                    .largest_merged_departures
                    .max(departures.len() as u32);
                let times = distinct_times(&departures);
                if times.len() < 2 {
                    continue;
                }
                let minimum = times.windows(2).map(|w| w[1] - w[0]).min().unwrap();
                if minimum == 0 || minimum >= config.bunching_threshold_min * 60 {
                    continue;
                }
                let at = times
                    .windows(2)
                    .position(|w| w[1] - w[0] == minimum)
                    .unwrap();
                let pair = (times[at], times[at + 1]);
                let message = if has_window {
                    format!("Route '{label}' direction {dir_label}, service day {example} ({service_label}): two fixed departures are {} min apart ≤ bunching threshold {} min.", interval_minutes(minimum), config.bunching_threshold_min)
                } else if services.len() == 1 {
                    format!("Route '{label}' direction {dir_label}, calendar {}: minimum headway {} min ≤ bunching threshold {} min.", services[0], interval_minutes(minimum), config.bunching_threshold_min)
                } else {
                    format!("Route '{label}' direction {dir_label}, service day {example} ({service_label}): minimum headway {} min ≤ bunching threshold {} min.", interval_minutes(minimum), config.bunching_threshold_min)
                };
                let mut notice = k6_notice(
                    ctr,
                    "OPR_003",
                    EntityType::Route,
                    Some(route.to_string()),
                    Some(route.to_string()),
                    "stop_times.txt",
                    None,
                    None,
                    Some(interval_minutes(minimum)),
                    Some(format!("> {}", config.bunching_threshold_min)),
                    message,
                    "Adjust the trip schedule; very frequent trips may cause congestion.",
                );
                notice_context(
                    &mut notice,
                    &departures,
                    pair,
                    direction,
                    services,
                    example,
                    times.len(),
                );
                if has_window {
                    let details = notice.details.get_or_insert_with(Default::default);
                    details.insert("frequency_window_basis", "fixed_pair".to_string());
                    details.remove("departures");
                    details.insert("exact_departure_times", times.len().to_string());
                }
                if !first_stop.is_empty() {
                    notice
                        .details
                        .get_or_insert_with(Default::default)
                        .insert("stop_id", first_stop.to_string());
                }
                let candidate = Candidate {
                    notice,
                    interval: minimum,
                    first_date: dates[0],
                    services: services.clone(),
                    before: trip_at(&departures, pair.0),
                    after: trip_at(&departures, pair.1),
                    direction,
                };
                record_finding(&mut findings, route, "OPR_003", candidate, dates);
            }
        }
    }

    coverage.opr_001_skipped_days = distinct_days(skipped_days) as u32;
    for (_, mut finding) in findings {
        finding
            .best
            .notice
            .details
            .get_or_insert_with(Default::default)
            .insert("affected_days", distinct_days(finding.affected_dates).to_string());
        notices.push(finding.best.notice);
    }
    coverage
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_profiles_are_shared_by_equal_service_lists_only() {
        let active = HashMap::from([
            ("a".to_string(), DateSet::from([20260101, 20260102, 20260103])),
            ("b".to_string(), DateSet::from([20260103, 20260104])),
        ]);
        let lists = [vec!["a", "b"], vec!["b", "a"], vec!["b"]];
        let mut profiles = DayProfiles::new(&active, lists.iter().cloned());
        let [first, second, only_b] = lists.map(|list| profiles.take(list));
        assert!(Rc::ptr_eq(&first, &second));
        let view = |p: &SharedProfiles<'_>| -> Vec<(String, Vec<u32>)> {
            p.iter().map(|d| (d.services.join("+"), d.dates.to_vec())).collect()
        };
        assert_eq!(
            view(&first),
            [
                ("a".into(), vec![20260101, 20260102]),
                ("a+b".into(), vec![20260103]),
                ("b".into(), vec![20260104]),
            ]
        );
        assert_eq!(view(&only_b), [("b".into(), vec![20260103, 20260104])]);
        // Nothing is kept after the last use, and a list nobody announced still works.
        assert!(profiles.lists.values().all(|(left, kept)| *left == 0 && kept.is_none()));
        assert_eq!(view(&profiles.take(vec!["a"])), [("a".into(), vec![20260101, 20260102, 20260103])]);
        // Shared days count once, overlapping lists too.
        let days = |p: &SharedProfiles<'_>| p.iter().map(|d| d.dates.clone()).collect::<Vec<_>>();
        assert_eq!(distinct_days([days(&first), days(&second)].concat()), 4);
        assert_eq!(distinct_days([days(&first), days(&only_b)].concat()), 4);
        assert_eq!(distinct_days(Vec::new()), 0);
    }

    #[test]
    fn nelson_services_have_fifteen_minute_combined_intervals() {
        let mut schedules = HashMap::new();
        schedules.insert(
            "base",
            ServiceSchedule {
                departures: vec![(8 * 3600, "a"), (8 * 3600 + 1800, "b"), (9 * 3600, "c")],
                ..Default::default()
            },
        );
        schedules.insert(
            "peak",
            ServiceSchedule {
                departures: vec![(8 * 3600 + 900, "d"), (8 * 3600 + 2700, "e")],
                ..Default::default()
            },
        );
        let times = distinct_times(&profile_departures(&["base", "peak"], &schedules));
        assert_eq!(times, vec![28800, 29700, 30600, 31500, 32400]);
        assert_eq!(
            times.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>(),
            vec![900; 4]
        );
    }
}
