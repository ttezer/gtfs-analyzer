//! STM_024: `shape_dist_traveled` is on one scale in stop_times.txt and another in shapes.txt.
//!
//! No unit is guessed. Each stop is placed on its trip's shape, in trip order, and the shape's own
//! distance there is the ruler: on one scale the stop_times.txt value equals it. Comparing the two
//! totals instead accused trips that run only a part of their shape.

use super::*;

/// A stop farther than this from the shape has no place on it (SHP_012 reports such stops).
const NEAR_M: f64 = 100.0;
/// A shape is reported on its own above this ratio: real feeds stay within 18%.
const SHAPE_RATIO: f64 = 1.25;
/// A smaller ratio (metres and yards: 1.09) counts only when the feed's shapes share it.
const FEED_RATIO: f64 = 1.07;
/// Ratios two distance units give when they are less than 100 apart: yard/metre, mile/kilometre,
/// yard/foot, metre/foot. Anything 100 times apart (metres and kilometres) is a unit too.
const UNIT_RATIOS: [f64; 4] = [1.093_613, 1.609_344, 3.0, 3.280_84];
/// How far (natural log) a measured ratio may lie from a unit ratio.
const UNIT_TOLERANCE: f64 = 0.08;

/// Whether different units explain the ratio. If not, the two files measure a different path
/// (mdb-2065: 0.17, the drawn line makes detours the stop distances leave out).
fn is_unit_ratio(ratio: f64) -> bool {
    let gap = ratio.ln().abs();
    gap >= 100f64.ln() || UNIT_RATIOS.iter().any(|unit| (gap - unit.ln()).abs() < UNIT_TOLERANCE)
}
/// Shapes measured to find a ratio shared by the feed.
const FEED_SAMPLE: usize = 200;
/// Shapes listed in the feed summary.
const EXAMPLE_CAP: usize = 50;

/// One shape's points in order: distance written in shapes.txt and km along the line.
#[derive(Default)]
pub(super) struct Ruler {
    dist: Vec<f64>,
    cum_km: Vec<f64>,
}

impl Ruler {
    /// Reads a shape; false when its distances are incomplete, decrease or never grow.
    pub(super) fn read(&mut self, shapes: &ShapeIndex<'_>, records: &EntityRecords, shape_id: &str) -> bool {
        self.dist.clear();
        self.cum_km.clear();
        let (Some(pts), Some(run)) = (shapes.get(shape_id), shapes.runs.get(shape_id)) else {
            return false;
        };
        let mut km = 0.0;
        for i in 0..pts.len() {
            let row = match run {
                ShapeRun::Range(from, _) => *from as usize + i,
                ShapeRun::Idx(rows) => rows[i] as usize,
            };
            let Some(dist) = records.shapes.dist(row) else {
                return false;
            };
            if self.dist.last().is_some_and(|&last| dist < last) {
                return false;
            }
            if i > 0 {
                let ((a, b), (c, d)) = (pts.at(i - 1), pts.at(i));
                km += haversine_km(a, b, c, d);
            }
            self.dist.push(dist);
            self.cum_km.push(km);
        }
        matches!((self.dist.first(), self.dist.last()), (Some(a), Some(b)) if b > a)
    }
}

impl Ruler {
    /// Km along the line at a stop_times.txt `shape_dist_traveled`, read through shapes.txt's own
    /// distances (no unit guessed). None when the place that distance names is farther than
    /// NEAR_M from the stop: then the two files are on different scales or the value is wrong.
    pub(super) fn km_at(&self, pts: ShapePts<'_>, sdt: f64, lat: f64, lon: f64) -> Option<f64> {
        let at_lat = interpolate(&self.dist, sdt, |i| pts.at(i).0);
        let at_lon = interpolate(&self.dist, sdt, |i| pts.at(i).1);
        (haversine_km(lat, lon, at_lat, at_lon) * 1000.0 <= NEAR_M)
            .then(|| interpolate(&self.dist, sdt, |i| self.cum_km[i]))
    }
}

