//! The days a service runs, kept as its calendar rows instead of one entry per day.
//!
//! One calendar row may span a thousand years: 40 such rows took 2.6 GB as sets of days, and 1,204
//! calendars that end in 2099 took 346 MB instead of 111 (mdb-3230). Here the memory follows the
//! number of rows; days are produced when a rule asks for them.

use rustc_hash::FxHashMap;

use crate::k5_derived::{jdn_to_yyyymmdd, ymd_to_jdn};

/// Consecutive days (Julian Day Numbers, both ends included) that share one weekday pattern.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    start: u32,
    end: u32,
    /// Bit `jdn % 7`: Monday = 0 … Sunday = 6. Never 0.
    weekdays: u8,
}

impl Span {
    fn runs(&self, jdn: u32) -> bool {
        self.weekdays >> (jdn % 7) & 1 == 1
    }

    fn count(&self) -> usize {
        let days = self.end - self.start + 1;
        let rest = (self.end - days % 7 + 1..=self.end).filter(|&jdn| self.runs(jdn)).count();
        (days / 7) as usize * self.weekdays.count_ones() as usize + rest
    }
}

/// Set of YYYYMMDD dates. Iteration is in ascending order.
#[derive(Debug, Clone, Default)]
pub struct DateSet {
    /// Ascending, not overlapping.
    spans: Vec<Span>,
    /// Days outside the pattern of the spans, ascending.
    added: Vec<u32>,
    /// Days of the spans on which the service does not run, ascending.
    removed: Vec<u32>,
    len: usize,
    last: Option<u32>,
}

impl DateSet {
    /// `rows`: (first day, last day, weekdays) of each calendar row, days as Julian Day Numbers.
    /// A date both added and removed is removed.
    pub(crate) fn new(rows: &[(u32, u32, u8)], added: &[u32], removed: &[u32]) -> Self {
        let mut set = Self { spans: union_of(rows), ..Self::default() };
        let mut removed = removed.to_vec();
        removed.sort_unstable();
        removed.dedup();
        let mut added = added.to_vec();
        added.sort_unstable();
        added.dedup();
        added.retain(|&d| !set.in_spans(d) && removed.binary_search(&d).is_err());
        removed.retain(|&d| set.in_spans(d));
        added.shrink_to_fit();
        removed.shrink_to_fit();
        set.len = set.spans.iter().map(Span::count).sum::<usize>() - removed.len() + added.len();
        set.removed = removed;
        let last_of_spans = set.spans.iter().rev().find_map(|span| {
            (span.start..=span.end)
                .rev()
                .filter(|&jdn| span.runs(jdn))
                .map(jdn_to_yyyymmdd)
                .find(|d| set.removed.binary_search(d).is_err())
        });
        set.last = last_of_spans.max(added.last().copied());
        set.added = added;
        set
    }