/// A stop of a trip: the distance written in stop_times.txt and the stop's coordinates.
type Stop = (f64, f64, f64);

/// `value` at `x` on a line of increasing `xs`, like numpy.interp.
fn interpolate(xs: &[f64], x: f64, value: impl Fn(usize) -> f64) -> f64 {
    let i = xs.partition_point(|&v| v <= x);
    if i == 0 {
        return value(0);
    }
    if i == xs.len() {
        return value(i - 1);
    }
    let t = (x - xs[i - 1]) / (xs[i] - xs[i - 1]);
    value(i - 1) + t * (value(i) - value(i - 1))
}

/// Whether the stops' own distances already name their places on the line. Then the scale is the
/// same. It also protects a line that passes one place twice, where a stop can match either pass.
fn on_their_places(stops: &[Stop], ruler: &Ruler, pts: ShapePts<'_>) -> bool {
    let mut off: Vec<f64> = stops
        .iter()
        .map(|&(dist, lat, lon)| {
            let at_lat = interpolate(&ruler.dist, dist, |i| pts.at(i).0);
            let at_lon = interpolate(&ruler.dist, dist, |i| pts.at(i).1);
            haversine_km(lat, lon, at_lat, at_lon) * 1000.0
        })
        .collect();
    off.sort_unstable_by(f64::total_cmp);
    let mid = off.len() / 2;
    let median = if off.len().is_multiple_of(2) {
        (off[mid - 1] + off[mid]) / 2.0
    } else {
        off[mid]
    };
    let last = ruler.dist[ruler.dist.len() - 1];
    // On a short trip a wrong unit moves the stops by less than NEAR_M too.
    let hops_m: f64 = stops
        .windows(2)
        .map(|w| haversine_km(w[0].1, w[0].2, w[1].1, w[1].2) * 1000.0)
        .sum();
    median < NEAR_M.min(hops_m * 0.1) && stops[stops.len() - 1].0 <= last * FEED_RATIO
}

/// Places the stops on the line without going back, as near to it as possible (km per stop).
fn place(stops: &[Stop], ruler: &Ruler, pts: ShapePts<'_>) -> Option<Vec<f64>> {
    // Per stop: (km, total squared metres so far, choice at the previous stop).
    let mut steps: Vec<Vec<(f64, f64, usize)>> = Vec::with_capacity(stops.len());
    for &(_, lat, lon) in stops {
        let options = shape_positions_near(pts, &ruler.cum_km, lat, lon, NEAR_M);
        let step: Vec<(f64, f64, usize)> = match steps.last() {
            None => options.iter().map(|&(km, m)| (km, m * m, 0)).collect(),
            Some(prev) => {
                // Both lists run along the line: the cheapest place so far is kept, not searched for
                // again, so a line that passes a stop very often stays cheap.
                let (mut next, mut best): (usize, Option<usize>) = (0, None);
                let mut step = Vec::with_capacity(options.len());
                for &(km, m) in &options {
                    // 1 m of tolerance: two stops at one place.
                    while next < prev.len() && prev[next].0 <= km + 0.001 {
                        if best.is_none_or(|b| prev[next].1 < prev[b].1) {
                            best = Some(next);
                        }
                        next += 1;
                    }
                    if let Some(at) = best {
                        step.push((km, prev[at].1 + m * m, at));
                    }
                }
                step
            }
        };
        if step.is_empty() {
            return None;
        }
        steps.push(step);
    }
    let mut at = (0..steps.last()?.len()).min_by(|&a, &b| {
        steps[steps.len() - 1][a]
            .1
            .total_cmp(&steps[steps.len() - 1][b].1)
    })?;
    let mut km = vec![0.0; steps.len()];
    for (i, step) in steps.iter().enumerate().rev() {
        km[i] = step[at].0;
        at = step[at].2;
    }
    Some(km)
}