    fn in_spans(&self, date: u32) -> bool {
        let (y, m, d) = (date / 10_000, date / 100 % 100, date % 100);
        if self.spans.is_empty() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return false;
        }
        let jdn = ymd_to_jdn(y, m, d);
        // 31 February has the number of a day in March.
        if jdn_to_yyyymmdd(jdn) != date {
            return false;
        }
        let i = self.spans.partition_point(|span| span.end < jdn);
        self.spans.get(i).is_some_and(|span| span.start <= jdn && span.runs(jdn))
    }

    pub fn contains(&self, date: &u32) -> bool {
        self.added.binary_search(date).is_ok()
            || (self.in_spans(*date) && self.removed.binary_search(date).is_err())
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn first(&self) -> Option<u32> {
        self.iter().next()
    }

    pub fn last(&self) -> Option<u32> {
        self.last
    }

    /// First day of the set on or after `date`.
    pub fn first_from(&self, date: u32) -> Option<u32> {
        let from = self.spans.iter().find_map(|span| {
            let start = if jdn_to_yyyymmdd(span.start) >= date {
                span.start
            } else {
                ymd_to_jdn(date / 10_000, date / 100 % 100, date % 100)
            };
            (start..=span.end)
                .filter(|&jdn| span.runs(jdn))
                .map(jdn_to_yyyymmdd)
                .find(|d| *d >= date && self.removed.binary_search(d).is_err())
        });
        let added = self.added.get(self.added.partition_point(|&d| d < date)).copied();
        match (from, added) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// First day both sets have. Days are walked only where the spans share a weekday, so two long
    /// calendars are compared in a few steps.
    pub fn first_shared(&self, other: &Self) -> Option<u32> {
        self.first_shared_from(other, 0)
    }

    /// First day both sets have on or after `date`.
    pub fn first_shared_from(&self, other: &Self, date: u32) -> Option<u32> {
        let from = if date == 0 { 0 } else { number(date) };
        let mut first: Option<u32> = None;
        let mut keep = |d: u32| first = Some(first.map_or(d, |f| f.min(d)));
        let (mut i, mut j) = (0, 0);
        while let (Some(a), Some(b)) = (self.spans.get(i), other.spans.get(j)) {
            let weekdays = a.weekdays & b.weekdays;
            if weekdays != 0 {
                let day = (a.start.max(b.start).max(from)..=a.end.min(b.end))
                    .filter(|jdn| weekdays >> (jdn % 7) & 1 == 1)
                    .map(jdn_to_yyyymmdd)
                    .find(|d| {
                        self.removed.binary_search(d).is_err()
                            && other.removed.binary_search(d).is_err()
                    });
                if let Some(day) = day {
                    keep(day);
                    break;
                }
            }
            if a.end <= b.end {
                i += 1;
            } else {
                j += 1;
            }
        }
        for (days, set) in [(&self.added, other), (&other.added, self)] {
            if let Some(&day) = days.iter().find(|&d| *d >= date && set.contains(d)) {
                keep(day);
            }
        }
        first
    }

    /// Whether the service runs on one of the `weekdays` (bit `jdn % 7`).
    pub(crate) fn runs_on(&self, weekdays: u8) -> bool {
        let hit = |jdn: u32| weekdays >> (jdn % 7) & 1 == 1;
        self.added.iter().any(|&date| hit(number(date)))
            || self.spans.iter().filter(|span| span.weekdays & weekdays != 0).any(|span| {
                (span.start..=span.end)
                    .filter(|&jdn| span.runs(jdn) && hit(jdn))
                    .any(|jdn| self.removed.binary_search(&jdn_to_yyyymmdd(jdn)).is_err())
            })
    }

    /// Neighbouring days of the set with at least `min` days missing between them, ascending.
    pub(crate) fn gaps(&self, min: u32) -> Vec<(u32, u32)> {
        let mut gaps = Vec::new();
        let mut days = self.iter();
        let Some(mut before) = days.next() else {
            return gaps;
        };
        let mut check = |a: u32, b: u32| {
            if number(b).saturating_sub(number(a)).saturating_sub(1) >= min {
                gaps.push((a, b));
            }
        };
        loop {
            // A weekday that repeats every week leaves at most 6 days between two services.
            if let Some((next, last)) = (min >= 7).then(|| days.skip_weeks()).flatten() {
                check(before, next);
                before = last;
            }
            let Some(day) = days.next() else {
                return gaps;
            };
            check(before, day);
            before = day;
        }
    }

    pub fn iter(&self) -> Iter<'_> {
        Iter { set: self, span: 0, day: None, base: None, started: false, added: 0, removed: 0 }
    }
}

/// Julian Day Number of a YYYYMMDD date.
fn number(date: u32) -> u32 {
    ymd_to_jdn(date / 10_000, date / 100 % 100, date % 100)
}

/// The days grouped by which of `sets` have them: (indices into `sets`, days), both ascending.
/// Days no set has are left out.
///
/// Between two dates at which any set changes, days of one weekday have the same sets, so one of
/// them stands for all. Going through every day of every set took 40 calendars of a thousand years
/// 1.2 GB.
pub(crate) fn days_by_sets(sets: &[&DateSet]) -> Vec<(Vec<usize>, Vec<u32>)> {
    let number = |&date: &u32| number(date);
    let mut edges: Vec<u32> = Vec::new();
    for set in sets {
        edges.extend(set.spans.iter().flat_map(|span| [span.start, span.end + 1]));
        let single = set.added.iter().chain(&set.removed).map(number);
        edges.extend(single.flat_map(|jdn| [jdn, jdn + 1]));
    }
    edges.sort_unstable();
    edges.dedup();
    // Slot: the first day of a weekday between two edges. `slots[i]` = first slot of edge i.
    let mut slots: Vec<usize> = Vec::with_capacity(edges.len());
    let mut slot_count = 0;
    for (i, &edge) in edges.iter().enumerate() {
        slots.push(slot_count);
        slot_count += edges.get(i + 1).map_or(0, |&next| (next - edge).min(7) as usize);
    }

    // Slots of one group have the same sets so far; each set splits the groups it has a part of.
    let mut group = vec![0u32; slot_count];
    // Group → (group it was split from, set that split it).
    let mut from: Vec<(u32, usize)> = vec![(0, 0)];
    for (n, set) in sets.iter().enumerate() {
        let mut split: FxHashMap<u32, u32> = FxHashMap::default();
        let mut put = |slot: usize| {
            let old = group[slot];
            group[slot] = *split.entry(old).or_insert_with(|| {
                from.push((old, n));
                from.len() as u32 - 1
            });
        };
        let mut removed = set.removed.iter().map(number).peekable();
        for span in &set.spans {
            let mut i = edges.partition_point(|&edge| edge < span.start);
            while edges[i] <= span.end {
                // A removed day stands alone between two edges.
                if removed.next_if_eq(&edges[i]).is_none() {
                    let count = (edges[i + 1] - edges[i]).min(7);
                    (0..count)
                        .filter(|day| span.runs(edges[i] + day))
                        .for_each(|day| put(slots[i] + day as usize));
                }
                i += 1;
            }
        }
        for jdn in set.added.iter().map(number) {
            put(slots[edges.partition_point(|&edge| edge < jdn)]);
        }
    }

    let mut days: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
    for (i, ends) in edges.windows(2).enumerate() {
        for day in 0..(ends[1] - ends[0]).min(7) {
            let group = group[slots[i] + day as usize];
            if group != 0 {
                days.entry(group).or_default().extend((ends[0] + day..ends[1]).step_by(7));
            }
        }
    }
    days.into_iter()
        .map(|(mut group, mut days)| {
            let mut members = Vec::new();
            while group != 0 {
                let (parent, set) = from[group as usize];
                members.push(set);
                group = parent;
            }
            members.reverse();
            days.sort_unstable();
            days.iter_mut().for_each(|day| *day = jdn_to_yyyymmdd(*day));
            (members, days)
        })
        .collect()
}

/// Number of distinct days in `sets`.
pub(crate) fn distinct_days<'a>(sets: impl Iterator<Item = &'a DateSet> + Clone) -> usize {
    AllDays::of(sets).days.iter().map(|word| word.count_ones() as usize).sum()
}

/// The days of several sets together, one bit per day.
pub(crate) struct AllDays {
    first: u32,
    days: Vec<u64>,
}

impl AllDays {
    fn contains(&self, jdn: u32) -> bool {
        jdn.checked_sub(self.first).is_some_and(|day| {
            self.days.get(day as usize / 64).is_some_and(|word| word >> (day % 64) & 1 == 1)
        })
    }

    /// Whether every day between the neighbouring days `gap` of `set` that falls on a weekday of
    /// `set` is among these days.
    pub(crate) fn fill(&self, set: &DateSet, gap: (u32, u32)) -> bool {
        let days = number(gap.0) + 1..number(gap.1);
        (0..7u32)
            .filter(|dow| set.runs_on(1 << dow))
            .all(|dow| days.clone().filter(|jdn| jdn % 7 == dow).all(|jdn| self.contains(jdn)))
    }