/// stop_times.txt distance per unit of shapes.txt distance; None when it cannot be told.
fn scale(stops: &[Stop], ruler: &Ruler, pts: ShapePts<'_>) -> Option<f64> {
    let km = place(stops, ruler, pts)?;
    if km[km.len() - 1] - km[0] < NEAR_M / 1000.0 {
        return None;
    }
    let x: Vec<f64> = km
        .iter()
        .map(|&k| interpolate(&ruler.cum_km, k, |i| ruler.dist[i]))
        .collect();
    // Least-squares line through (ruler, stop_times.txt); a bend means another problem.
    let n = x.len() as f64;
    let (mx, my) = (
        x.iter().sum::<f64>() / n,
        stops.iter().map(|s| s.0).sum::<f64>() / n,
    );
    let sxx: f64 = x.iter().map(|v| (v - mx).powi(2)).sum();
    let sxy: f64 = x
        .iter()
        .zip(stops)
        .map(|(v, s)| (v - mx) * (s.0 - my))
        .sum();
    let k = sxy / sxx;
    let range = stops[stops.len() - 1].0 - stops[0].0;
    // A large ratio stays certain when the distances are rough (mdb-2836: the line's are rounded).
    let bend = if k > 2.5 || k < 0.4 { 0.25 } else { 0.04 };
    let straight = x
        .iter()
        .zip(stops)
        .all(|(v, s)| (s.0 - (my + k * (v - mx))).abs() <= bend * range);
    (k.is_finite() && k > 0.0 && straight).then_some(k)
}

struct Flag<'a> {
    trip: usize,
    shape_id: &'a str,
    ratio: f64,
    shape_max: f64,
    length_km: f64,
}

pub(super) fn check(
    records: &EntityRecords,
    idx: &StopTimesIndex<'_>,
    shapes: &ShapeIndex<'_>,
    stop_coords: &FxHashMap<&str, (f64, f64)>,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    if !records.shapes.has_dist() {
        return;
    }
    let ti = &records.trip_interns;
    let mut trips_by_shape: FxHashMap<&str, Vec<u32>> = FxHashMap::default();
    for (i, trip) in records.trips.iter().enumerate() {
        if let Some(shape_id) = ti.shape_id(trip).filter(|s| !s.is_empty()) {
            trips_by_shape.entry(shape_id).or_default().push(i as u32);
        }
    }
    let mut by_shape: Vec<(&str, Vec<u32>)> = trips_by_shape.into_iter().collect();
    by_shape.sort_unstable_by_key(|s| s.0);

    let stops_of = |trip: u32, out: &mut Vec<Stop>| -> bool {
        out.clear();
        let id = records.trips[trip as usize].trip_id.as_str();
        for st in idx.by_trip.get(id).copied().unwrap_or_default() {
            if let (Some(dist), Some(&(lat, lon))) = (
                st.shape_dist_traveled(),
                stop_coords.get(idx.stop_id_of(st)),
            ) {
                out.push((dist, lat, lon));
            }
        }
        out.len() > 1 && out.windows(2).all(|w| w[1].0 > w[0].0)
    };

    let mut ruler = Ruler::default();
    let mut stops: Vec<Stop> = Vec::new();
    let mut seen: FxHashSet<(u64, u64, usize)> = FxHashSet::default();
    let mut flags: Vec<Flag<'_>> = Vec::new();
    // A ratio too small to judge one shape by, measured on a sample spread over the feed.
    let step = by_shape.len().div_ceil(FEED_SAMPLE).max(1);
    let mut sample: Vec<f64> = Vec::new();
    for (n, (shape_id, trips)) in by_shape.iter().enumerate() {
        if !ruler.read(shapes, records, shape_id) {
            continue;
        }
        let Some(pts) = shapes.get(shape_id) else {
            continue;
        };
        seen.clear();
        let in_sample = n % step == 0;
        // Of the shape's trips, the one furthest from the shape's own scale.
        let mut furthest: Option<f64> = None;
        for &trip in trips {
            if !stops_of(trip, &mut stops) {
                continue;
            }
            // Trips with the same distances give the same answer.
            let (first, last) = (stops[0].0, stops[stops.len() - 1].0);
            if !seen.insert((first.to_bits(), last.to_bits(), stops.len())) {
                continue;
            }
            let fits = on_their_places(&stops, &ruler, pts);
            if fits && !in_sample {
                continue;
            }
            let Some(ratio) = scale(&stops, &ruler, pts) else {
                continue;
            };
            if furthest.is_none_or(|f| ratio.ln().abs() > f.ln().abs()) {
                furthest = Some(ratio);
            }
            if !fits && ratio.ln().abs() > SHAPE_RATIO.ln() {
                flags.push(Flag {
                    trip: trip as usize,
                    shape_id,
                    ratio,
                    shape_max: ruler.dist[ruler.dist.len() - 1],
                    length_km: ruler.cum_km[ruler.cum_km.len() - 1],
                });
                break;
            }
        }
        if in_sample {
            sample.extend(furthest);
        }
    }
    if flags.is_empty() {
        if let Some(shared) = shared_ratio(&mut sample) {
            for (shape_id, trips) in &by_shape {
                if !ruler.read(shapes, records, shape_id) {
                    continue;
                }
                let Some(pts) = shapes.get(shape_id) else {
                    continue;
                };
                seen.clear();
                let found = trips.iter().find_map(|&trip| {
                    if !stops_of(trip, &mut stops) {
                        return None;
                    }
                    let (first, last) = (stops[0].0, stops[stops.len() - 1].0);
                    if !seen.insert((first.to_bits(), last.to_bits(), stops.len())) {
                        return None;
                    }
                    let ratio = scale(&stops, &ruler, pts)?;
                    ((ratio / shared).ln().abs() < 0.02).then_some((trip, ratio))
                });
                if let Some((trip, ratio)) = found {
                    flags.push(Flag {
                        trip: trip as usize,
                        shape_id,
                        ratio,
                        shape_max: ruler.dist[ruler.dist.len() - 1],
                        length_km: ruler.cum_km[ruler.cum_km.len() - 1],
                    });
                }
            }
        }
    }
    emit(&flags, records, idx, notices, ctr);
}