    pub(crate) fn of<'a>(sets: impl Iterator<Item = &'a DateSet> + Clone) -> Self {
        let (first, days) = day_bits(sets);
        Self { first, days }
    }
}

/// (first day, one bit per day from there on).
fn day_bits<'a>(sets: impl Iterator<Item = &'a DateSet> + Clone) -> (u32, Vec<u64>) {
    // A span may start and end on days on which the service does not run.
    let ends = sets.clone().flat_map(|set| {
        let spans = set.spans.iter().flat_map(|span| [span.start, span.end]);
        spans.chain(set.added.iter().map(|&date| number(date)))
    });
    let (Some(first), Some(last)) = (ends.clone().min(), ends.max()) else {
        return (0, Vec::new());
    };
    let mut days = vec![0u64; ((last - first) / 64 + 1) as usize];
    // The bits of one weekday in a word whose first day has weekday 0.
    let weekly = (0..64).step_by(7).fold(0u64, |word, bit| word | 1 << bit);
    let mut mark = |from: u32, to: u32, weekdays: u8| {
        let (from, to) = (from - first, to - first);
        for word in from / 64..=to / 64 {
            let monday = (7 - (first + word * 64) % 7) % 7;
            let mut bits = 0;
            for dow in (0..7).filter(|dow| weekdays >> dow & 1 == 1) {
                bits |= weekly << ((monday + dow) % 7);
            }
            if word == from / 64 {
                bits &= u64::MAX << (from % 64);
            }
            if word == to / 64 {
                bits &= u64::MAX >> (63 - to % 64);
            }
            days[word as usize] |= bits;
        }
    };
    for set in sets {
        let mut removed = set.removed.iter().map(|&date| number(date)).peekable();
        for span in &set.spans {
            // Between two removed days the whole stretch is marked at once.
            let mut from = span.start;
            while let Some(day) = removed.next_if(|&day| day <= span.end) {
                if from < day {
                    mark(from, day - 1, span.weekdays);
                }
                from = day + 1;
            }
            if from <= span.end {
                mark(from, span.end, span.weekdays);
            }
        }
        for day in set.added.iter().map(|&date| number(date)) {
            mark(day, day, 127);
        }
    }
    (first, days)
}

/// Ascending spans in which each day has the weekdays of every row that covers it.
fn union_of(rows: &[(u32, u32, u8)]) -> Vec<Span> {
    let rows = || rows.iter().filter(|&&(start, end, weekdays)| start <= end && weekdays != 0);
    let mut spans: Vec<Span> = Vec::new();
    let mut edges: Vec<(u32, u8, bool)> = rows()
        .flat_map(|&(start, end, weekdays)| [(start, weekdays, true), (end + 1, weekdays, false)])
        .collect();
    edges.sort_unstable_by_key(|&(jdn, _, _)| jdn);
    // Rows that run on each weekday at the current day.
    let mut open = [0u32; 7];
    for (i, &(jdn, weekdays, opens)) in edges.iter().enumerate() {
        for (dow, rows) in open.iter_mut().enumerate() {
            if weekdays >> dow & 1 == 1 {
                *rows = if opens { *rows + 1 } else { rows.wrapping_sub(1) };
            }
        }
        let Some(&(next, _, _)) = edges.get(i + 1) else { break };
        let weekdays = (0..7).fold(0u8, |mask, dow| mask | (u8::from(open[dow] != 0) << dow));
        if next == jdn || weekdays == 0 {
            continue;
        }
        match spans.last_mut() {
            Some(last) if last.end + 1 == jdn && last.weekdays == weekdays => last.end = next - 1,
            _ => spans.push(Span { start: jdn, end: next - 1, weekdays }),
        }
    }
    spans.shrink_to_fit();
    spans
}

pub struct Iter<'a> {
    set: &'a DateSet,
    span: usize,
    /// Current day of the current span: (Julian Day Number, YYYYMMDD).
    day: Option<(u32, u32)>,
    /// Next day of the spans, not returned yet.
    base: Option<u32>,
    started: bool,
    added: usize,
    removed: usize,
}