/// The ratio at least 80% of the measured shapes share, when it is not 1.
fn shared_ratio(sample: &mut [f64]) -> Option<f64> {
    if sample.len() < 5 {
        return None;
    }
    sample.sort_unstable_by(f64::total_cmp);
    let median = sample[sample.len() / 2];
    let same = sample
        .iter()
        .filter(|&&r| (r / median).ln().abs() < 0.02)
        .count();
    (median.ln().abs() > FEED_RATIO.ln() && same * 5 >= sample.len() * 4).then_some(median)
}

fn emit(
    flags: &[Flag<'_>],
    records: &EntityRecords,
    idx: &StopTimesIndex<'_>,
    notices: &mut Vec<Notice>,
    ctr: &mut u32,
) {
    if flags.is_empty() {
        return;
    }
    const REMEDIATION: &str =
        "Write shape_dist_traveled in the same unit in stop_times.txt and shapes.txt.";
    const REMEDIATION_MISMATCH: &str = "Compare the stop distances with the route line and correct the file that is wrong; both must measure the same path in the same unit.";
    let units = flags.iter().all(|f| is_unit_ratio(f.ratio));
    let flagged: FxHashSet<&str> = flags.iter().map(|f| f.shape_id).collect();
    let affected_trips = records
        .trips
        .iter()
        .filter(|t| {
            records
                .trip_interns
                .shape_id(t)
                .is_some_and(|s| flagged.contains(s))
                && idx.by_trip.get(t.trip_id.as_str()).is_some_and(|st| {
                    st.iter()
                        .filter(|st| st.shape_dist_traveled().is_some())
                        .count()
                        > 1
                })
        })
        .count();
    // The last stop with a distance: what the planner card compares with the shape's end.
    let last_stop = |flag: &Flag<'_>| {
        idx.by_trip
            .get(records.trips[flag.trip].trip_id.as_str())
            .and_then(|stops| {
                stops
                    .iter()
                    .rev()
                    .find_map(|st| st.shape_dist_traveled().map(|dist| (dist, st)))
            })
    };
    let details = |flag: &Flag<'_>, prefix: &str, d: &mut gtfs_core::NoticeDetails| {
        d.insert(format!("{prefix}shape_id"), flag.shape_id.to_string());
        d.insert(
            format!("{prefix}shape_max"),
            format!("{:.2}", flag.shape_max),
        );
        d.insert(format!("{prefix}ratio"), format!("{}", flag.ratio));
        d.insert(
            format!("{prefix}shape_length_m"),
            format!("{:.0}", flag.length_km * 1000.0),
        );
        if let Some((dist, st)) = last_stop(flag) {
            d.insert(format!("{prefix}stop_times_max"), format!("{dist:.2}"));
            d.insert(format!("{prefix}stop_id"), idx.stop_id_of(st).to_string());
            if let Some(sequence) = st.stop_sequence() {
                d.insert(format!("{prefix}stop_sequence"), sequence.to_string());
            }
        }
    };
    // One shape: a trip finding. Several: one export setting, so one feed summary with examples.
    if let [flag] = flags {
        let trip_id = records.trips[flag.trip].trip_id.as_str();
        let ratio = if flag.ratio < 0.1 {
            format!("{:.5}", flag.ratio)
        } else {
            format!("{:.2}", flag.ratio)
        };
        let mut n = k6_notice(
            ctr,
            "STM_024",
            EntityType::Trip,
            Some(trip_id.to_string()),
            Some(trip_id.to_string()),
            "stop_times.txt",
            None,
            Some("shape_dist_traveled"),
            last_stop(flag).map(|(dist, _)| format!("{dist:.2}")),
            Some(format!("{:.2}", flag.shape_max)),
            if units {
                format!(
                    "For trip '{trip_id}', shape_dist_traveled in stop_times.txt is {ratio}× the value of shape '{}' at the same stops — the two files use different units.",
                    flag.shape_id
                )
            } else {
                format!(
                    "For trip '{trip_id}', shape_dist_traveled in stop_times.txt is {ratio}× the value of shape '{}' at the same stops.",
                    flag.shape_id
                )
            },
            if units { REMEDIATION } else { REMEDIATION_MISMATCH },
        );
        let d = n.details.get_or_insert_with(Default::default);
        if !units {
            d.insert("message_variant", "mismatch");
        }
        details(flag, "", d);
        d.insert("affected_trips", affected_trips.to_string());
        notices.push(n);
        return;
    }
    let mut n = k6_notice(
        ctr,
        "STM_024",
        EntityType::Feed,
        None,
        None,
        "stop_times.txt",
        None,
        Some("shape_dist_traveled"),
        Some(flags.len().to_string()),
        None,
        if units {
            format!(
                "On {} shapes, shape_dist_traveled in stop_times.txt and shapes.txt use different units ({affected_trips} trips).",
                flags.len()
            )
        } else {
            format!(
                "On {} shapes, shape_dist_traveled in stop_times.txt and shapes.txt do not match at the same stops ({affected_trips} trips).",
                flags.len()
            )
        },
        if units { REMEDIATION } else { REMEDIATION_MISMATCH },
    );
    let d = n.details.get_or_insert_with(Default::default);
    d.insert("message_variant", if units { "feed_summary" } else { "feed_mismatch" });
    d.insert("affected_shapes", flags.len().to_string());
    d.insert("affected_trips", affected_trips.to_string());
    for (i, flag) in flags.iter().take(EXAMPLE_CAP).enumerate() {
        let prefix = format!("example_{i}_");
        d.insert(
            format!("{prefix}trip"),
            records.trips[flag.trip].trip_id.to_string(),
        );
        details(flag, &prefix, d);
    }
    notices.push(n);
}