impl Iter<'_> {
    /// Next day of the spans that is not removed.
    fn next_base(&mut self) -> Option<u32> {
        loop {
            let span = self.set.spans.get(self.span)?;
            let (jdn, date) = match self.day {
                None => (span.start, jdn_to_yyyymmdd(span.start)),
                Some((jdn, _)) if jdn >= span.end => {
                    self.span += 1;
                    self.day = None;
                    continue;
                }
                // Dividing for every day is slow; only the end of a month needs it.
                Some((jdn, date)) if date % 100 < 28 => (jdn + 1, date + 1),
                Some((jdn, _)) => (jdn + 1, jdn_to_yyyymmdd(jdn + 1)),
            };
            self.day = Some((jdn, date));
            if !span.runs(jdn) {
                continue;
            }
            if self.set.removed.get(self.removed) == Some(&date) {
                self.removed += 1;
                continue;
            }
            return Some(date);
        }
    }
}

impl Iter<'_> {
    /// When the coming days repeat every week, goes on to the last of those weeks: returns the
    /// next day and the day it went to, both of which count as returned.
    fn skip_weeks(&mut self) -> Option<(u32, u32)> {
        let (next, (jdn, _)) = self.base.zip(self.day)?;
        let mut end = self.set.spans.get(self.span)?.end + 1;
        for other in [self.set.removed.get(self.removed), self.set.added.get(self.added)] {
            end = end.min(other.map_or(u32::MAX, |&date| number(date)));
        }
        let weeks = end.checked_sub(jdn + 1)? / 7;
        if weeks == 0 {
            return None;
        }
        let last = jdn_to_yyyymmdd(jdn + weeks * 7);
        self.day = Some((jdn + weeks * 7, last));
        self.base = self.next_base();
        Some((next, last))
    }
}

impl Iterator for Iter<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        if !self.started {
            self.started = true;
            self.base = self.next_base();
        }
        let added = self.set.added.get(self.added).copied();
        match (self.base, added) {
            (Some(base), Some(day)) if day < base => {
                self.added += 1;
                Some(day)
            }
            (Some(base), _) => {
                self.base = self.next_base();
                Some(base)
            }
            (None, day) => {
                self.added += usize::from(day.is_some());
                day
            }
        }
    }
}

impl<'a> IntoIterator for &'a DateSet {
    type Item = u32;
    type IntoIter = Iter<'a>;
    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

impl FromIterator<u32> for DateSet {
    fn from_iter<I: IntoIterator<Item = u32>>(dates: I) -> Self {
        Self::new(&[], &dates.into_iter().collect::<Vec<_>>(), &[])
    }
}

impl<const N: usize> From<[u32; N]> for DateSet {
    fn from(dates: [u32; N]) -> Self {
        dates.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// The definition: every day of every row written out, then the exceptions.
    fn written_out(rows: &[(u32, u32, u8)], added: &[u32], removed: &[u32]) -> BTreeSet<u32> {
        let mut days: BTreeSet<u32> = rows
            .iter()
            .flat_map(|&(start, end, w)| (start..=end).filter(move |jdn| w >> (jdn % 7) & 1 == 1))
            .map(jdn_to_yyyymmdd)
            .collect();
        days.extend(added);
        removed.iter().for_each(|d| {
            days.remove(d);
        });
        days
    }

    #[test]
    fn a_date_set_agrees_with_the_days_written_out() {
        let mut seed = 20_261_225u64;
        let mut next = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as u32 % n
        };
        // Around the end of February in a leap year and in 1900, which is not one.
        let bases = [ymd_to_jdn(2024, 2, 10), ymd_to_jdn(1900, 2, 10), ymd_to_jdn(2026, 12, 20)];
        let mut sets: Vec<(DateSet, BTreeSet<u32>)> = Vec::new();
        for round in 0..6000 {
            let base = bases[round / 2 % 3];
            let rows: Vec<(u32, u32, u8)> = (0..next(4))
                .map(|_| {
                    let start = base + next(40);
                    (start, start + next(45), next(128) as u8)
                })
                .collect();
            let mut dates = |n: u32| -> Vec<u32> {
                (0..next(n)).map(|_| jdn_to_yyyymmdd(base + next(90))).collect()
            };
            let (added, removed) = (dates(8), dates(12));
            let set = DateSet::new(&rows, &added, &removed);
            let days = written_out(&rows, &added, &removed);
            assert!(set.iter().eq(days.iter().copied()), "{rows:?} +{added:?} -{removed:?}");
            assert_eq!(set.len(), days.len());
            assert_eq!(set.is_empty(), days.is_empty());
            assert_eq!((set.first(), set.last()), (days.first().copied(), days.last().copied()));
            let written: Vec<u32> = days.iter().copied().collect();
            for min in [0, 1, 3, 6, 7, 8, 14] {
                let missing = |w: &&[u32; 2]| number(w[1]) - number(w[0]) > min;
                let expected: Vec<(u32, u32)> =
                    written.array_windows().filter(missing).map(|w| (w[0], w[1])).collect();
                assert_eq!(set.gaps(min), expected, "{min}: {rows:?} +{added:?} -{removed:?}");
            }
            for weekdays in [0b110_0000, 1, 0b1000] {
                let expected = days.iter().any(|&d| weekdays >> (number(d) % 7) & 1 == 1);
                assert_eq!(set.runs_on(weekdays), expected);
            }
            for jdn in base - 2..base + 95 {
                let d = jdn_to_yyyymmdd(jdn);
                assert_eq!(set.contains(&d), days.contains(&d), "{d}");
                assert_eq!(set.first_from(d), days.range(d..).next().copied(), "{d}");
            }
            sets.push((set, days));
        }
        for [(a, days_a), (b, days_b)] in sets.as_chunks::<2>().0 {
            assert_eq!(a.first_shared(b), days_a.intersection(days_b).next().copied());
            // From the days themselves and from the day after each.
            for from in days_a.iter().step_by(1 + days_a.len() / 5).flat_map(|&d| [d, d + 1]) {
                let expected = days_a.intersection(days_b).find(|&&d| d >= from).copied();
                assert_eq!(a.first_shared_from(b, from), expected, "from {from}");
            }
        }
        for (i, some) in sets.chunks(7).enumerate() {
            let some = &some[..1 + i % some.len()];
            let mut expected: BTreeMap<Vec<usize>, Vec<u32>> = BTreeMap::new();
            for day in some.iter().flat_map(|(_, days)| days).collect::<BTreeSet<_>>() {
                let members = (0..some.len()).filter(|&n| some[n].1.contains(day)).collect();
                expected.entry(members).or_default().push(*day);
            }
            let distinct: usize = expected.values().map(Vec::len).sum();
            assert_eq!(distinct_days(some.iter().map(|(set, _)| set)), distinct);
            let mut found = days_by_sets(&some.iter().map(|(set, _)| set).collect::<Vec<_>>());
            found.sort();
            assert_eq!(found, expected.into_iter().collect::<Vec<_>>());
        }
        assert!(!DateSet::new(&[(bases[0], bases[0] + 60, 127)], &[], &[]).contains(&20240231));
    }

    #[test]
    fn a_calendar_of_a_thousand_years_takes_one_span() {
        let (from, to) = (ymd_to_jdn(1900, 1, 1), ymd_to_jdn(2999, 12, 31));
        let set = DateSet::new(&[(from, to, 127), (from, to, 1)], &[], &[20240229]);
        assert_eq!((set.spans.len(), set.added.len(), set.removed.len()), (1, 0, 1));
        assert_eq!(set.len() as u32, to - from);
        assert_eq!(set.last(), Some(29991231));
        let sundays = DateSet::new(&[(from, to, 64)], &[], &[]);
        let mondays = DateSet::new(&[(from, to, 1)], &[], &[]);
        assert_eq!(sundays.first_shared(&mondays), None);
    }
}
