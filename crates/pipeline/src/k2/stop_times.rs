use gtfs_core::{EntityType, Notice, Severity};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use std::borrow::Cow;
#[cfg(feature = "parallel")]
use std::io;
use std::io::Read;
#[cfg(any(feature = "parallel", test))]
use std::io::Cursor;

use super::stop_headsigns::StopHeadsigns;
use super::common::{get_col, get_col_raw, make_k2_notice, ParseError};
#[cfg(feature = "parallel")]
use crate::decompress_guard::{DecompressionLimits, GuardedReader, DEFAULT_DECOMPRESSION_LIMITS};
use crate::k1_parse::{RawFile, ARC033_VALUE_CHARS, RFC4180_AFTER_CLOSE, RFC4180_BARE_QUOTE};

/// Hard per-entry budget for paths where K2 reopens the ZIP after K1.
pub(crate) const K2_MAX_STREAM_BYTES: usize = 512 * 1024 * 1024;
/// Native parallel parsing keeps a decompressed body only for smaller entries.
/// Above this threshold the ZIP entry is consumed directly to avoid materialising
/// a multi-gigabyte `stop_times.txt` before any rows are indexed.
#[cfg(feature = "parallel")]
const PARALLEL_BODY_STREAM_THRESHOLD: u64 = if cfg!(test) { 6_000 } else { 512 * 1024 * 1024 };

/// Native per-entry and archive-total budgets for K2's second ZIP pass. They mirror
/// K1's `DEFAULT_DECOMPRESSION_LIMITS` so a stream entry cannot escape the
/// decompression contract just because K1 only probed its first bytes.
pub(crate) const K2_NATIVE_MAX_ENTRY_BYTES: usize = saturating_usize(
    crate::decompress_guard::DEFAULT_DECOMPRESSION_LIMITS.max_entry_decompressed,
);
pub(crate) const K2_NATIVE_MAX_TOTAL_BYTES: usize = saturating_usize(
    crate::decompress_guard::DEFAULT_DECOMPRESSION_LIMITS.max_total_decompressed,
);

/// `as usize` would wrap 12/16 GiB to 0 on wasm32; saturate instead.
const fn saturating_usize(v: u64) -> usize {
    if v > usize::MAX as u64 {
        usize::MAX
    } else {
        v as usize
    }
}

/// What is wrong with the ZIP entry when `error` comes from the ZIP reader (bad checksum, wrong
/// size, broken deflate data). `None` for a decompression guard trip: there the file is too
/// large, not damaged.
pub(crate) fn zip_damage(error: &std::io::Error) -> Option<String> {
    error.get_ref()?.downcast_ref::<gtfszip_core::Error>().map(ToString::to_string)
}

/// Wraps a reopened ZIP entry in the same ratio/size guard K1 uses. K1 only probes
/// the first ~16 MiB of a streamed entry, so without this a payload that turns
/// highly compressible after the probe escaped the ratio check.
pub(crate) fn guard_entry<'a, R: Read>(
    entry: R,
    compressed_size: u64,
    total: &'a mut u64,
) -> crate::decompress_guard::GuardedReader<'a, R> {
    crate::decompress_guard::GuardedReader::new(
        entry,
        crate::decompress_guard::DEFAULT_DECOMPRESSION_LIMITS,
        total,
        compressed_size,
    )
}

/// SDK builds pass `max_data_rows` and get the small SDK cap; native callers get
/// the large-feed cap (never unbounded).
pub(crate) fn stream_byte_limit(max_data_rows: Option<usize>) -> usize {
    if max_data_rows.is_some() {
        K2_MAX_STREAM_BYTES
    } else {
        K2_NATIVE_MAX_ENTRY_BYTES
    }
}

/// Whether ZIP-streamed row buffers are sized from a counting pass first.
///
/// ZIP-declared sizes are not trusted for capacity, so without a count the stop_times and
/// shapes row buffers grow by doubling. WebAssembly memory never shrinks: each doubling's
/// old + new buffers stay in the high-water mark, and mdb-2014 reached ~15 GB in the browser.
/// Native builds skip the extra pass: large reallocations there move pages instead of
/// copying, and capacity that is never written is not resident.
pub(crate) const PRECOUNT_ZIP_ROWS: bool = cfg!(target_family = "wasm");

/// Line count of a ZIP entry, read once through the same decompression guard the stream
/// uses, stopping at `byte_limit` like the stream does. It is an upper bound on the data
/// rows (header, blank lines and quoted line breaks count too), used only as capacity.
/// `Err` when the entry cannot be read: with what is wrong if it is damaged (see [`zip_damage`];
/// its rows must not be judged), otherwise with `None`, and the caller grows as before.
pub(crate) fn count_zip_entry_lines(
    zb: crate::gtfszip::ZipInput<'_>,
    name: &str,
    byte_limit: usize,
) -> Result<usize, Option<String>> {
    let mut archive = crate::gtfszip::open(zb).map_err(|_| None)?;
    let entry = archive.by_name(name).map_err(|_| None)?;
    let compressed_size = entry.compressed_size();
    let mut total = 0u64;
    let mut reader = guard_entry(entry, compressed_size, &mut total);
    let mut buf = vec![0u8; 1 << 20];
    let (mut lines, mut read, mut last) = (0usize, 0usize, b'\n');
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return Err(zip_damage(&e)),
        };
        lines += buf[..n].iter().filter(|&&b| b == b'\n').count();
        last = buf[n - 1];
        read += n;
        if read >= byte_limit {
            break;
        }
    }
    if read > 0 && last != b'\n' {
        lines += 1;
    }
    Ok(lines)
}

/// Shared SDK budget for the files that K2 reopens from the ZIP. A separate
/// per-entry limit still applies, but the total budget prevents four large
/// entries from each consuming the full allowance in one validation run.
pub struct StreamBudget {
    remaining: usize,
    per_entry: usize,
    /// Streamed files whose body was NOT read to the end (byte budget, decompression
    /// guard or read error). lib.rs turns these into a PARTIAL root error so a cut
    /// stream is never reported as a complete validation.
    incomplete: Vec<String>,
    /// Streamed files whose ZIP entry is damaged: (file, what the ZIP reader said).
    damaged: Vec<(String, String)>,
    /// Streamed files with invalid UTF-8 after K1's sample: (file, record number).
    invalid_utf8: Vec<(String, u64)>,
}

impl StreamBudget {
    pub(crate) fn new(bytes: usize) -> Self {
        Self::with_entry_limit(bytes, bytes)
    }
    pub(crate) fn with_entry_limit(total: usize, per_entry: usize) -> Self {
        Self {
            remaining: total,
            per_entry,
            incomplete: Vec::new(),
            damaged: Vec::new(),
            invalid_utf8: Vec::new(),
        }
    }
    pub(crate) fn mark_invalid_utf8(&mut self, file: &str, record: u64) {
        if !self.invalid_utf8.iter().any(|(f, _)| f == file) {
            self.invalid_utf8.push((file.to_string(), record));
        }
    }
    #[allow(clippy::type_complexity)]
    pub(crate) fn into_parts(self) -> (Vec<String>, Vec<(String, u64)>, Vec<(String, String)>) {
        (self.incomplete, self.invalid_utf8, self.damaged)
    }
    /// The body was not read to its end; `damage` is set when the ZIP entry itself is broken.
    pub(crate) fn mark_unread(&mut self, file: &str, damage: Option<&str>) {
        self.mark_incomplete(file);
        if let Some(detail) = damage {
            self.damaged.push((file.to_string(), detail.to_string()));
        }
    }
    pub(crate) fn mark_incomplete(&mut self, file: &str) {
        if !self.is_incomplete(file) {
            self.incomplete.push(file.to_string());
        }
    }
    /// The body was not read to the end, so a missing row does not mean an empty file.
    pub(crate) fn is_incomplete(&self, file: &str) -> bool {
        self.incomplete.iter().any(|f| f == file)
    }
    pub(crate) fn limit(&self) -> usize {
        self.remaining.min(self.per_entry)
    }
    pub(crate) fn consume(&mut self, bytes: usize) {
        self.remaining = self.remaining.saturating_sub(bytes);
    }
    /// Takes over what a file read with a budget of its own (`Self::new`) used and reported;
    /// gives `read` back.
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub(crate) fn absorb<T>(&mut self, own: StreamBudget, read: T) -> T {
        self.consume(own.per_entry - own.remaining);
        self.incomplete.extend(own.incomplete);
        self.damaged.extend(own.damaged);
        self.invalid_utf8.extend(own.invalid_utf8);
        read
    }
}

// ── CompactStopTime: 24B flat per row—does not carry trip_id ───────────────────
// #38: Swiss feed 28M×112B=3.1GB → OOM; 28M×24B=672MB → within budget.
// stop_id → stop_idx (intern); zamanlar saniye (sentinel u32::MAX); f32 dist.
// stop_headsign + flex → StopTimesIndex.stop_headsigns/flex_map (keyed by line).

#[derive(Debug, Clone)]
pub struct CompactStopTime {
    /// Intern index for stop_id (StopTimesIndex.stop_intern[stop_idx]); u32::MAX = empty/missing.
    pub stop_idx: u32,
    /// Arrival time in seconds since midnight; u32::MAX = None.
    pub arrival_secs: u32,
    /// Departure time in seconds since midnight; u32::MAX = None.
    pub departure_secs: u32,
    /// stop_sequence value; u32::MAX = None.
    pub sequence: u32,
    /// shape_dist_traveled as f32; f32::NAN = None. The f64→f32 precision difference is accepted.
    pub dist_f32: f32,
    /// CSV line number (28M rows < u32::MAX; reduced from u64 to u32).
    pub line: u32,
}

impl Default for CompactStopTime {
    fn default() -> Self {
        Self {
            stop_idx: u32::MAX,
            arrival_secs: u32::MAX,
            departure_secs: u32::MAX,
            sequence: u32::MAX,
            dist_f32: f32::NAN,
            line: 0,
        }
    }
}

/// Sentinel for "field PRESENT but could not be parsed"—kept separate from `u32::MAX`
/// ("field ABSENT").
///
/// 🔴 When the two states collapsed into one value, STM_015/016 said "arrival_time missing at
/// first/last stop" 101,621 times in mdb-2727; the field was present, only written as `HH:MM`.
/// On the same rows, `STM_003` already said "HH:MM:SS expected", so the correct rule was speaking
/// and its incorrect neighbor sent the finding through the Spec·Kritik R1 publication gate.
/// When the claim is "value absent", the value's PRESENCE is a precondition of the rule—
/// `Err(_) => None` erased that distinction.
pub const TIME_MALFORMED: u32 = u32::MAX - 1;

impl CompactStopTime {
    /// arrival_time → Option<(hour, minute, second)>; absent OR malformed → None.
    ///
    /// Also returns None for a malformed value because it is unusable at every calculation call site
    /// (speed, duration, ordering). Rules that ASK "is the field empty?" must use `arrival_is_absent()`.
    #[inline]
    pub fn arrival_time(&self) -> Option<(u32, u32, u32)> {
        if self.arrival_secs == u32::MAX || self.arrival_secs == TIME_MALFORMED {
            None
        } else {
            let s = self.arrival_secs;
            Some((s / 3600, (s % 3600) / 60, s % 60))
        }
    }
    /// Is the field ACTUALLY empty? A present-but-malformed value returns `false`.
    #[inline]
    pub fn arrival_is_absent(&self) -> bool {
        self.arrival_secs == u32::MAX
    }
    /// Is the field ACTUALLY empty? A present-but-malformed value returns `false`.
    #[inline]
    pub fn departure_is_absent(&self) -> bool {
        self.departure_secs == u32::MAX
    }
    /// departure_time → Option<(saat, dakika, saniye)>; u32::MAX → None
    #[inline]
    pub fn departure_time(&self) -> Option<(u32, u32, u32)> {
        if self.departure_secs == u32::MAX || self.departure_secs == TIME_MALFORMED {
            None
        } else {
            let s = self.departure_secs;
            Some((s / 3600, (s % 3600) / 60, s % 60))
        }
    }
    /// stop_sequence → Option<u32>; u32::MAX → None
    #[inline]
    pub fn stop_sequence(&self) -> Option<u32> {
        if self.sequence == u32::MAX {
            None
        } else {
            Some(self.sequence)
        }
    }
    /// shape_dist_traveled → Option<f64>; f32::NAN → None
    #[inline]
    pub fn shape_dist_traveled(&self) -> Option<f64> {
        if self.dist_f32.is_nan() {
            None
        } else {
            Some(self.dist_f32 as f64)
        }
    }
    /// line as u64 (notice API'si u64 bekler)
    #[inline]
    pub fn line_u64(&self) -> u64 {
        self.line as u64
    }
}

// #38: CompactStopTime size guard—compilation fails if it exceeds 24B.
const _: () = assert!(std::mem::size_of::<CompactStopTime>() <= 24);

/// Rarely used GTFS-Flex fields of CompactStopTime (boxed—see CompactStopTime.flex).
#[derive(Debug, Clone, Default)]
pub struct StopTimeFlex {
    pub start_pickup_drop_off_window: Option<(u32, u32, u32)>,
    pub end_pickup_drop_off_window: Option<(u32, u32, u32)>,
    /// Window values from feeds using the alternate `dropoff` header spelling; display context only.
    pub context_window_start: Option<(u32, u32, u32)>,
    pub context_window_end: Option<(u32, u32, u32)>,
    pub location_id: Option<SmolStr>,
    pub location_group_id: Option<SmolStr>,
    pub pickup_booking_rule_id: Option<SmolStr>,
    pub drop_off_booking_rule_id: Option<SmolStr>,
    /// For STM_060: `CompactStopTime` is compressed to 24 bytes and therefore does not CARRY the
    /// pickup/drop_off type. Because this box is allocated only for Flex rows, keeping the types here
    /// has ZERO cost for normal feeds (no box is allocated in VBB's 6.1M rows).
    pub pickup_type: Option<u32>,
    pub drop_off_type: Option<u32>,
}

/// Returns a boxed StopTimeFlex if any of the 6 flex values is Some, otherwise None.
// Flex fields are kept separate because each directly corresponds to a StopTimeFlex field;
// a parameter struct would hide this one-to-one mapping.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn build_flex(
    start_window: Option<(u32, u32, u32)>,
    end_window: Option<(u32, u32, u32)>,
    location_id: Option<SmolStr>,
    location_group_id: Option<SmolStr>,
    pickup_booking_rule_id: Option<SmolStr>,
    drop_off_booking_rule_id: Option<SmolStr>,
    // ⚠️ These two do NOT affect whether the box is allocated—the condition is still the 6 flex fields.
    // Otherwise every normal row containing `pickup_type` would allocate a box.
    pickup_type: Option<u32>,
    drop_off_type: Option<u32>,
) -> Option<Box<StopTimeFlex>> {
    if start_window.is_some()
        || end_window.is_some()
        || location_id.is_some()
        || location_group_id.is_some()
        || pickup_booking_rule_id.is_some()
        || drop_off_booking_rule_id.is_some()
    {
        Some(Box::new(StopTimeFlex {
            start_pickup_drop_off_window: start_window,
            end_pickup_drop_off_window: end_window,
            context_window_start: None,
            context_window_end: None,
            location_id,
            location_group_id,
            pickup_booking_rule_id,
            drop_off_booking_rule_id,
            pickup_type,
            drop_off_type,
        }))
    } else {
        None
    }
}

// ── StopTimesIndex: single reference point for K4/K6 ──────────────────────────

#[derive(Debug, Default)]
pub struct StopTimesIndex {
    /// Flat row store—grouped by trip, with each group ordered by stop_sequence.
    /// OOM/perf: NO separate per-trip `Vec`; one contiguous buffer (accessed through accessors).
    pub rows: Vec<CompactStopTime>,
    /// trip_id → [start, end) range within `rows`.
    pub trip_ranges: FxHashMap<SmolStr, (u32, u32)>,
    /// K4: XFL_002—trip IDs appearing in stop_times.
    pub trip_id_set: FxHashSet<SmolStr>,
    /// K4: STP_012 / STM_001/002—stop IDs appearing in stop_times.
    pub stop_id_set: FxHashSet<SmolStr>,
    /// K4: XFL_021—per-trip stop_idx list (ordered/unique u32 intern indices).
    /// Using Vec instead of HashSet removes per-set hash capacity and bucket overhead on large feeds;
    /// membership checks use binary_search.
    pub trip_stop_set: FxHashMap<SmolStr, Vec<u32>>,
    /// K4: TRP_019—trips with continuous pickup/drop-off.
    pub continuous_trips: FxHashSet<SmolStr>,
    /// K2/K6: total row count (for STM_044).
    pub total_rows: usize,
    /// K4: STM_001—first stop_times.txt line number for each trip_id.
    pub trip_first_line: FxHashMap<SmolStr, u64>,
    /// K4: STM_002—first stop_times.txt line number for each stop_id.
    pub stop_first_line: FxHashMap<SmolStr, u64>,
    /// K6: STM_036—trips whose stop_sequence regresses in file order: (trip_id, prev_seq, curr_seq, line).
    pub unsorted_seq_trips: Vec<(SmolStr, u32, u32, u64)>,
    /// K6: STM_036—trips whose rows form more than one run in file order (another trip's row came
    /// between them). Counted over data rows, so blank lines and line breaks inside quoted values,
    /// which move the editor line numbers, do not make a trip look scattered.
    pub scattered_trips: FxHashSet<SmolStr>,
    /// K6/diagnostic: number of trips shifted from 00:xx→24:xx by normalize_service_day.
    pub midnight_wrapped_trips: u32,
    /// K6: STM_028—trips where normalize_service_day added a day that cannot be trusted: the trip
    /// repeats a stop_sequence, so rows of several departures alternate. Their total duration is not
    /// a real one.
    pub doubtful_day_trips: FxHashSet<SmolStr>,
    /// #38: stop_idx → stop_id (intern table). Index = stop_idx value.
    pub stop_intern: Vec<SmolStr>,
    /// #38: stop_id → stop_idx (reverse lookup; for K4 XFL_021).
    pub stop_id_to_idx: FxHashMap<SmolStr, u32>,
    /// #38: CSV line → stop_headsign (moved outside CompactStopTime).
    /// Key = st.line (u32). Independent of sorting/permutation—line is fixed in the CSV.
    pub stop_headsigns: StopHeadsigns,
    /// Header presence is kept separately because an entirely empty optional column
    /// is different from a missing column when translations.field_value is checked.
    pub has_stop_headsign_field: bool,
    /// #38: CSV line → StopTimeFlex (empty in 99% of feeds; moved outside CompactStopTime).
    pub flex_map: FxHashMap<u32, Box<StopTimeFlex>>,
    /// CSV line → boarding/alighting prohibition bits (`NO_PICKUP` | `NO_DROP_OFF`); only rows with
    /// `pickup_type=1` or `drop_off_type=1` enter (rare). `CompactStopTime` does not carry the types
    /// because it is compressed to 24 bytes; FRL_009 reads from here which departure-arrival pair is
    /// actually open to passengers.
    pub boarding_restrictions: FxHashMap<u32, u8>,
}

/// `boarding_restrictions` bit: boarding is not allowed at this stop (`pickup_type=1`).
pub const NO_PICKUP: u8 = 1;
/// `boarding_restrictions` bit: alighting is not allowed at this stop (`drop_off_type=1`).
pub const NO_DROP_OFF: u8 = 2;

fn boarding_restriction_bits(pickup_type: Option<u32>, drop_off_type: Option<u32>) -> u8 {
    (if pickup_type == Some(1) { NO_PICKUP } else { 0 })
        | (if drop_off_type == Some(1) {
            NO_DROP_OFF
        } else {
            0
        })
}

/// Fixed analysis heuristic used to distinguish raw times that wrap around midnight from a small
/// within-day error. This is not a user setting for service-day normalization; it only classifies
/// raw Spec evidence for `STM_048/049`.
const RAW_MIDNIGHT_MIN_BACKSTEP_SECS: u32 = 6 * 3600;

fn raw_midnight_rollover(previous: u32, current: u32) -> bool {
    current < previous && previous.saturating_sub(current) >= RAW_MIDNIGHT_MIN_BACKSTEP_SECS
}

/// User-facing evidence for one raw after-midnight violation.
/// Carrying this instead of a feed-level count preserves which trip/row should be fixed for the
/// High · Spec finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidnightViolation {
    pub trip_id: SmolStr,
    pub stop_id: SmolStr,
    pub line: u64,
    pub field: &'static str,
    pub previous_secs: u32,
    pub observed_secs: u32,
    pub expected_secs: u32,
}

/// STM_048/049: past this gap the next stop is unlikely to be the same trip running past midnight
/// (18:49 followed by 09:04 would be a 14-hour ride), so the finding does not name a corrected time.
const MIDNIGHT_PLAUSIBLE_GAP_SECS: u32 = 4 * 3600;

impl MidnightViolation {
    /// The time to write if the trip runs past midnight, or `None` when that reading is unlikely.
    fn plausible_time(&self) -> Option<String> {
        (self.expected_secs.saturating_sub(self.previous_secs) <= MIDNIGHT_PLAUSIBLE_GAP_SECS)
            .then(|| format_gtfs_time(self.expected_secs))
    }
}

/// Remediation of STM_048/049 when no corrected time is named.
const CHECK_TIMES_REMEDIATION: &str =
    "Check the times of this trip. Only if it really runs past midnight, write the times after midnight as 24:00:00 or later.";

fn format_gtfs_time(secs: u32) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

/// Time text for the row and its neighbors in a malformed-time notice (STM_003/004): empty field
/// is "", and an unparsable value is its raw text kept by `TimeGroups` (otherwise "?").
fn row_time_label(secs: u32, raw: Option<&str>) -> String {
    if secs == u32::MAX {
        String::new()
    } else if secs == TIME_MALFORMED {
        raw.unwrap_or("?").to_string()
    } else {
        format_gtfs_time(secs)
    }
}

/// `filter_map` over `items` on several threads, keeping the order; one by one without threads.
fn filter_map_ordered<T: Sync, U: Send>(items: &[T], f: impl Fn(&T) -> Option<U> + Sync) -> Vec<U> {
    #[cfg(feature = "parallel")]
    {
        use rayon::prelude::*;
        items.par_iter().with_min_len(256).filter_map(&f).collect()
    }
    #[cfg(not(feature = "parallel"))]
    items.iter().filter_map(f).collect()
}

impl StopTimesIndex {
    /// STM_003/004: let the planner see which stop has the malformed time and the times of the previous
    /// and next stops. Neighboring rows are unknown while streaming, so they are found by line number
    /// and added after the ordered index is built.
    /// `raw`: the raw text of malformed times by line (`TimeGroups::raw`), as the stream keeps
    /// no raw text.
    fn add_malformed_time_context(
        &self,
        notices: &mut [Notice],
        raw: &FxHashMap<u64, (Option<SmolStr>, Option<SmolStr>)>,
    ) {
        let label = |row: &CompactStopTime, arrival: bool| {
            let entry = raw.get(&row.line_u64());
            if arrival {
                row_time_label(row.arrival_secs, entry.and_then(|e| e.0.as_deref()))
            } else {
                row_time_label(row.departure_secs, entry.and_then(|e| e.1.as_deref()))
            }
        };
        for n in notices
            .iter_mut()
            .filter(|n| n.rule_id == "STM_003" || n.rule_id == "STM_004")
        {
            let (Some(trip_id), Some(line)) = (n.entity_id.as_deref(), n.line) else {
                continue;
            };
            let Some(rows) = self.sorted_stops(trip_id) else {
                continue;
            };
            let Some(i) = rows.iter().position(|r| r.line_u64() == line) else {
                continue;
            };
            let d = n.details.get_or_insert_with(Default::default);
            let row = &rows[i];
            d.insert("stop_id".to_string(), self.stop_id_of(row).to_string());
            if let Some(seq) = row.stop_sequence() {
                d.insert("stop_sequence".to_string(), seq.to_string());
            }
            d.insert("arrival".to_string(), label(row, true));
            d.insert("departure".to_string(), label(row, false));
            for (side, other) in [("prev", i.checked_sub(1)), ("next", Some(i + 1))] {
                let Some(other) = other.and_then(|j| rows.get(j)) else {
                    continue;
                };
                d.insert(
                    format!("{side}_stop_id"),
                    self.stop_id_of(other).to_string(),
                );
                if let Some(seq) = other.stop_sequence() {
                    d.insert(format!("{side}_stop_sequence"), seq.to_string());
                }
                d.insert(format!("{side}_arrival"), label(other, true));
                d.insert(format!("{side}_departure"), label(other, false));
            }
        }
    }

    /// The row's sequence and times plus the previous and next row (stop, sequence, times), as
    /// written in the feed, so a planner card can show previous / faulty / next. Used by
    /// STM_045 (K6) and STM_048/049 (`add_midnight_context`).
    pub fn add_row_neighbours(
        &self,
        rows: &[CompactStopTime],
        i: usize,
        d: &mut gtfs_core::NoticeDetails,
    ) {
        let Some(row) = rows.get(i) else {
            return;
        };
        let mut put = |prefix: &str, row: &CompactStopTime, with_stop: bool| {
            if with_stop {
                d.insert(format!("{prefix}stop_id"), self.stop_id_of(row).to_string());
            }
            if let Some(seq) = row.stop_sequence() {
                d.insert(format!("{prefix}stop_sequence"), seq.to_string());
            }
            for (key, secs) in [
                ("arrival", row.arrival_secs),
                ("departure", row.departure_secs),
            ] {
                let label = row_time_label(secs, None);
                if !label.is_empty() {
                    d.insert(format!("{prefix}{key}"), label);
                }
            }
        };
        put("", row, false);
        if let Some(prev) = i.checked_sub(1).and_then(|j| rows.get(j)) {
            put("prev_", prev, true);
        }
        if let Some(next) = rows.get(i + 1) {
            put("next_", next, true);
        }
    }

    /// STM_048/049: the faulty row and its neighbours (see `add_row_neighbours`).
    fn add_midnight_context(&self, notices: &mut [Notice]) {
        for n in notices
            .iter_mut()
            .filter(|n| n.rule_id == "STM_048" || n.rule_id == "STM_049")
        {
            let (Some(trip_id), Some(line)) = (n.entity_id.clone(), n.line) else {
                continue;
            };
            let Some(rows) = self.sorted_stops(&trip_id) else {
                continue;
            };
            let Some(i) = rows.iter().position(|r| r.line_u64() == line) else {
                continue;
            };
            self.add_row_neighbours(rows, i, n.details.get_or_insert_with(Default::default));
        }
    }

    /// STM_018/019: identify the stop-time row carrying the invalid continuous-service value
    /// and the next stop, because the setting applies from this row to the next row in stop_sequence.
    /// STM_030: the previous and next stop of the row with the invalid distance and their
    /// cumulative distances, so the card can show the value between its neighbours.
    fn add_invalid_distance_context(&self, notices: &mut [Notice]) {
        for n in notices.iter_mut().filter(|n| n.rule_id == "STM_030") {
            let (Some(trip_id), Some(line)) = (n.entity_id.clone(), n.line) else {
                continue;
            };
            let Some(rows) = self.sorted_stops(&trip_id) else {
                continue;
            };
            let Some(i) = rows.iter().position(|r| r.line_u64() == line) else {
                continue;
            };
            let d = n.details.get_or_insert_with(Default::default);
            for (side, other) in [("prev", i.checked_sub(1)), ("next", Some(i + 1))] {
                let Some(other) = other.and_then(|j| rows.get(j)) else {
                    continue;
                };
                d.insert(
                    format!("{side}_stop_id"),
                    self.stop_id_of(other).to_string(),
                );
                if other.sequence != u32::MAX {
                    d.insert(format!("{side}_stop_sequence"), other.sequence.to_string());
                }
                if other.dist_f32.is_finite() {
                    d.insert(
                        format!("{side}_shape_dist_traveled"),
                        other.dist_f32.to_string(),
                    );
                }
            }
        }
    }

    fn add_continuous_service_context(&self, notices: &mut [Notice]) {
        for n in notices
            .iter_mut()
            .filter(|n| matches!(n.rule_id.as_str(), "STM_018" | "STM_019"))
        {
            let examples: Vec<(String, String, u64)> =
                if let (Some(trip_id), Some(line)) = (n.entity_id.as_deref(), n.line) {
                    vec![(String::new(), trip_id.to_string(), line)]
                } else {
                    let Some(details) = n.details.as_ref() else {
                        continue;
                    };
                    (0..)
                        .map_while(|i| {
                            let trip = details.get(&format!("example_{i}_trip"))?.clone();
                            let line = details
                                .get(&format!("example_{i}_line"))?
                                .parse::<u64>()
                                .ok()?;
                            Some((format!("example_{i}_"), trip, line))
                        })
                        .collect()
                };
            let d = n.details.get_or_insert_with(Default::default);
            for (prefix, trip_id, line) in examples {
                let Some(rows) = self.sorted_stops(&trip_id) else {
                    continue;
                };
                let Some(i) = rows.iter().position(|r| r.line_u64() == line) else {
                    continue;
                };
                let row = &rows[i];
                d.insert(format!("{prefix}stop_id"), self.stop_id_of(row).to_string());
                if row.sequence != u32::MAX {
                    d.insert(format!("{prefix}stop_sequence"), row.sequence.to_string());
                }
                d.insert(
                    format!("{prefix}arrival"),
                    row_time_label(row.arrival_secs, None),
                );
                d.insert(
                    format!("{prefix}departure"),
                    row_time_label(row.departure_secs, None),
                );
                let Some(next) = rows.get(i + 1) else {
                    continue;
                };
                d.insert(
                    format!("{prefix}next_stop_id"),
                    self.stop_id_of(next).to_string(),
                );
                if next.sequence != u32::MAX {
                    d.insert(
                        format!("{prefix}next_stop_sequence"),
                        next.sequence.to_string(),
                    );
                }
                d.insert(
                    format!("{prefix}next_arrival"),
                    row_time_label(next.arrival_secs, None),
                );
                d.insert(
                    format!("{prefix}next_departure"),
                    row_time_label(next.departure_secs, None),
                );
            }
        }
    }

    /// Add the two time fields for each missing-stop row so planners can locate it.
    fn add_missing_stop_time_context(&self, notices: &mut [Notice]) {
        for n in notices.iter_mut().filter(|n| n.rule_id == "STM_006") {
            let (Some(trip_id), Some(line)) = (n.entity_id.as_deref(), n.line) else {
                continue;
            };
            let Some(rows) = self.sorted_stops(trip_id) else {
                continue;
            };
            let Some(i) = rows.iter().position(|r| r.line_u64() == line) else {
                continue;
            };
            let row = &rows[i];
            let d = n.details.get_or_insert_with(Default::default);
            d.insert("arrival", row_time_label(row.arrival_secs, None));
            d.insert("departure", row_time_label(row.departure_secs, None));
            for (side, other) in [("prev", i.checked_sub(1)), ("next", Some(i + 1))] {
                let Some(other) = other.and_then(|j| rows.get(j)) else {
                    continue;
                };
                d.insert(
                    format!("{side}_stop_id"),
                    self.stop_id_of(other).to_string(),
                );
                d.insert(
                    format!("{side}_arrival"),
                    row_time_label(other.arrival_secs, None),
                );
                d.insert(
                    format!("{side}_departure"),
                    row_time_label(other.departure_secs, None),
                );
            }
        }
    }

    /// Ordered (ascending stop_sequence) stop slice per trip. Use THIS instead of `idx.trips.get(...)`.
    pub fn sorted_stops(&self, trip_id: &str) -> Option<&[CompactStopTime]> {
        let &(s, e) = self.trip_ranges.get(trip_id)?;
        Some(&self.rows[s as usize..e as usize])
    }

    /// stop_idx'ten stop_id &str; u32::MAX veya out-of-bounds → ""
    pub fn stop_id_of_idx(&self, idx: u32) -> &str {
        if idx == u32::MAX {
            return "";
        }
        self.stop_intern
            .get(idx as usize)
            .map(|s| s.as_str())
            .unwrap_or("")
    }
    /// Returns CompactStopTime's stop_id as `&str`.
    pub fn stop_id_of(&self, st: &CompactStopTime) -> &str {
        self.stop_id_of_idx(st.stop_idx)
    }
    /// Returns CompactStopTime's stop_id as SmolStr.
    pub fn stop_smolstr_of(&self, st: &CompactStopTime) -> SmolStr {
        if st.stop_idx == u32::MAX {
            SmolStr::default()
        } else {
            self.stop_intern
                .get(st.stop_idx as usize)
                .cloned()
                .unwrap_or_default()
        }
    }
    /// Returns CompactStopTime's stop_headsign (from the CSV-line-keyed side map).
    pub fn stop_headsign_of(&self, st: &CompactStopTime) -> Option<&SmolStr> {
        self.stop_headsigns.get(st.line)
    }
    /// Returns CompactStopTime's flex fields (from the CSV-line-keyed side map).
    pub fn flex_of(&self, st: &CompactStopTime) -> Option<&StopTimeFlex> {
        self.flex_map.get(&st.line).map(|b| b.as_ref())
    }
    /// CompactStopTime's boarding/alighting prohibition bits (`NO_PICKUP` | `NO_DROP_OFF`); 0 = allowed.
    pub fn boarding_restriction_of(&self, st: &CompactStopTime) -> u8 {
        self.boarding_restrictions
            .get(&st.line)
            .copied()
            .unwrap_or(0)
    }

    /// Measures an explicit time wrap in raw stop_times, independent of normalization settings.
    /// Used for a raw GTFS Spec finding; the analytical normalization `start_hour` threshold is not
    /// applied here. Small within-day regressions (such as 08:00 → 07:55) are left to STM_008;
    /// a large backward jump strongly indicates raw 00:xx notation.
    pub fn find_raw_midnight_wraps(&self) -> Vec<MidnightViolation> {
        self.collect_from_trips(|trip_id, s, e, violations| {
            let slice = &self.rows[s as usize..e as usize];
            let mut prev = None;
            for st in slice {
                // `< TIME_MALFORMED`—NOT `!= u32::MAX`: a malformed value is also unusable
                // and would behave like a nonsensical seconds value if used in arithmetic.
                if st.arrival_secs < TIME_MALFORMED {
                    let raw = st.arrival_secs;
                    if let Some(previous) = prev.filter(|p| raw_midnight_rollover(*p, raw)) {
                        violations.push(MidnightViolation {
                            trip_id: trip_id.clone(),
                            stop_id: self.stop_smolstr_of(st),
                            line: st.line_u64(),
                            field: "arrival_time",
                            previous_secs: previous,
                            observed_secs: raw,
                            expected_secs: raw.saturating_add(86_400),
                        });
                    }
                    prev = Some(raw);
                }
            }
        })
    }

    /// Compatibility measurement for the old aggregate API; production emit uses the event list.
    pub fn count_raw_midnight_wrap_trips(&self) -> u32 {
        self.find_raw_midnight_wraps().len() as u32
    }

    /// Measures raw after-midnight transitions from arrival_time → departure_time on the same row.
    /// STM_049 now uses the same GTFS Spec basis as STM_048, so this count is also independent of
    /// `service_day_start_hour`.
    pub fn find_raw_same_row_midnight_departures(&self) -> Vec<MidnightViolation> {
        self.collect_from_trips(|trip_id, s, e, violations| {
            for st in &self.rows[s as usize..e as usize] {
                if st.arrival_secs >= TIME_MALFORMED || st.departure_secs >= TIME_MALFORMED {
                    continue;
                }
                if raw_midnight_rollover(st.arrival_secs, st.departure_secs) {
                    violations.push(MidnightViolation {
                        trip_id: trip_id.clone(),
                        stop_id: self.stop_smolstr_of(st),
                        line: st.line_u64(),
                        field: "departure_time",
                        previous_secs: st.arrival_secs,
                        observed_secs: st.departure_secs,
                        expected_secs: st.departure_secs.saturating_add(86_400),
                    });
                }
            }
        })
    }

    /// Runs `check` on every trip and joins what it pushes in the order of `trip_ranges`.
    fn collect_from_trips(
        &self,
        check: impl Fn(&SmolStr, u32, u32, &mut Vec<MidnightViolation>) + Sync,
    ) -> Vec<MidnightViolation> {
        let trips: Vec<_> = self.trip_ranges.iter().collect();
        filter_map_ordered(&trips, |&(trip_id, &(s, e))| {
            let mut found = Vec::new();
            check(trip_id, s, e, &mut found);
            (!found.is_empty()).then_some(found)
        })
        .into_iter()
        .flatten()
        .collect()
    }

    pub fn count_raw_same_row_midnight_departures(&self) -> u32 {
        self.find_raw_same_row_midnight_departures().len() as u32
    }

    /// Normalizes trips crossing midnight to service-day notation (24:xx, 25:xx…).
    /// `start_hour` (0–6): service-day start hour; `0` disables normalization.
    ///
    /// Walks each trip's ordered stops: a midnight rollover is accepted when a stop's `arrival_time`
    /// is at least `RAW_MIDNIGHT_MIN_BACKSTEP_SECS` before the previous time **and** BELOW
    /// `start_hour*3600` seconds (both as written); apply a `+24sa` offset from that point onward. `departure_time` follows the same offset
    /// but does NOT trigger its own unwrap—so a real same-row `dep < arr` error (STM_007) is not hidden.
    /// Regressions ABOVE the threshold (real errors) are untouched; STM_008 continues to catch them.
    /// Monotonic trips keep offset 0 → rows are not rewritten.
    pub fn normalize_service_day(&mut self, start_hour: u32) {
        if start_hour == 0 {
            return;
        }
        let start_secs = start_hour * 3600;
        let mut wrapped = 0u32;
        let mut doubtful = FxHashSet::default();
        for (trip_id, &(s, e)) in &self.trip_ranges {
            let slice = &mut self.rows[s as usize..e as usize];
            let mut offset: u32 = 0;
            let mut prev: Option<u32> = None;
            for st in slice.iter_mut() {
                if st.arrival_secs < TIME_MALFORMED {
                    let raw = st.arrival_secs;
                    if let Some(p) = prev {
                        // A smaller step back is a wrong time, not a new day: STM_008 reports it.
                        if raw < start_secs && raw_midnight_rollover(p.saturating_sub(offset), raw) {
                            offset += 86400;
                        }
                    }
                    if offset > 0 {
                        st.arrival_secs = raw + offset;
                    }
                    prev = Some(raw + offset);
                }
                if st.departure_secs < TIME_MALFORMED {
                    let raw = st.departure_secs;
                    let v = raw + offset; // follows the offset; does not trigger its own unwrap
                    if offset > 0 {
                        st.departure_secs = v;
                    }
                    prev = Some(v);
                }
            }
            if offset > 0 {
                wrapped += 1;
                // Rows are ordered by stop_sequence, so a repeated one stands next to its twin.
                let repeats_sequence = slice.windows(2).any(|w| {
                    w[0].stop_sequence().is_some() && w[0].stop_sequence() == w[1].stop_sequence()
                });
                if repeats_sequence {
                    doubtful.insert(trip_id.clone());
                }
            }
        }
        self.midnight_wrapped_trips = wrapped;
        self.doubtful_day_trips = doubtful;
    }

    /// Iterate over all trips as (trip_id, ordered stop slice). Use THIS instead of iterating `&idx.trips`.
    pub fn iter_trips(&self) -> impl Iterator<Item = (&SmolStr, &[CompactStopTime])> {
        self.trip_ranges
            .iter()
            .map(move |(tid, &(s, e))| (tid, &self.rows[s as usize..e as usize]))
    }

    /// Iterate over stop slices only. Use THIS instead of `idx.trips.values()`.
    pub fn iter_stops(&self) -> impl Iterator<Item = &[CompactStopTime]> {
        self.trip_ranges
            .values()
            .map(move |&(s, e)| &self.rows[s as usize..e as usize])
    }

    /// Whether trip_id occurs in stop_times (K4).
    pub fn has_trip(&self, trip_id: &str) -> bool {
        self.trip_ranges.contains_key(trip_id)
    }

    /// Number of stops for a trip in stop_times (K6: STM_043).
    pub fn stop_count(&self, trip_id: &str) -> usize {
        self.trip_ranges
            .get(trip_id)
            .map_or(0, |&(s, e)| (e - s) as usize)
    }

    /// #15 diagnosis: log the REAL (live) memory cost of index structures.
    /// NOT high-water (`memory_size`)—the sum of each structure's `len × size_of` + SmolStr heap
    /// (key lengths, >23B = heap). Used to prioritize the K1–K5 memory refactor.
    /// mem_note is a no-op on native (cheap, O(trip+stop), one-time calculation).
    pub fn log_mem_report(&self) {
        const SS: usize = std::mem::size_of::<SmolStr>();
        const CST: usize = std::mem::size_of::<CompactStopTime>();
        const SET_U32: usize = std::mem::size_of::<FxHashSet<u32>>();
        let mb = |b: usize| b as f64 / 1_048_576.0;
        fn heap_bytes<'a>(it: impl Iterator<Item = &'a SmolStr>) -> usize {
            it.filter(|s| s.len() > 23).map(|s| s.len()).sum()
        }

        let n = self.rows.len();
        let nt = self.trip_ranges.len();
        let ns = self.stop_id_set.len();
        let nc = self.continuous_trips.len();
        let nu = self.unsorted_seq_trips.len();
        let ni = self.stop_intern.len(); // intern table size

        let rows_cap = self.rows.capacity();
        let rows_used_mb = mb(n * CST);
        let rows_cap_mb = mb(rows_cap * CST);
        let tr_mb = mb(self.trip_ranges.capacity() * (SS + 8));
        let tid_mb = mb(self.trip_id_set.capacity() * SS);
        let sid_mb = mb(self.stop_id_set.capacity() * SS);
        let tfl_mb = mb(self.trip_first_line.capacity() * (SS + 8));
        let sfl_mb = mb(self.stop_first_line.capacity() * (SS + 8));
        let intern_vec_mb = mb(self.stop_intern.capacity() * SS);
        let intern_map_mb = mb(self.stop_id_to_idx.capacity() * (SS + 4));
        let tss_outer_mb = mb(self.trip_stop_set.capacity() * (SS + SET_U32));
        let tss_inner_entries: usize = self.trip_stop_set.values().map(|s| s.capacity()).sum();
        let tss_inner_mb = mb(tss_inner_entries * 4); // u32 = 4 bytes, no heap
        let useq_mb =
            mb(self.unsorted_seq_trips.capacity()
                * std::mem::size_of::<(SmolStr, u32, u32, u64)>());

        let heap_tid_mb = mb(heap_bytes(self.trip_id_set.iter()));
        let heap_sid_mb = mb(heap_bytes(self.stop_id_set.iter()));
        let heap_intern_mb = mb(heap_bytes(self.stop_intern.iter()));

        crate::timing::mem_note(&format!(
            "stop_times index live size (len x size_of, NOT high-water): \
             rows len {n} used {rows_used_mb:.1} MB / capacity {rows_cap} allocated {rows_cap_mb:.1} MB | trip_ranges {nt} ~{tr_mb:.1} | \
             trip_id_set {nt} cap({}) ~{tid_mb:.1} | stop_id_set {ns} cap({}) ~{sid_mb:.1} | \
             stop_intern {ni} cap({}) ~{intern_vec_mb:.1} + stop_id_to_idx cap({}) ~{intern_map_mb:.1} | \
             trip_stop_set outer ~{tss_outer_mb:.1} inner({tss_inner_entries}) ~{tss_inner_mb:.1} | \
             trip_first_line ~{tfl_mb:.1} | stop_first_line ~{sfl_mb:.1} | \
             continuous {nc} | unsorted_seq {nu} ~{useq_mb:.1} | \
             SmolStr heap: trip ~{heap_tid_mb:.1} stop ~{heap_sid_mb:.1} intern ~{heap_intern_mb:.1} MB"
            , self.trip_id_set.capacity(), self.stop_id_set.capacity(), self.stop_intern.capacity(), self.stop_id_to_idx.capacity()
        ));
    }

    /// Test helper: builds an index from `Vec<StopTimeRecord>`.
    /// In the real pipeline it is populated by K2 streaming.
    pub fn from_records(records: &[StopTimeRecord]) -> Self {
        let mut idx = Self {
            has_stop_headsign_field: records.iter().any(|st| st.stop_headsign.is_some()),
            ..Self::default()
        };
        let mut by_trip: FxHashMap<SmolStr, Vec<CompactStopTime>> = FxHashMap::default();
        let mut runs: FxHashMap<SmolStr, u32> = FxHashMap::default();
        let mut prev_trip: Option<&SmolStr> = None;
        for st in records {
            if st.trip_id.is_empty() {
                continue;
            }
            if prev_trip != Some(&st.trip_id) {
                *runs.entry(st.trip_id.clone()).or_default() += 1;
                prev_trip = Some(&st.trip_id);
            }
            idx.total_rows += 1;
            idx.trip_id_set.insert(st.trip_id.clone());
            idx.trip_first_line
                .entry(st.trip_id.clone())
                .or_insert(st.line);
            // stop intern
            let stop_idx = if st.stop_id.is_empty() {
                u32::MAX
            } else {
                *idx.stop_id_to_idx
                    .entry(st.stop_id.clone())
                    .or_insert_with(|| {
                        let i = idx.stop_intern.len() as u32;
                        idx.stop_intern.push(st.stop_id.clone());
                        i
                    })
            };
            if stop_idx != u32::MAX {
                idx.stop_id_set.insert(st.stop_id.clone());
                idx.stop_first_line
                    .entry(st.stop_id.clone())
                    .or_insert(st.line);
                idx.trip_stop_set
                    .entry(st.trip_id.clone())
                    .or_default()
                    .push(stop_idx);
            }
            // Enum set {0,2,3}: 1 and empty mean "NO continuous boarding" (#170).
            // This set feeds TRP_019; including 1 demanded shape_id from a valid feed,
            // while skipping 2/3 missed real violations.
            if matches!(st.continuous_pickup, Some(0) | Some(2) | Some(3))
                || matches!(st.continuous_drop_off, Some(0) | Some(2) | Some(3))
            {
                idx.continuous_trips.insert(st.trip_id.clone());
            }
            // stop_headsign side map (line-keyed, independent of sorting).
            if let Some(ref hs) = st.stop_headsign {
                idx.stop_headsigns.insert(st.line as u32, hs);
            }
            let restriction = boarding_restriction_bits(st.pickup_type, st.drop_off_type);
            if restriction != 0 {
                idx.boarding_restrictions
                    .insert(st.line as u32, restriction);
            }
            // flex side map—the same as the streaming path (build_index), so location_id/location_group_id
            // also appear in an index built from fixtures.
            if let Some(flex) = build_flex(
                st.start_pickup_drop_off_window,
                st.end_pickup_drop_off_window,
                st.location_id.clone(),
                st.location_group_id.clone(),
                st.pickup_booking_rule_id.clone(),
                st.drop_off_booking_rule_id.clone(),
                st.pickup_type,
                st.drop_off_type,
            ) {
                idx.flex_map.insert(st.line as u32, flex);
            }
            by_trip
                .entry(st.trip_id.clone())
                .or_default()
                .push(CompactStopTime {
                    stop_idx,
                    arrival_secs: st
                        .arrival_time
                        .map(|(h, m, s)| h * 3600 + m * 60 + s)
                        .unwrap_or(u32::MAX),
                    departure_secs: st
                        .departure_time
                        .map(|(h, m, s)| h * 3600 + m * 60 + s)
                        .unwrap_or(u32::MAX),
                    sequence: st.stop_sequence.unwrap_or(u32::MAX),
                    dist_f32: st.shape_dist_traveled.map(|d| d as f32).unwrap_or(f32::NAN),
                    line: st.line as u32,
                });
        }
        // Test helper: per-trip map → flat rows + trip_ranges (small data, performance unimportant).
        for (tid, mut stops) in by_trip {
            stops.sort_by_key(|st| st.sequence);
            let start = idx.rows.len() as u32;
            idx.rows.extend(stops);
            let end = idx.rows.len() as u32;
            idx.trip_ranges.insert(tid, (start, end));
        }
        for stops in idx.trip_stop_set.values_mut() {
            stops.sort_unstable();
            stops.dedup();
        }
        idx.scattered_trips = runs
            .into_iter()
            .filter(|&(_, r)| r > 1)
            .map(|(tid, _)| tid)
            .collect();
        idx
    }
}

// ── StopTimeRecord—only for test fixtures (not used in production) ─
// Tests build data with this struct; StopTimesIndex::from_records() converts it to an index.

#[derive(Debug, Clone, Default)]
pub struct StopTimeRecord {
    pub trip_id: SmolStr,
    pub stop_id: SmolStr,
    pub stop_sequence: Option<u32>,
    pub arrival_time: Option<(u32, u32, u32)>,
    pub departure_time: Option<(u32, u32, u32)>,
    pub stop_headsign: Option<SmolStr>,
    pub pickup_type: Option<u32>,
    pub drop_off_type: Option<u32>,
    pub shape_dist_traveled: Option<f64>,
    pub timepoint: Option<u32>,
    pub continuous_pickup: Option<u32>,
    pub continuous_drop_off: Option<u32>,
    // GTFS Flex fields.
    pub start_pickup_drop_off_window: Option<(u32, u32, u32)>,
    pub end_pickup_drop_off_window: Option<(u32, u32, u32)>,
    pub location_id: Option<SmolStr>,
    pub location_group_id: Option<SmolStr>,
    pub pickup_booking_rule_id: Option<SmolStr>,
    pub drop_off_booking_rule_id: Option<SmolStr>,
    pub line: u64,
}

// ── Column index structure—computed once from the header ─────────────────────

struct Cols {
    trip_id: Option<usize>,
    stop_id: Option<usize>,
    arrival_time: Option<usize>,
    departure_time: Option<usize>,
    stop_headsign: Option<usize>,
    pickup_type: Option<usize>,
    drop_off_type: Option<usize>,
    shape_dist_traveled: Option<usize>,
    timepoint: Option<usize>,
    continuous_pickup: Option<usize>,
    continuous_drop_off: Option<usize>,
    stop_sequence: Option<usize>,
    // Flex
    start_pickup_drop_off_window: Option<usize>,
    end_pickup_drop_off_window: Option<usize>,
    context_window_start: Option<usize>,
    context_window_end: Option<usize>,
    location_id: Option<usize>,
    location_group_id: Option<usize>,
    pickup_booking_rule_id: Option<usize>,
    drop_off_booking_rule_id: Option<usize>,
}

impl Cols {
    fn from_headers(headers: &[String]) -> Self {
        let pos = |name: &str| headers.iter().position(|h| h == name);
        Self {
            trip_id: pos("trip_id"),
            stop_id: pos("stop_id"),
            arrival_time: pos("arrival_time"),
            departure_time: pos("departure_time"),
            stop_headsign: pos("stop_headsign"),
            pickup_type: pos("pickup_type"),
            drop_off_type: pos("drop_off_type"),
            shape_dist_traveled: pos("shape_dist_traveled"),
            timepoint: pos("timepoint"),
            continuous_pickup: pos("continuous_pickup"),
            continuous_drop_off: pos("continuous_drop_off"),
            stop_sequence: pos("stop_sequence"),
            start_pickup_drop_off_window: pos("start_pickup_drop_off_window"),
            end_pickup_drop_off_window: pos("end_pickup_drop_off_window"),
            context_window_start: pos("start_pickup_dropoff_window"),
            context_window_end: pos("end_pickup_dropoff_window"),
            location_id: pos("location_id"),
            location_group_id: pos("location_group_id"),
            pickup_booking_rule_id: pos("pickup_booking_rule_id"),
            drop_off_booking_rule_id: pos("drop_off_booking_rule_id"),
        }
    }
}

// ── Parser helpers (without RowMap) ──────────────────────────────────────────

/// Produces EXACTLY the same result as `str::parse::<u32>()`: one optional '+' prefix,
/// followed by ≥1 ASCII digit; '-'/whitespace/non-ASCII/empty → None; overflow → None.
/// (The parse_tests module verifies this against str::parse with brute force + fuzzing.) Removes
/// generic FromStr dispatch + Result construction cost from the hot path.
#[inline]
fn parse_u32_ascii(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    let digits = if b.first() == Some(&b'+') { &b[1..] } else { b };
    if digits.is_empty() {
        return None;
    }
    let mut acc: u32 = 0;
    for &c in digits {
        if !c.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add((c - b'0') as u32)?;
    }
    Some(acc)
}

fn parse_u32_raw(raw: &str, field: &str) -> Result<Option<u32>, ParseError> {
    if raw.is_empty() {
        return Ok(None);
    }
    match parse_u32_ascii(raw) {
        Some(n) => Ok(Some(n)),
        None => Err(ParseError::gated(format!("expected u32 for '{field}', got: {raw}"))),
    }
}

fn parse_f64_raw(raw: &str, field: &str) -> Result<Option<f64>, ParseError> {
    if raw.is_empty() {
        return Ok(None);
    }
    raw.parse::<f64>()
        .map(Some)
        .map_err(|_| ParseError::gated(format!("expected f64 for '{field}', got: {raw}")))
}

fn parse_gtfs_time_raw(raw: &str, field: &str) -> Result<Option<(u32, u32, u32)>, ParseError> {
    if raw.is_empty() {
        return Ok(None);
    }
    let bad = || ParseError::gated(format!("expected HH:MM:SS for '{field}', got: {raw}"));
    let width_bad = || {
        ParseError::plain(format!(
            "expected [H]H:MM:SS for '{field}' (two-digit minutes/seconds), got: {raw}"
        ))
    };
    // ⚠️ LEXICAL WIDTH—same decision as `common::gtfs_time_widths_ok` (issue #82).
    // If the paths diverge, the same feed produces different results in streaming and full modes.
    // Use a single-pass byte scan instead of `split().collect()`: this function runs on every
    // arrival/departure field, avoiding tens of millions of temporary Vec allocations on large feeds.
    let bytes = raw.as_bytes();
    let mut section = 0u8;
    let mut section_digits = 0u8;
    let mut hour_digits = 0u32;
    let mut hour = 0u32;
    let mut hour_overflow = false;
    let mut minute = 0u32;
    let mut second = 0u32;

    for &byte in bytes {
        if byte == b':' {
            if section == 0 {
                if hour_digits == 0 {
                    return Err(width_bad());
                }
                section = 1;
                section_digits = 0;
            } else if section == 1 {
                if section_digits != 2 {
                    return Err(width_bad());
                }
                section = 2;
                section_digits = 0;
            } else {
                return Err(width_bad());
            }
            continue;
        }
        if !byte.is_ascii_digit() {
            return Err(width_bad());
        }

        let digit = (byte - b'0') as u32;
        section_digits = section_digits.saturating_add(1);
        match section {
            0 => {
                hour_digits = hour_digits.saturating_add(1);
                if let Some(next) = hour.checked_mul(10).and_then(|n| n.checked_add(digit)) {
                    hour = next;
                } else {
                    hour_overflow = true;
                }
            }
            // More than two digits are rejected by width, whatever the value wraps to.
            1 => minute = minute.wrapping_mul(10).wrapping_add(digit),
            2 => second = second.wrapping_mul(10).wrapping_add(digit),
            _ => unreachable!(),
        }
    }

    if section != 2 || section_digits != 2 {
        return Err(width_bad());
    }
    if hour_overflow {
        return Err(bad());
    }
    if minute > 59 || second > 59 {
        return Err(ParseError::plain(format!("'{field}' minute/second out of range: {raw}")));
    }
    Ok(Some((hour, minute, second)))
}

#[cfg(test)]
mod parse_tests {
    use super::{parse_gtfs_time_raw, parse_u32_ascii};

    // str::parse reference HH:MM:SS—the OLD logic of the function we changed.
    fn ref_time(raw: &str) -> Result<Option<(u32, u32, u32)>, ()> {
        if raw.is_empty() {
            return Ok(None);
        }
        // issue #82: the reference also checks LEXICAL width—the test's job is for the fast parser
        // to make the same decision as the reference, not for both to preserve the OLD (loose) logic.
        let parts: Vec<&str> = raw.split(':').collect();
        if !crate::k2::common::gtfs_time_widths_ok(&parts) {
            return Err(());
        }
        let mut it = raw.splitn(3, ':');
        let h = it.next().ok_or(())?.parse::<u32>().map_err(|_| ())?;
        let m = it.next().ok_or(())?.parse::<u32>().map_err(|_| ())?;
        let s = it.next().ok_or(())?.parse::<u32>().map_err(|_| ())?;
        if m > 59 || s > 59 {
            return Err(());
        }
        Ok(Some((h, m, s)))
    }

    #[test]
    fn u32_ascii_matches_std_bruteforce() {
        for n in (0u32..=100_000).chain([100_001, 999_999, 1_000_000, 4_294_967_294, 4_294_967_295])
        {
            let s = n.to_string();
            assert_eq!(parse_u32_ascii(&s), s.parse::<u32>().ok(), "düz {s}");
            let plus = format!("+{s}");
            assert_eq!(
                parse_u32_ascii(&plus),
                plus.parse::<u32>().ok(),
                "+önek {plus}"
            );
        }
    }

    #[test]
    fn u32_ascii_matches_std_edge_cases() {
        for s in [
            "",
            "+",
            "-",
            "-5",
            "+5",
            "0",
            "00",
            "007",
            "+007",
            " 5",
            "5 ",
            "5a",
            "a5",
            "4294967295",
            "4294967296",
            "42949672960",
            "99999999999999",
            "+0",
            "++5",
            "1.5",
            "0x10",
            "१२",
            "८",
            "  ",
            "\t5",
            "+\u{0661}",
        ] {
            assert_eq!(parse_u32_ascii(s), s.parse::<u32>().ok(), "edge {s:?}");
        }
    }

    #[test]
    fn u32_ascii_matches_std_fuzz() {
        let alphabet = b"0123456789+-  aZ\t.x";
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 33) as usize
        };
        for _ in 0..50_000 {
            let len = next() % 13;
            let bytes: Vec<u8> = (0..len)
                .map(|_| alphabet[next() % alphabet.len()])
                .collect();
            let s = String::from_utf8_lossy(&bytes).into_owned();
            assert_eq!(parse_u32_ascii(&s), s.parse::<u32>().ok(), "fuzz {s:?}");
        }
    }

    #[test]
    fn gtfs_time_matches_reference() {
        let cases = [
            "",
            "08:30:45",
            "0:0:0",
            "25:00:00",
            "24:00:00",
            "12:60:00",
            "12:00:60",
            "1:2:3",
            "12:3:45",
            "+8:30:45",
            "8:+30:45",
            "ab:cd:ef",
            "12:30",
            "12:30:45:6",
            "12::45",
            ":30:45",
            "100:00:00",
            "12:30:45 ",
            " 12:30:45",
            "0x:30:45",
            "१२:३०:४५",
        ];
        for c in cases {
            assert_eq!(
                parse_gtfs_time_raw(c, "f").map_err(|_| ()),
                ref_time(c),
                "time {c:?}"
            );
        }
    }
}

// ── SmolStr interning: reduces Arc allocations for strings >22 bytes ─────────

/// ≤22 bytes → inline SmolStr (no heap alloc). >22 bytes → Arc alloc on first occurrence,
/// sonraki hit'lerde Arc::clone (~2ns). Cache miss: O(N_unique), hit: O(1) no-alloc.
#[inline]
fn intern_smolstr(raw: &str, cache: &mut FxHashMap<String, SmolStr>) -> SmolStr {
    if raw.len() <= 22 {
        SmolStr::new(raw)
    } else if let Some(cached) = cache.get(raw) {
        cached.clone()
    } else {
        let s = SmolStr::new(raw);
        cache.insert(raw.to_string(), s.clone());
        s
    }
}

// ── Main validator ───────────────────────────────────────────────────────────

// ── Streaming CSV reader: one reused buffer, NO new Vec per row ──────────────
//
// OOM fix Plan A: K1 does not expand stop_times into Vec<Vec<SmolStr>>; it supplies raw text
// in `raw_text`. This function processes the raw text row by row, reusing one `out` buffer—
// memory is one current row instead of 714 MB at once for 2.48M rows.
//
// RFC 4180 compatible (same semantics as tokenize_csv). Returns `false` at EOF.
/// Per-record CSV findings reported by streaming readers (issue #84).
///
/// Two DISTINCT facts, NOT one channel: `rfc` is an escaping violation (`ARC_033`, data intact),
/// while `unclosed` is a tokenization error (`ARC_013`, the rest of the file may be swallowed).
#[derive(Default)]
pub(super) struct CsvScanState {
    pub rfc: Option<(&'static str, String, usize)>,
    /// EOF was reached INSIDE quotes—the record never closed.
    pub unclosed: bool,
    /// File line on which the last record starts (first line of the file = 1). Blank lines and
    /// line breaks inside quotes count, so it is the line an editor shows.
    pub line: u64,
    lines_read: u64,
}

/// `rfc`: the FIRST RFC 4180 violation seen in this record (type + short example) is stored here—
/// `ARC_033`. The caller accumulates it under `st.line`.
///
/// 🔴 Why here instead of K1: K1 never opens the BODY of the four streamed files
/// (`is_zip_stream`); the branch leading to K1's body scanner was measured DEAD on 2026-08-07.
/// The violation can be seen only where the bytes are actually read.
pub(super) fn next_csv_record<'a>(
    text: &'a str,
    pos: &mut usize,
    out: &mut Vec<Cow<'a, str>>,
    st: &mut CsvScanState,
) -> bool {
    let bytes = text.as_bytes();
    let n = bytes.len();
    if *pos >= n {
        return false;
    }
    out.clear();
    st.line = st.lines_read + 1;
    st.lines_read += 1;
    loop {
        if bytes[*pos] == b'"' {
            // OOM fix Plan E: quoted fields are RARE (almost absent in stop_times)—owned String.
            // Unquoted fields (the main path) are BORROWED from raw text as &str (NO alloc).
            let field_start = *pos;
            *pos += 1;
            let mut buf = String::new();
            let mut closed_quote = false;
            while *pos < n {
                let b = bytes[*pos];
                if b == b'"' {
                    *pos += 1;
                    if *pos < n && bytes[*pos] == b'"' {
                        buf.push('"');
                        *pos += 1;
                    } else {
                        closed_quote = true;
                        break;
                    }
                } else if b < 0x80 {
                    st.lines_read += u64::from(b == b'\n');
                    buf.push(b as char);
                    *pos += 1;
                } else {
                    let ch = text[*pos..].chars().next().unwrap();
                    buf.push(ch);
                    *pos += ch.len_utf8();
                }
            }
            // RFC 4180: a delimiter must follow a closing quote.
            // Example = the cell AS WRITTEN (quotes included) up to the next delimiter; `buf`
            // stops at the stray quote and hides it. Only the example is read further; `*pos`
            // and the parsed value keep their old behavior.
            if *pos < n && !matches!(bytes[*pos], b',' | b'\n' | b'\r') && st.rfc.is_none() {
                let end = bytes[*pos..]
                    .iter()
                    .position(|b| matches!(b, b',' | b'\n' | b'\r'))
                    .map_or(n, |i| *pos + i);
                st.rfc = Some((
                    RFC4180_AFTER_CLOSE,
                    text[field_start..end].chars().take(ARC033_VALUE_CHARS + 1).collect(),
                    out.len(),
                ));
            }
            // issue #84: if EOF is reached before a quote closes, the record is INCOMPLETE. The old code
            // silently pushed what it had here ("best-effort"), and the rest of the file disappeared unseen.
            if *pos >= n && !closed_quote {
                st.unclosed = true;
            }
            // Unclosed quote: best-effort (required-file CSV is handled tolerantly at the K1 header stage
            // and here in the body; the row is not dropped).
            out.push(Cow::Owned(buf));
        } else {
            let start = *pos;
            let mut bare_quote = false;
            while *pos < n {
                let b = bytes[*pos];
                if b == b',' || b == b'\n' || b == b'\r' {
                    break;
                }
                bare_quote |= b == b'"';
                *pos += 1;
            }
            if bare_quote && st.rfc.is_none() {
                st.rfc = Some((
                    RFC4180_BARE_QUOTE,
                    text[start..*pos].chars().take(ARC033_VALUE_CHARS + 1).collect(),
                    out.len(),
                ));
            }
            out.push(Cow::Borrowed(&text[start..*pos]));
        }

        if *pos >= n {
            break;
        }
        match bytes[*pos] {
            b',' => {
                *pos += 1;
                if *pos >= n {
                    out.push(Cow::Borrowed(""));
                    break;
                }
                continue;
            }
            b'\r' => {
                *pos += 1;
                if *pos < n && bytes[*pos] == b'\n' {
                    *pos += 1;
                }
                break;
            }
            b'\n' => {
                *pos += 1;
                break;
            }
            _ => break,
        }
    }
    true
}

/// STM_003/004 are reported once per trip and rule, at the trip's first malformed row; the
/// notice carries the number of malformed rows in `details.instance_count`, which the score
/// reads, so scores and `blocks` (scoped by trip) are the same as with one notice per row.
/// mdb-3401 had 296,343 such row notices. A group is one run of rows of the trip in the file;
/// a trip whose rows are scattered over the file gets one notice per run.
///
/// While the file is read a group is a small record; its notice (about ten times larger) is
/// built in `finish`, and not at all when the whole file is summarized: building them as the
/// rows were read held 190 MB on mdb-2727 (116,387 trips × 2 rules).
#[derive(Default)]
struct TimeGroups {
    /// Per rule (arrival, departure): the open group, as an index in `groups`.
    open: [Option<usize>; 2],
    /// Groups in file order.
    groups: Vec<TimeGroup>,
    /// Raw text of the first two malformed rows of every group, by line: the card shows the
    /// row after the first one too, and its time cannot be parsed.
    raw: FxHashMap<u64, (Option<SmolStr>, Option<SmolStr>)>,
    /// Rows whose times were read, and per rule the malformed ones: when they are equal the
    /// whole file is written that way (`finish`).
    rows: u64,
    bad: [u64; 2],
    /// The trip of the first row, whether every row so far is of that run, and per rule the
    /// group opened in it: `merge` joins it to the group that is open before the cut.
    first_trip: Option<SmolStr>,
    first_run: bool,
    lead: [Option<usize>; 2],
}

/// One group: its first malformed row and the number of malformed rows.
struct TimeGroup {
    trip: SmolStr,
    line: u64,
    /// Line of the second malformed row; 0 when there is none.
    second: u64,
    raw: SmolStr,
    rows: u32,
    which: u8,
}

/// STM_003/004 when the field is malformed on EVERY row of the file (mdb-2727: all 465,548 times
/// written `HH:MM`): one finding for the file instead of one per trip. Every trip is then broken,
/// so its feed-wide scope holds back exactly what the per-trip findings held back.
struct WholeFileTimes {
    which: usize,
    rows: u64,
    trips: usize,
    /// The first trip groups, in file order; they become the summary's examples.
    examples: Vec<Notice>,
    whitespace_derived: bool,
}

/// Examples a whole-file STM_003/004 summary keeps.
const WHOLE_FILE_EXAMPLES: usize = 10;

/// True when ARC_018, ARC_021, ARC_030, DQ_016, ARC_032 and ARC_037 have nothing to say about
/// the row: some value is not empty, and all are printable ASCII without `<` or `&` and without a
/// space at either end. One pass instead of six; a row that fails goes through the checks.
fn is_plain_row(row: &[Cow<'_, str>]) -> bool {
    let mut any = false;
    for value in row {
        let bytes = value.as_bytes();
        let (Some(first), Some(last)) = (bytes.first(), bytes.last()) else {
            continue;
        };
        any = true;
        // No early exit inside a value: the plain loop is vectorized.
        let clean = bytes.iter().fold(true, |ok, &b| {
            ok & (b' '..=b'~').contains(&b) & (b != b'<') & (b != b'&')
        });
        if !clean || *first == b' ' || *last == b' ' {
            return false;
        }
    }
    any
}

impl TimeGroups {
    /// Every row: a row of another trip ends the open groups, so a group is one run of rows
    /// in the file and does not depend on where the file is cut for parallel reading.
    fn row(&mut self, trip: &SmolStr) {
        self.rows += 1;
        match &self.first_trip {
            None => {
                self.first_trip = Some(trip.clone());
                self.first_run = true;
            }
            Some(first) => self.first_run = self.first_run && first == trip,
        }
        for open in &mut self.open {
            if open.is_some_and(|i| self.groups[i].trip != *trip) {
                *open = None;
            }
        }
    }

    /// A malformed row of rule `which` (0 arrival, 1 departure).
    fn add(&mut self, which: usize, trip: &SmolStr, line: u64, raw: &str) {
        self.bad[which] += 1;
        let rows = match self.open[which] {
            Some(i) if self.groups[i].trip == *trip => {
                self.groups[i].rows += 1;
                if self.groups[i].rows == 2 {
                    self.groups[i].second = line;
                }
                self.groups[i].rows
            }
            _ => {
                self.open[which] = Some(self.groups.len());
                if self.first_run {
                    self.lead[which] = self.open[which];
                }
                self.groups.push(TimeGroup {
                    trip: trip.clone(),
                    line,
                    second: 0,
                    raw: SmolStr::new(raw),
                    rows: 1,
                    which: which as u8,
                });
                1
            }
        };
        if rows <= 2 {
            let entry = self.raw.entry(line).or_default();
            let slot = if which == 0 { &mut entry.0 } else { &mut entry.1 };
            *slot = Some(SmolStr::new(raw));
        }
    }

    /// Appends the groups of `other`, which comes LATER in the file. The cut can be inside a trip:
    /// a skipped row (a repeated header, a row of blanks) looks like a trip change to the
    /// splitter. A group open at the cut then goes on in `other` and stays one group.
    #[cfg(feature = "parallel")]
    fn merge(&mut self, mut other: TimeGroups) {
        if other.rows == 0 {
            return;
        }
        let base = self.groups.len();
        let mut joined = [None; 2];
        for which in 0..2 {
            let open = self.open[which]
                .filter(|&i| other.first_trip.as_ref() == Some(&self.groups[i].trip));
            if let (Some(i), Some(lead)) = (open, other.lead[which]) {
                let (line, second) = (other.groups[lead].line, other.groups[lead].second);
                let group = &mut self.groups[i];
                // `raw` keeps the first two rows of a group only.
                if group.rows == 1 {
                    group.second = line;
                } else {
                    other.drop_raw(line, which);
                }
                other.drop_raw(second, which);
                group.rows += other.groups[lead].rows;
                joined[which] = Some(lead);
            }
            // Still open at the end of `other`: its own open group, or this one when all of
            // `other` is the same run.
            self.open[which] = match other.open[which] {
                Some(o) if joined[which] != Some(o) => Some(o),
                _ => None,
            }
            .map(|o| base + o)
            .or(open.filter(|_| other.first_run));
        }
        let removed_before = |i: usize| joined.iter().flatten().filter(|&&j| base + j < i).count();
        for open in self.open.iter_mut().flatten().filter(|i| **i >= base) {
            *open -= removed_before(*open);
        }
        let mut at = 0;
        other.groups.retain(|_| {
            at += 1;
            !joined.contains(&Some(at - 1))
        });
        self.groups.append(&mut other.groups);
        self.raw.extend(other.raw);
        self.rows += other.rows;
        self.bad[0] += other.bad[0];
        self.bad[1] += other.bad[1];
    }

    /// Forgets the raw text of one rule's malformed row (line 0: there is none).
    #[cfg(feature = "parallel")]
    fn drop_raw(&mut self, line: u64, which: usize) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.raw.entry(line) {
            let (arrival, departure) = entry.get_mut();
            *(if which == 0 { &mut *arrival } else { &mut *departure }) = None;
            if arrival.is_none() && departure.is_none() {
                entry.remove();
            }
        }
    }

    /// Builds the notices: one per group, or, for a field malformed on every row with more
    /// than one group (a single trip keeps its finding), the file summary's examples only.
    fn finish(&mut self, counter: &mut u32, file: &str, notices: &mut Vec<Notice>) -> Vec<WholeFileTimes> {
        self.open = [None; 2];
        let groups = std::mem::take(&mut self.groups);
        let mut out = Vec::new();
        for which in 0..2 {
            let mine = || groups.iter().filter(|g| g.which as usize == which);
            let rows = self.bad[which];
            let whole = rows > 0 && rows == self.rows && mine().nth(1).is_some();
            let mut build = |g: &TimeGroup| time_group_notice(counter, file, g);
            if whole {
                let trips = mine().map(|g| g.trip.as_str()).collect::<FxHashSet<_>>().len();
                let examples: Vec<Notice> = mine().take(WHOLE_FILE_EXAMPLES).map(&mut build).collect();
                let whitespace_derived = examples.iter().all(|n| n.whitespace_derived);
                out.push(WholeFileTimes { which, rows, trips, examples, whitespace_derived });
            } else {
                notices.extend(mine().map(&mut build));
            }
        }
        out
    }
}

/// The STM_003/004 notice of a group, as it was built when the row was read.
fn time_group_notice(counter: &mut u32, file: &str, group: &TimeGroup) -> Notice {
    let (rule, field, remediation) = if group.which == 0 {
        ("STM_003", "arrival_time", "Enter arrival_time in HH:MM:SS format.")
    } else {
        ("STM_004", "departure_time", "Enter departure_time in HH:MM:SS format.")
    };
    let err = parse_gtfs_time_raw(&group.raw, field).expect_err("a group starts at a malformed time");
    let mut notice = make_k2_notice(
        counter,
        rule,
        EntityType::Trip,
        (!group.trip.is_empty()).then(|| group.trip.to_string()),
        None,
        file,
        Some(group.line),
        Some(field),
        Some(group.raw.to_string()),
        Some("HH:MM:SS".to_string()),
        err,
        remediation,
    );
    if group.rows > 1 {
        notice.details.get_or_insert_with(Default::default).insert("instance_count", group.rows.to_string());
    }
    notice
}

impl WholeFileTimes {
    /// The file finding: the first example's row, then every example's row details as
    /// `example_<i>_*` (the planner card opens them into rows).
    fn into_notice(self) -> Notice {
        let WholeFileTimes { which, rows, trips, examples, whitespace_derived } = self;
        let field = ["arrival_time", "departure_time"][which];
        let mut details = std::collections::BTreeMap::new();
        details.insert("affected_rows".to_string(), rows.to_string());
        details.insert("instance_count".to_string(), rows.to_string());
        details.insert("trip_count".to_string(), trips.to_string());
        for (i, example) in examples.iter().enumerate() {
            let at = |key: &str| format!("example_{i}_{key}");
            details.insert(at("trip"), example.entity_id.clone().unwrap_or_default());
            if let Some(line) = example.line {
                details.insert(at("line"), line.to_string());
            }
            if let Some(observed) = &example.observed_value {
                details.insert(at("observed"), observed.clone());
            }
            if let Some(d) = &example.details {
                for (key, value) in d.iter() {
                    if key != "instance_count" {
                        details.insert(at(key), value.to_string());
                    }
                }
            }
        }
        let mut notice = examples.into_iter().next().expect("a summary has examples");
        let observed = notice.observed_value.clone().unwrap_or_default();
        let trip = notice.entity_id.take().unwrap_or_default();
        notice.entity_type = EntityType::Feed;
        notice.scope_key = None;
        notice.message = format!(
            "{field} is not in HH:MM:SS format on any of the {rows} rows of stop_times.txt ({trips} trips), e.g. '{observed}' on trip '{trip}'."
        );
        notice.details = Some(details.into());
        notice.whitespace_derived = whitespace_derived;
        notice
    }
}

// ── Per-trip collection: ALL trip_id-keyed state in one struct (reduces hashmap churn) ──
// #38: seen_seq (FxHashSet<u32>) and stop_set (FxHashSet<SmolStr>) removed:
//   seen_seq → moved to STM_032 post-finalize (adjacent equal seq in sorted rows = duplicate)
//   stop_set<SmolStr> → stop_idx_set<u32> (intern indeksler, ~560MB tasarruf)
//   first_line: u64 → u32 (CSV line number 28M < u32::MAX, safe)
//   last_seq: Option<u32> → u32 sentinel (u32::MAX = None, 4B tasarruf)
#[derive(Default, Clone, Copy)]
struct TripAgg {
    idx: u32,
    first_line: u32,
    last_seq: u32,  // u32::MAX = None; STM_036 ordering tracking
    last_stop: u32, // u32::MAX = None; last_seq stop in stop_intern
    unsorted_fired: bool,
    continuous: bool,
    // stop_idx_set KALDIRILDI (#38 peak-2): 3M trip × ~80B heap → ~240 MB ekstra peak.
    // trip_stop_set is built from sorted rows AFTER finalization (no semantic difference).
}
impl TripAgg {
    fn new(first_line: u64, idx: u32) -> Self {
        Self {
            idx,
            first_line: first_line as u32,
            last_seq: u32::MAX,
            ..Default::default()
        }
    }
}

// ── ZIP pre-count: measures stop_times row count exactly (2-pass) ────────────
// Pass-1: count '\n' (including header) → data rows = n - 1.
// Goal: reserve_exact for all_rows + row_trip → zero reallocations, zero spare capacity.
// CPU bedeli: Swiss 2170 MB → ~10-20 s ekstra decompression. Memory deterministik.
// ── ZipCsvReader: ZIP entry'den incremental RFC 4180 CSV parse ───────────────
// #38: Large files (stop_times, trips, calendar_dates) are read row by row from the K2 ZIP.
// trips and calendar_dates use the same struct too (pub(crate)).
pub(crate) struct ZipCsvReader<R: Read> {
    inner: R,
    /// 64 KB read window. Kept directly instead of using `BufReader`: previously every byte was read
    /// with `BufReader::read(&mut [0u8; 1])`—about 402 million `read` calls for 402 MB of stop_times.txt.
    /// Now each byte only advances an index, and actual reads happen every 64 KB.
    pub(super) buf: Box<[u8]>,
    pos: usize,
    filled: usize,
    pending: Option<u8>,
    /// FIRST RFC 4180 violation seen in this record (`ARC_033`). The caller takes it with `take()` and
    /// adds the line number itself. THIS IS THE PRODUCTION PATH: all four streamed files pass their
    /// bodies through this reader.
    pub(crate) rfc: Option<(&'static str, String, usize)>,
    /// Length of the current field when its ARC_033 violation was seen; the rest of the cell is
    /// appended to the example when the field ends, so the example shows the WHOLE cell.
    rfc_tail_from: Option<usize>,
    /// issue #84: EOF was reached INSIDE quotes → the record never closed (`ARC_013`).
    pub(crate) unclosed: bool,
    max_bytes: Option<usize>,
    bytes_read: usize,
    max_data_rows: Option<usize>,
    records_seen: usize,
    truncated: bool,
    /// Body ended early because of the BYTE budget or a read/decompression error
    /// (not the SDK row budget, which ARC_022 already reports).
    incomplete: bool,
    /// Why the ZIP entry is damaged, if that ended the body; see [`zip_damage`].
    damage: Option<String>,
    /// File line (header = 1) of the first record with invalid UTF-8.
    first_invalid_utf8: Option<u64>,
    /// File line on which the last record starts; see `CsvScanState::line`.
    line: u64,
    pub(super) lines_read: u64,
    /// False for a piece of the body: its first record is not the header.
    at_file_start: bool,
}

impl<R: Read> ZipCsvReader<R> {
    pub(crate) fn new(r: R) -> Self {
        Self {
            inner: r,
            buf: vec![0u8; 65536].into_boxed_slice(),
            pos: 0,
            filled: 0,
            pending: None,
            rfc: None,
            rfc_tail_from: None,
            unclosed: false,
            max_bytes: None,
            bytes_read: 0,
            max_data_rows: None,
            records_seen: 0,
            truncated: false,
            incomplete: false,
            damage: None,
            first_invalid_utf8: None,
            line: 0,
            lines_read: 0,
            at_file_start: true,
        }
    }

    /// Entry and data-row budget for K2 paths where the SDK opens the ZIP a second time.
    /// The native test/fallback path preserves unlimited behavior with `new`.
    pub(crate) fn with_limits(r: R, max_bytes: usize, max_data_rows: Option<usize>) -> Self {
        let mut reader = Self::new(r);
        reader.max_bytes = Some(max_bytes);
        reader.max_data_rows = max_data_rows;
        reader
    }

    /// For a reader that gets a piece of the body after the header row: its first record is a data
    /// row, so a byte order mark there is data and the header counts as read in the row budget.
    #[cfg(feature = "parallel")]
    pub(crate) fn after_header(mut self) -> Self {
        self.at_file_start = false;
        self.records_seen = 1;
        self
    }

    /// Line on which the last record starts, counted from the first byte given to this reader.
    pub(crate) fn line(&self) -> u64 {
        self.line
    }

    pub(crate) fn truncated(&self) -> bool {
        self.truncated
    }
    pub(crate) fn incomplete(&self) -> bool {
        self.incomplete
    }
    pub(crate) fn damage(&self) -> Option<&str> {
        self.damage.as_deref()
    }
    pub(crate) fn bytes_read(&self) -> usize {
        self.bytes_read
    }

    #[inline(always)]
    fn next_byte(&mut self) -> Option<u8> {
        if let Some(b) = self.pending.take() {
            return Some(b);
        }
        if self.pos == self.filled {
            // A short read is normal (deflate stream): 0 = EOF, error = end of stream.
            let read_buf: &mut [u8] = if let Some(max) = self.max_bytes {
                if self.bytes_read >= max {
                    self.truncated = true;
                    self.incomplete = true;
                    return None;
                }
                let remaining = max - self.bytes_read;
                let buf_len = self.buf.len();
                &mut self.buf[..remaining.min(buf_len)]
            } else {
                &mut self.buf
            };
            match self.inner.read(read_buf) {
                Ok(0) => return None,
                Err(e) => {
                    // Decompression guard trip or corrupt deflate: previously this looked
                    // exactly like EOF and the rest of the file was silently skipped.
                    self.damage = zip_damage(&e);
                    self.truncated = true;
                    self.incomplete = true;
                    return None;
                }
                Ok(n) => {
                    self.bytes_read = self.bytes_read.saturating_add(n);
                    self.filled = n;
                    self.pos = 0;
                }
            }
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Some(b)
    }

    /// Prepares `out[fi]` for writing: clears existing content (CAPACITY PRESERVED),
    /// or adds a new buffer when absent.
    /// Completes a pending ARC_033 example with the rest of the cell (one char past the cap, so
    /// `Rfc4180Acc` can mark a cut).
    fn settle_rfc_example(&mut self, field: &[u8]) {
        let Some(from) = self.rfc_tail_from.take() else {
            return;
        };
        if let Some((_, example, _)) = self.rfc.as_mut() {
            example.push_str(&String::from_utf8_lossy(field.get(from..).unwrap_or(&[])));
            *example = example.chars().take(ARC033_VALUE_CHARS + 1).collect();
        }
    }

    #[inline(always)]
    fn begin_field(out: &mut Vec<Vec<u8>>, fi: usize) {
        match out.get_mut(fi) {
            Some(f) => f.clear(),
            None => out.push(Vec::new()),
        }
    }

    /// Appends the buffer portion up to the next special character in an unquoted field in one step.
    /// Most normal GTFS rows use this path; byte-by-byte `next_byte()` calls remain only at delimiters,
    /// quotes, and line endings.
    #[inline(always)]
    fn append_plain_chunk(&mut self, field: &mut Vec<u8>) -> bool {
        if self.pending.is_some() || self.pos == self.filled {
            return false;
        }
        let available = &self.buf[self.pos..self.filled];
        let count = available
            .iter()
            .position(|&b| matches!(b, b'"' | b',' | b'\n' | b'\r'))
            .unwrap_or(available.len());
        if count == 0 {
            return false;
        }
        field.extend_from_slice(&available[..count]);
        self.pos += count;
        true
    }

    /// Appends the buffer portion up to the closing quote in a quoted field in one step.
    #[inline(always)]
    fn append_quoted_chunk(&mut self, field: &mut Vec<u8>) -> bool {
        if self.pending.is_some() || self.pos == self.filled {
            return false;
        }
        let available = &self.buf[self.pos..self.filled];
        let count = available
            .iter()
            .position(|&b| b == b'"')
            .unwrap_or(available.len());
        if count == 0 {
            return false;
        }
        field.extend_from_slice(&available[..count]);
        let breaks = available[..count].iter().filter(|&&b| b == b'\n').count();
        self.lines_read += breaks as u64;
        self.pos += count;
        true
    }

    /// Writes the next CSV record to `out` (raw byte fields). Returns false at EOF.
    ///
    /// Field buffers are PRESERVED: `Vec`s inside `out` are not dropped; they are `clear`ed
    /// and refilled. The previous version created `Vec::new()` for every field and discarded
    /// capacity with `mem::take`; on VBB (5.68M rows × ~10 fields) that meant ~57M allocations.
    /// Field contents, field count, and order are exactly the same.
    pub(crate) fn next_record(&mut self, out: &mut Vec<Vec<u8>>) -> bool {
        let more = self.next_record_raw(out);
        // A byte order mark alone on line 1 is a blank line before the header, not the header.
        if more && self.at_file_start && self.line == 1 && out.len() == 1 && out[0] == b"\xEF\xBB\xBF" {
            out[0].clear();
        }
        // K1 only checks the first bytes of a streamed file; every later record is checked
        // here so invalid bytes are reported instead of silently becoming U+FFFD
        // (security review 11-12, #9). Line 1 is the header.
        // A reader of one piece skips this: its caller checked the whole body.
        if more
            && self.at_file_start
            && self.first_invalid_utf8.is_none()
            && out.iter().any(|field| std::str::from_utf8(field).is_err())
        {
            self.first_invalid_utf8 = Some(self.line);
        }
        more
    }

    pub(crate) fn first_invalid_utf8(&self) -> Option<u64> {
        self.first_invalid_utf8
    }

    /// The next line, if the window holds all of it and it is `fields` values of plain text (see
    /// `is_plain_row`), quoted or not. Nothing is taken; `take_plain_line` does that.
    /// `PADDED`: values may start or end with spaces, and `PlainLine::padded` says if one does.
    #[inline]
    pub(super) fn plain_line<const PADDED: bool>(&self, fields: usize) -> Option<PlainLine> {
        let row_limit = self.max_data_rows.is_some_and(|max| self.records_seen > max);
        if row_limit || fields > PLAIN_FIELDS || self.pending.is_some() || self.rfc.is_some() {
            return None;
        }
        let bytes = &self.buf[self.pos..self.filled];
        let mut line = PlainLine {
            start: self.pos,
            values: [(0, 0); PLAIN_FIELDS],
            next: 0,
            padded: false,
        };
        let class_at = |at: usize| bytes.get(at).map(|&b| BYTE_CLASS[usize::from(b)]);
        let (mut at, mut count) = (0, 0);
        loop {
            let mut from = at;
            let to;
            if bytes.get(at) == Some(&b'"') {
                // A quoted value may hold commas. A quote in it ends it, or the line is not plain.
                from += 1;
                at += 1;
                while matches!(class_at(at)?, TEXT | COMMA) {
                    at += 1;
                }
                if bytes[at] != b'"' {
                    return None;
                }
                to = at;
                at += 1;
            } else {
                while class_at(at)? == TEXT {
                    at += 1;
                }
                to = at;
            }
            let class = class_at(at)?;
            let crlf = class == CR && bytes.get(at + 1) == Some(&b'\n');
            if matches!(class, TEXT | OTHER) || (class == CR && !crlf) || count == fields {
                return None;
            }
            if to > from && (bytes[from] == b' ' || bytes[to - 1] == b' ') {
                if !PADDED {
                    return None;
                }
                line.padded = true;
            }
            line.values[count] = (from as u32, to as u32);
            count += 1;
            at += 1;
            if class != COMMA {
                line.next = self.pos + at + usize::from(crlf);
                return (count == fields).then_some(line);
            }
        }
    }

    /// Takes the line `plain_line` found, as `next_record` would.
    #[inline]
    pub(super) fn take_plain_line(&mut self, line: &PlainLine) {
        self.pos = line.next;
        self.lines_read += 1;
        self.line = self.lines_read;
        self.records_seen = self.records_seen.saturating_add(1);
    }

    fn next_record_raw(&mut self, out: &mut Vec<Vec<u8>>) -> bool {
        if let Some(max) = self.max_data_rows {
            // Record count including the header: 1 + allowed data rows.
            if self.records_seen >= max.saturating_add(1) {
                self.truncated = true;
                out.clear();
                return false;
            }
        }
        self.line = self.lines_read + 1;
        self.lines_read += 1;
        let mut fi: usize = 0;
        Self::begin_field(out, fi);
        let mut in_quotes = false;
        let mut started = false;
        // Close the field and prepare the next one.
        macro_rules! commit {
            () => {{
                self.settle_rfc_example(&out[fi]);
                fi += 1;
                Self::begin_field(out, fi);
            }};
        }
        // Finish the record: used field count is fi + 1 (the final field is not closed yet).
        macro_rules! finish {
            () => {{
                self.settle_rfc_example(&out[fi]);
                fi += 1;
                out.truncate(fi);
                self.records_seen = self.records_seen.saturating_add(1);
                return true;
            }};
        }
        loop {
            if in_quotes {
                if self.append_quoted_chunk(&mut out[fi]) {
                    continue;
                }
            } else if self.append_plain_chunk(&mut out[fi]) {
                // A last line of one field without a line ending is read here in full.
                started = true;
                continue;
            }
            let b = match self.next_byte() {
                Some(b) => b,
                None => {
                    // Reading failed in the middle of this record. Its rest is unknown, so it is
                    // not a row: a cut time, id or quote would be reported as a feed defect.
                    if self.incomplete {
                        out.clear();
                        return false;
                    }
                    // issue #84: input ended INSIDE QUOTES without seeing a closing quote →
                    // the record never closed and the rest of the file may have been swallowed into this field.
                    if in_quotes {
                        self.unclosed = true;
                    }
                    if started {
                        finish!();
                    }
                    out.clear();
                    return false;
                }
            };
            started = true;
            if in_quotes {
                if b == b'"' {
                    match self.next_byte() {
                        Some(b'"') => out[fi].push(b'"'),
                        Some(b',') => {
                            in_quotes = false;
                            commit!();
                        }
                        Some(b'\n') => {
                            finish!();
                        }
                        Some(b'\r') => {
                            if let Some(lf) = self.next_byte() {
                                if lf != b'\n' {
                                    self.pending = Some(lf);
                                }
                            }
                            finish!();
                        }
                        Some(other) => {
                            // RFC 4180: a delimiter must follow a closing quote. If it does not, the quote inside
                            // the field was not escaped → ARC_033.
                            if self.rfc.is_none() {
                                // Cell as written: the quoted part with its quotes; the rest is
                                // added by `settle_rfc_example` when the field ends.
                                let head = format!("\"{}\"", String::from_utf8_lossy(&out[fi]));
                                self.rfc = Some((RFC4180_AFTER_CLOSE, head, fi));
                                self.rfc_tail_from = Some(out[fi].len());
                            }
                            in_quotes = false;
                            self.pending = Some(other);
                        }
                        None if self.incomplete => {
                            out.clear();
                            return false;
                        }
                        None => {
                            // This quote was already a closing quote. EOF immediately afterward is valid CSV; the final record
                            // does not need to end with a newline. If EOF comes BEFORE the closing quote, the `in_quotes` path
                            // above emits ARC_013.
                            finish!();
                        }
                    }
                } else {
                    self.lines_read += u64::from(b == b'\n');
                    out[fi].push(b); // embedded \n, vb. dahil
                }
            } else {
                match b {
                    b'"' if out[fi].is_empty() => {
                        in_quotes = true;
                    }
                    // A quoted header right after a UTF-8 BOM. K1 strips the BOM (`ARC_010`), but this
                    // reader gets the file from its first byte (a piece reader does not: `after_header`).
                    b'"' if self.at_file_start && self.line == 1 && fi == 0 && out[0] == b"\xEF\xBB\xBF" => {
                        out[0].clear();
                        in_quotes = true;
                    }
                    b'"' => {
                        // 🔴 A quote (`12" Street`) arriving after a field has ALREADY STARTED is a PLAIN CHARACTER,
                        // not the start of a quote. The old code entered quote mode here and swallowed the REST OF THE
                        // FILE into that field; issue #84's test exposed this: a bare quote produced `ARC_013`
                        // (unclosed quote), although there was NO tokenization error.
                        // `tokenize_csv` has always treated it as a plain character; both readers now make the SAME
                        // decision (acceptance criterion: equivalent streaming/non-streaming helpers must agree).
                        if self.rfc.is_none() {
                            // The quote and the rest of the cell are appended by
                            // `settle_rfc_example`; `out[fi]` alone stops before the quote.
                            self.rfc = Some((RFC4180_BARE_QUOTE, String::from_utf8_lossy(&out[fi]).into_owned(), fi));
                            self.rfc_tail_from = Some(out[fi].len());
                        }
                        out[fi].push(b);
                    }
                    b',' => {
                        commit!();
                    }
                    b'\n' => {
                        finish!();
                    }
                    b'\r' => {
                        if let Some(lf) = self.next_byte() {
                            if lf != b'\n' {
                                self.pending = Some(lf);
                            }
                        }
                        finish!();
                    }
                    _ => out[fi].push(b),
                }
            }
        }
    }
}

/// Rows with more columns than this are always read by `ZipCsvReader::next_record`.
const PLAIN_FIELDS: usize = 32;

/// A line of plain values in the window of a `ZipCsvReader`; positions count from its start.
pub(super) struct PlainLine {
    start: usize,
    /// Where each value starts and ends, from `start`, without its quotes.
    values: [(u32, u32); PLAIN_FIELDS],
    /// Start of the line after it.
    next: usize,
    pub(super) padded: bool,
}

impl PlainLine {
    /// Value of column `col`; empty if the file does not have the column.
    #[inline]
    pub(super) fn value<'a>(&self, buf: &'a [u8], col: Option<usize>) -> &'a [u8] {
        let Some(i) = col else { return b"" };
        let (from, to) = self.values[i];
        &buf[self.start + from as usize..self.start + to as usize]
    }
}

const TEXT: u8 = 0;
const COMMA: u8 = 1;
const LF: u8 = 2;
const CR: u8 = 3;
/// A quote, or a character that one of the checks behind `is_plain_row` looks for.
const OTHER: u8 = 4;
const BYTE_CLASS: [u8; 256] = {
    let mut class = [OTHER; 256];
    let mut b = b' ';
    while b <= b'~' {
        if !matches!(b, b'"' | b'<' | b'&') {
            class[b as usize] = TEXT;
        }
        b += 1;
    }
    class[b',' as usize] = COMMA;
    class[b'\n' as usize] = LF;
    class[b'\r' as usize] = CR;
    class
};

/// STM_050: number of example rows carried by the feed summary.
const STM050_EXAMPLES: usize = 50;

/// ALL mutable state accumulated in `validate_stop_times`'s row loop.
///
/// Chunk-parallel preparation (Step 1): today it runs with ONE instance and behavior is exactly
/// the same. Keeping state in one place allows each chunk to fill and merge its own instance later.
/// Merge strategies for the fields:
/// - `total_rows`, `stm050_empty` → sum
/// - `stm050_examples`                 → concatenate, keep the 50 smallest lines
/// - `stop_first_line`                 → min-merge
/// - `arc021_fired`                    → "once per file": the smallest row wins
/// - `notices`/`counter`               → merge in row order + renumber (K6 pattern)
/// - `all_rows`/`row_trip`             → concatenate during chunking
/// - `stop_id_to_idx`/`stop_intern`    → global table + REMAP `CompactStopTime.stop_idx`
/// - `trips_agg`                       → `idx` remap; `last_seq`/`last_stop` at the chunk BOUNDARY
///   must also be compared (STM_036)
#[derive(Default)]
struct StChunk {
    /// STM_003/004: one notice per trip, see `TimeGroups`.
    time_groups: TimeGroups,
    /// ARC_033 accumulation—collected with `merge` while chunks are combined.
    rfc: crate::k1_parse::Rfc4180Acc,
    /// issue #84: whether an unclosed quote was seen in this chunk (`ARC_013`).
    unclosed: bool,
    /// The row budget ended this piece before its last row.
    #[cfg(feature = "parallel")]
    truncated: bool,
    notices: Vec<Notice>,
    /// STM_018/019: temporary findings used to make a deterministic decision at the end of the loop
    /// instead of emitting one notice per row at high volume.
    stm018_pending: Vec<Notice>,
    stm019_pending: Vec<Notice>,
    /// Rows dropped from the pending lists by [`compact_row_pending`] (counted, not kept).
    stm018_dropped: usize,
    stm019_dropped: usize,
    counter: u32,
    /// `STM_059` gate—does the feed contain booking_rules.txt?
    has_booking_rules: bool,
    /// Intern cache: one Arc allocation per unique long (>22-byte) trip_id.
    trip_id_cache: FxHashMap<String, SmolStr>,
    /// #38: stop_id intern table (u32 index instead of SmolStr → 4B stop field in CompactStopTime).
    stop_intern: Vec<SmolStr>,
    stop_id_to_idx: FxHashMap<SmolStr, u32>,
    /// #38: side maps—keyed by CSV line (independent of sorting/permutation).
    stop_headsigns: StopHeadsigns,
    flex_map: FxHashMap<u32, Box<StopTimeFlex>>,
    boarding_restrictions: FxHashMap<u32, u8>,
    /// OOM/perf: ALL trip_id-keyed per-trip state in one map → 1–2 hashmap ops per row instead of ~8.
    /// Output sets are DERIVED from here in the finalize pass.
    trips_agg: FxHashMap<SmolStr, TripAgg>,
    /// stop_id_set is derived from this.
    stop_first_line: FxHashMap<SmolStr, u64>,
    total_rows: usize,
    /// stop_sequence, stop and line of the first row without a trip_id; such rows are not in
    /// `all_rows`, and `merge` needs the first row of every trip.
    blank_trip_first: Option<(u32, SmolStr, u64)>,
    unsorted_seq_trips: Vec<(SmolStr, u32, u32, u64)>,
    arc021_fired: bool,
    arc030_fired: bool,
    /// STM_050: count of rows with an empty timepoint. NOT one notice per row (millions of notices
    /// → browser OOM on large feeds); emit ONE feed-level summary at the end of the loop.
    stm050_empty: u32,
    /// STM_050 planner examples: (line, details) of the first empty rows, at most
    /// `STM050_EXAMPLES`, smallest lines after a chunk merge.
    stm050_examples: Vec<(u64, std::collections::BTreeMap<String, String>)>,
    dq016: crate::k1_parse::Dq016Acc,
    /// ARC_037 accumulation—chunks combine with `merge`, one summary at loop end.
    arc037: crate::k1_parse::Arc037Acc,
    /// ARC_032 accumulation—chunks combine with `merge`.
    arc032: crate::k1_parse::Arc032Acc,
    /// OOM/perf: NO per-trip Vec. All rows (tagged with trip_idx) are collected in one flat buffer
    /// during file processing; finalize groups them by trip with counting-placement.
    all_rows: Vec<CompactStopTime>,
    row_trip: Vec<u32>,
}

impl StChunk {
    /// Capacity-based live estimate for K2 temporary structures. Hash-table bucket metadata and String
    /// heaps in Vecs are recorded separately; the same buffer is not counted twice when fields overlap.
    fn log_mem_report(&self, label: &str) {
        const SS: usize = std::mem::size_of::<SmolStr>();
        const ROW: usize = std::mem::size_of::<CompactStopTime>();
        const AGG: usize = std::mem::size_of::<TripAgg>();
        let mb = |bytes: usize| bytes as f64 / 1_048_576.0;
        fn heap_bytes<'a>(it: impl Iterator<Item = &'a SmolStr>) -> usize {
            it.filter(|s| s.len() > 23).map(|s| s.len()).sum::<usize>()
        }
        let rows = mb(self.all_rows.capacity() * ROW);
        let row_trip = mb(self.row_trip.capacity() * std::mem::size_of::<u32>());
        let trips = mb(self.trips_agg.capacity() * (SS + AGG));
        let stop_vec = mb(self.stop_intern.capacity() * SS);
        let stop_map = mb(self.stop_id_to_idx.capacity() * (SS + 4));
        let notices = mb(self.notices.capacity() * std::mem::size_of::<Notice>());
        let pending = mb(
            (self.stm018_pending.capacity() + self.stm019_pending.capacity())
                * std::mem::size_of::<Notice>(),
        );
        let trip_heap = mb(heap_bytes(self.trips_agg.keys()));
        let stop_heap = mb(heap_bytes(self.stop_intern.iter()));
        crate::timing::mem_note(&format!(
            "K2 st {label}: all_rows {}/{} ~{rows:.1}MB; row_trip {}/{} ~{row_trip:.1}MB; trips_agg {}/{} ~{trips:.1}MB +trip_heap {trip_heap:.1}MB; stop_intern {}/{} ~{stop_vec:.1}MB +heap {stop_heap:.1}MB; stop_id_to_idx {}/{} ~{stop_map:.1}MB; notices cap {} ~{notices:.1}MB; pending ~{pending:.1}MB",
            self.all_rows.len(), self.all_rows.capacity(),
            self.row_trip.len(), self.row_trip.capacity(),
            self.trips_agg.len(), self.trips_agg.capacity(),
            self.stop_intern.len(), self.stop_intern.capacity(),
            self.stop_id_to_idx.len(), self.stop_id_to_idx.capacity(),
            self.notices.capacity(),
        ));
        crate::timing::mem_note(&format!(
            "K2 st {label} side: headsigns {} flex {}/{} boarding {}/{} trip_id_cache {}/{} stop_first_line {}/{} unsorted {} notices {}",
            self.stop_headsigns.texts().len(),
            self.flex_map.len(), self.flex_map.capacity(),
            self.boarding_restrictions.len(), self.boarding_restrictions.capacity(),
            self.trip_id_cache.len(), self.trip_id_cache.capacity(),
            self.stop_first_line.len(), self.stop_first_line.capacity(),
            self.unsorted_seq_trips.len(), self.notices.len(),
        ));
    }
}

/// Where the data starts in a `stop_times.txt` body: (byte offset, lines before it). Blank lines
/// before the header are skipped like everywhere else; taking the first line for the header
/// would read the real header as a data row. `None`: no complete header line in `body`.
/// A lone CR ends a line too, as in the readers (`ARC_026` reports such files).
#[cfg(feature = "parallel")]
fn data_start_after_header(body: &[u8]) -> Option<(usize, u64)> {
    let mut start = if body.starts_with(b"\xEF\xBB\xBF") { 3 } else { 0 };
    let mut lines = 0u64;
    loop {
        let end = start + body[start..].iter().position(|b| matches!(b, b'\n' | b'\r'))?;
        lines += 1;
        let blank = start == end;
        start = end + if body[end..].starts_with(b"\r\n") { 2 } else { 1 };
        if !blank {
            return Some((start, lines));
        }
    }
}

/// Lines that end in `body[from..to]`: CRLF, LF or a lone CR, counted as the readers count
/// them: a lone CR inside quotes (`quoted`) does not count.
#[cfg(feature = "parallel")]
fn count_lines(body: &[u8], from: usize, to: usize, quoted: &[usize]) -> u64 {
    use rayon::prelude::*;
    const PART: usize = 1024 * 1024;
    (from..to)
        .into_par_iter()
        .step_by(PART)
        .map(|at| {
            let end = (at + PART).min(to);
            // One branch-free pass over (byte, next byte), so the compiler can vectorise it: an LF,
            // or a CR not followed by an LF, ends a line. The part's last byte looks past `end`.
            let ends = |a: u8, b: u8| usize::from(a == b'\n') + usize::from((a == b'\r') & (b != b'\n'));
            let part = &body[at..end];
            let inner: usize = part.iter().zip(&part[1..]).map(|(&a, &b)| ends(a, b)).sum();
            inner + ends(body[end - 1], *body.get(end).unwrap_or(&0))
        })
        .sum::<usize>() as u64
        - quoted[quoted.partition_point(|&q| q < from)..quoted.partition_point(|&q| q < to)]
            .iter()
            .filter(|&&q| body[q] == b'\r' && body.get(q + 1) != Some(&b'\n'))
            .count() as u64
}

/// Line breaks (LF and CR) inside quoted values. They do not end a row, so a body must not be cut there:
/// the rest of the value would be read as a row of its own (false ARC_013 and STM_003, depending
/// on the number of cores). Same quote rule as `ZipCsvReader`: a quote opens only at the start
/// of a field, `""` inside it is an escaped quote. `scan` can be called again after `buf` grew.
#[cfg(feature = "parallel")]
#[derive(Default)]
struct QuotedBreaks {
    pos: usize,
    open: bool,
    breaks: Vec<usize>,
}

#[cfg(feature = "parallel")]
impl QuotedBreaks {
    fn scan(&mut self, buf: &[u8], eof: bool) {
        use rayon::prelude::*;
        const PART: usize = if cfg!(test) { 32 } else { 1024 * 1024 };
        // Parts start right after a line break and are read as if outside quotes, which is right
        // unless the part before ends inside a value; such a part is read again.
        let mut parts = Vec::new();
        let mut from = self.pos;
        while buf.len() - from > PART {
            let Some(end) = buf[from + PART..].iter().position(|&b| b == b'\n') else {
                break;
            };
            let to = from + PART + end + 1;
            parts.push((from, to));
            from = to;
        }
        let read: Vec<QuotedBreaks> = parts
            .par_iter()
            .map(|&(from, to)| {
                let mut part = QuotedBreaks { pos: from, ..Default::default() };
                part.scan_serial(&buf[..to], true);
                part
            })
            .collect();
        for ((_, to), mut part) in parts.into_iter().zip(read) {
            if self.open {
                self.scan_serial(&buf[..to], true);
            } else {
                self.open = part.open;
                self.breaks.append(&mut part.breaks);
                self.pos = to;
            }
        }
        self.scan_serial(buf, eof);
    }

    fn scan_serial(&mut self, buf: &[u8], eof: bool) {
        /// Position of the next quote. Whole blocks without one are skipped with a loop the
        /// compiler vectorises; most files have no quotes at all.
        fn next_quote(buf: &[u8], from: usize) -> Option<usize> {
            const BLOCK: usize = 64;
            let mut at = from;
            while let Some(block) = buf.get(at..at + BLOCK) {
                if block.iter().fold(false, |found, &b| found | (b == b'"')) {
                    break;
                }
                at += BLOCK;
            }
            buf[at..].iter().position(|&b| b == b'"').map(|q| at + q)
        }
        let mut i = self.pos;
        while i < buf.len() {
            let quote = next_quote(buf, i);
            if self.open {
                let end = quote.unwrap_or(buf.len());
                self.breaks.extend(
                    buf[i..end]
                        .iter()
                        .enumerate()
                        .filter(|(_, &b)| matches!(b, b'\n' | b'\r'))
                        .map(|(k, _)| i + k),
                );
            }
            let Some(quote) = quote else {
                i = buf.len();
                break;
            };
            i = quote + 1;
            if !self.open {
                self.open =
                    quote == 0 || matches!(buf[quote - 1], b',' | b'\n' | b'\r');
            } else if i == buf.len() && !eof {
                // Closing quote or first half of `""`: the next byte decides.
                i = quote;
                break;
            } else if buf.get(i) == Some(&b'"') {
                i += 1;
            } else {
                self.open = false;
            }
        }
        self.pos = i;
    }
}

/// Is the `\n` at `at` inside a quoted value?
#[cfg(feature = "parallel")]
fn in_quotes(quoted: &[usize], at: usize) -> bool {
    !quoted.is_empty() && quoted.binary_search(&at).is_ok()
}

#[cfg(feature = "parallel")]
fn is_blank_line(line: &[u8]) -> bool {
    line.iter().all(|b| matches!(b, b'\n' | b'\r'))
}

/// The `col`-th field of a row as written, only compared with that of a neighbouring row.
/// Leading blank lines are ignored, the line end is not part of the field (CR, LF and CRLF rows
/// compare alike); a missing field reads as empty.
#[cfg(feature = "parallel")]
fn trip_of(row: &[u8], col: usize) -> &[u8] {
    let start = row
        .iter()
        .position(|b| !matches!(b, b'\n' | b'\r'))
        .unwrap_or(row.len());
    let row = &row[start..];
    let mut in_quotes = false;
    let mut at_start = true;
    row.split(|&b| {
        match b {
            b'"' if in_quotes => in_quotes = false,
            // Opens the value, or reopens it after the first half of `""`.
            b'"' if at_start => in_quotes = true,
            _ => {}
        }
        // Stays true through `""`, so the second quote reopens the value.
        at_start = (b == b',' && !in_quotes) || b == b'"';
        !in_quotes && matches!(b, b',' | b'\n' | b'\r')
    })
    .nth(col)
    .unwrap_or_default()
}

/// Splits the body into `n` chunks. Each boundary is aligned to the start of a ROW and a TRIP
/// CHANGE: because stop_times is grouped by trip, one trip does not land in two chunks, so STM_036's
/// ordering state (last_seq/last_stop) does not break at chunk boundaries.
/// Returns: (byte_start, byte_end, first_line_number). The header row is skipped.
#[cfg(feature = "parallel")]
fn split_body_at_trip_boundaries(
    body: &[u8],
    trip_col: Option<usize>,
    n: usize,
) -> Vec<(usize, usize, u64)> {
    let Some((data_start, lines)) = data_start_after_header(body) else {
        return Vec::new();
    };
    let mut quoted = QuotedBreaks::default();
    if n > 1 && body.len() >= PARALLEL_SPLIT_MIN_BYTES {
        quoted.scan(body, true);
    }
    split_chunk_at_trip_boundaries(body, trip_col, n, data_start, 1 + lines, &quoted.breaks).0
}

/// Below this size one worker parses the whole chunk. Tiny in unit tests, so they do split.
#[cfg(feature = "parallel")]
const PARALLEL_SPLIT_MIN_BYTES: usize = if cfg!(test) { 64 } else { 4 * 1024 * 1024 };

/// `body` may be a ZIP chunk without a header. The `data_start` and `first_line` parameters
/// therefore split header and headerless chunks with the same logic. `quoted`: the line breaks
/// of `body` that are inside quotes, ascending.
#[cfg(feature = "parallel")]
fn split_chunk_at_trip_boundaries(
    body: &[u8],
    trip_col: Option<usize>,
    n: usize,
    data_start: usize,
    first_line: u64,
    quoted: &[usize],
) -> (Vec<(usize, usize, u64)>, u64) {
    let whole = |from: usize| first_line + count_lines(body, from, body.len(), quoted);
    if data_start > body.len() {
        return (Vec::new(), first_line);
    }
    // Without a trip_id column there is no trip change to cut at. The rows are still read, as in
    // the serial build: dropping them made ARC_035 call a full file empty.
    let Some(tcol) = trip_col else {
        return (vec![(data_start, body.len(), first_line)], whole(data_start));
    };
    if n <= 1 || body.len() - data_start < PARALLEL_SPLIT_MIN_BYTES {
        return (vec![(data_start, body.len(), first_line)], whole(data_start));
    }

    // Cut about every `len / n` bytes, moved on to the next trip change.
    let per = (body.len() - data_start).div_ceil(n);
    let mut out: Vec<(usize, usize, u64)> = Vec::with_capacity(n);
    let mut from = data_start;
    let mut line = first_line;
    while from < body.len() {
        let end = next_row_end(body, from + per, quoted)
            .and_then(|cut| {
                let mut align = TripAlign::new(body, from, cut, tcol, quoted);
                align.advance(body, quoted).then_some(align.cut)
            })
            .unwrap_or(body.len());
        out.push((from, end, line));
        line += count_lines(body, from, end, quoted);
        from = end;
    }
    (out, line)
}

/// Moves a cut at a row end forward to the next trip change, so one trip stays in one piece.
#[cfg(feature = "parallel")]
struct TripAlign {
    tcol: usize,
    prev_trip: Vec<u8>,
    cut: usize,
    /// Everything before this was searched for the end of the row starting at `cut`.
    search: usize,
}

#[cfg(feature = "parallel")]
impl TripAlign {
    /// `from`: where the piece starts; `cut`: the end of one of its rows.
    fn new(buf: &[u8], from: usize, cut: usize, tcol: usize, quoted: &[usize]) -> Self {
        let mut end = cut;
        let prev_trip = loop {
            let start = last_row_end(&buf[..end - 1], from, quoted).unwrap_or(from);
            if start == from || !is_blank_line(&buf[start..end]) {
                break trip_of(&buf[start..end], tcol).to_vec();
            }
            end = start;
        };
        Self { tcol, prev_trip, cut, search: cut }
    }

    /// True when `cut` is at a trip change; false when `buf` ended first.
    fn advance(&mut self, buf: &[u8], quoted: &[usize]) -> bool {
        while let Some(row_end) = next_row_end(buf, self.search, quoted) {
            let row = &buf[self.cut..row_end];
            if !is_blank_line(row) && trip_of(row, self.tcol) != self.prev_trip {
                return true;
            }
            self.cut = row_end;
            self.search = row_end;
        }
        self.search = buf.len();
        false
    }
}

/// A bounded piece of `stop_times.txt` and the line breaks in it that are inside quotes.
#[cfg(feature = "parallel")]
type TripChunk = (Vec<u8>, Vec<usize>);

/// A `TripChunk`, where its data starts (after the header in the first one) and the number of
/// lines before that.
#[cfg(feature = "parallel")]
type StreamChunk = (Vec<u8>, Vec<usize>, usize, u64);

/// Splits a compressed ZIP input into bounded chunks that close at trip boundaries. This keeps
/// the native `parallel` path from holding the entire `stop_times.txt` body as `Vec<u8>`. If one
/// trip exceeds the target size, that trip fits in one chunk; this controlled exception is safer
/// than splitting a trip incorrectly. `pending` starts at a row start on every call.
#[cfg(feature = "parallel")]
fn read_bounded_trip_chunk<R: Read>(
    reader: &mut R,
    pending: &mut Vec<u8>,
    target_bytes: usize,
    trip_col: Option<usize>,
    first_chunk: bool,
    eof: &mut bool,
) -> io::Result<Option<TripChunk>> {
    fn read_more<R: Read>(reader: &mut R, pending: &mut Vec<u8>, eof: &mut bool) -> io::Result<()> {
        let mut buf = [0u8; 64 * 1024];
        let n = reader.read(&mut buf)?;
        *eof = n == 0;
        pending.extend_from_slice(&buf[..n]);
        Ok(())
    }
    let mut quoted = QuotedBreaks::default();
    let mut target = target_bytes;
    let (mut cut, data_start) = loop {
        while !*eof && pending.len() < target {
            read_more(reader, pending, eof)?;
        }
        if pending.is_empty() {
            return Ok(None);
        }
        quoted.scan(pending, *eof);
        if *eof {
            return Ok(Some((std::mem::take(pending), quoted.breaks)));
        }
        let data_start = if first_chunk {
            data_start_after_header(pending).map_or(0, |(start, _)| start)
        } else {
            0
        };
        let within = &pending[..pending.len().min(target)];
        if let Some(cut) = last_row_end(within, data_start, &quoted.breaks) {
            break (cut, data_start);
        }
        // No complete row after the header yet (a huge row, a quote that never closes, or a file
        // with CR line ends only, which is read whole). Doubling keeps the
        // repeated search linear.
        target = pending.len().saturating_mul(2);
    };

    if let Some(tcol) = trip_col {
        let mut align = TripAlign::new(pending, data_start, cut, tcol, &quoted.breaks);
        while !align.advance(&pending[..quoted.pos], &quoted.breaks) {
            read_more(reader, pending, eof)?;
            quoted.scan(pending, *eof);
            if *eof {
                return Ok(Some((std::mem::take(pending), quoted.breaks)));
            }
        }
        cut = align.cut;
    }

    let tail = pending.split_off(cut);
    let mut breaks = quoted.breaks;
    breaks.truncate(breaks.partition_point(|&b| b < cut));
    Ok(Some((std::mem::replace(pending, tail), breaks)))
}

/// Does a row end at `buf[at]`? An LF, or a CR that is not the first half of CRLF (the readers
/// end a row there too). A CR at the very end of `buf` is undecided: CRLF may be split.
#[cfg(feature = "parallel")]
fn ends_row(buf: &[u8], at: usize, quoted: &[usize]) -> bool {
    let ends = match buf[at] {
        b'\n' => true,
        b'\r' => buf.get(at + 1).is_some_and(|&next| next != b'\n'),
        _ => false,
    };
    ends && !in_quotes(quoted, at)
}

/// End of the first row that ends at or after `from` (the byte after its line break).
#[cfg(feature = "parallel")]
fn next_row_end(buf: &[u8], from: usize, quoted: &[usize]) -> Option<usize> {
    let mut at = from;
    loop {
        at += buf.get(at..)?.iter().position(|b| matches!(b, b'\n' | b'\r'))?;
        if ends_row(buf, at, quoted) {
            return Some(at + 1);
        }
        at += 1;
    }
}

/// Ends the stream at the first read error and remembers it, so the parallel readers keep the rows
/// before it like the serial one does. `cut_row` then drops the row the error broke off in.
#[cfg(feature = "parallel")]
struct UntilError<R> {
    inner: R,
    failed: bool,
    damage: Option<String>,
}

#[cfg(feature = "parallel")]
impl<R: Read> Read for UntilError<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.failed {
            return Ok(0);
        }
        match self.inner.read(buf) {
            Err(e) if e.kind() != io::ErrorKind::Interrupted => {
                self.failed = true;
                self.damage = zip_damage(&e);
                Ok(0)
            }
            read => read,
        }
    }
}

/// Drops the unfinished last row of a body whose reading failed. A CR as the last byte ends its
/// row, as in the serial reader.
#[cfg(feature = "parallel")]
fn cut_row(body: &mut Vec<u8>, quoted: &[usize]) {
    let done = body.last() == Some(&b'\r') && !in_quotes(quoted, body.len() - 1);
    if !done {
        body.truncate(last_row_end(body, 0, quoted).unwrap_or(0));
    }
}

/// Appends the whole stream to `body` in the 64 KiB reads of the serial reader. The bytes of the
/// read that fails are lost, so other sizes would keep a different number of rows.
#[cfg(feature = "parallel")]
fn read_body<R: Read>(reader: &mut R, body: &mut Vec<u8>) -> io::Result<()> {
    let mut buf = [0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => body.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// End of the last row in `buf[from..]`.
#[cfg(feature = "parallel")]
fn last_row_end(buf: &[u8], from: usize, quoted: &[usize]) -> Option<usize> {
    let mut end = buf.len();
    loop {
        let at = from + buf.get(from..end)?.iter().rposition(|b| matches!(b, b'\n' | b'\r'))?;
        if ends_row(buf, at, quoted) {
            return Some(at + 1);
        }
        end = at;
    }
}

/// Line on which the first record with invalid UTF-8 starts (header = 1).
pub(crate) fn first_invalid_utf8_line(csv: &[u8]) -> Option<u64> {
    let mut reader = ZipCsvReader::new(csv);
    let mut fields = Vec::new();
    while reader.first_invalid_utf8().is_none() && reader.next_record(&mut fields) {}
    reader.first_invalid_utf8()
}

/// Lines in `body[from..]` before the row that holds the byte `at`, which is no line break.
#[cfg(feature = "parallel")]
fn lines_before_row(body: &[u8], from: usize, at: usize, quoted: &[usize]) -> u64 {
    // With `at` itself, so that a CR just before it is known to end a row.
    let row = last_row_end(&body[..=at], from, quoted).unwrap_or(from);
    count_lines(body, from, row, quoted)
}

/// `STM_036` (a): the row at `line` has `seq` although the trip already had `last`.
fn stm036_notice(
    counter: &mut u32,
    file: &str,
    trip_id: &str,
    (seq, cur_stop): (u32, &str),
    (last, prev_stop): (u32, &str),
    line: u64,
) -> Notice {
    let mut n = make_k2_notice(
        counter,
        "STM_036",
        EntityType::Trip,
        (!trip_id.is_empty()).then(|| trip_id.to_string()),
        None,
        file,
        Some(line),
        Some("stop_sequence"),
        // Also carries observed/expected stop information: it shares STM_036's locale template
        // with the (b) subcase, so a stop placeholder CANNOT be added—the information travels in
        // observed/expected.
        Some(format!("{seq} @ '{cur_stop}'")),
        Some(format!("> {last} @ '{prev_stop}'")),
        if seq == last {
            format!(
                "The stop_times rows of trip '{trip_id}' do not increase: stop '{cur_stop}' carries the SAME stop_sequence ({seq}) as the previous stop '{prev_stop}'. Values must increase along the trip."
            )
        } else {
            format!(
                "The stop_times rows of trip '{trip_id}' are out of order: stop '{cur_stop}' with stop_sequence {seq} is written after stop '{prev_stop}' with the larger stop_sequence {last}. Rows must be in ascending stop_sequence order."
            )
        },
        "Order the stop_times.txt rows by ascending trip_id and stop_sequence.",
    );
    let mut d = std::collections::BTreeMap::new();
    d.insert("curr_stop".to_string(), cur_stop.to_string());
    d.insert("prev_stop".to_string(), prev_stop.to_string());
    d.insert("curr_seq".to_string(), seq.to_string());
    d.insert("prev_seq".to_string(), last.to_string());
    n.details = Some(d.into());
    n
}

impl StChunk {
    /// Merges the `other` chunk, which occurs LATER in the file, into this chunk.
    ///
    /// Two remaps are required: `stop_id` and trip indices are produced per chunk, but
    /// `CompactStopTime.stop_idx` and `row_trip` carry these numbers in the BODY.
    /// Both are translated from `other`'s tables to this chunk's tables.
    ///
    /// Because chunk boundaries are set at TRIP CHANGES, a normal feed does not split one trip.
    /// If it does (the same trip's rows are scattered in the file), the `STM_036` order check is
    /// redone across the boundary: the result must not depend on where the file was cut.
    #[cfg(feature = "parallel")]
    fn merge(&mut self, mut other: StChunk, file: &str) {
        self.time_groups.merge(std::mem::take(&mut other.time_groups));
        // ARC_033: line number uses min-merge, count is summed (`Rfc4180Acc::merge`).
        self.rfc.merge(&other.rfc);
        self.unclosed |= other.unclosed;
        // ── stop_id intern: local index → global index ───────────────────────────
        let mut stop_remap: Vec<u32> = Vec::with_capacity(other.stop_intern.len());
        for sid in other.stop_intern {
            let next = self.stop_intern.len() as u32;
            let gidx = *self.stop_id_to_idx.entry(sid.clone()).or_insert_with(|| {
                self.stop_intern.push(sid);
                next
            });
            stop_remap.push(gidx);
        }

        // ── trip indices: local → global (through TripAgg.idx) ──────────────────
        let mut trip_remap: Vec<u32> = vec![u32::MAX; other.trips_agg.len()];
        // Walk local idx order: `idx` assignment order = first-seen order.
        let mut others: Vec<(SmolStr, TripAgg)> = other.trips_agg.into_iter().collect();
        others.sort_unstable_by_key(|(_, a)| a.idx);
        // Trips that go on in `other` with a stop_sequence: their order check is not finished.
        let mut resumed: FxHashMap<u32, (SmolStr, (u32, u32, bool))> = FxHashMap::default();
        for (tid, mut agg) in others {
            let local = agg.idx as usize;
            let next = self.trips_agg.len() as u32;
            if let Some(&global) = stop_remap.get(agg.last_stop as usize) {
                agg.last_stop = global;
            }
            match self.trips_agg.get_mut(&tid) {
                Some(cur) => {
                    if agg.last_seq != u32::MAX {
                        if cur.last_seq == u32::MAX {
                            cur.last_seq = agg.last_seq;
                            cur.last_stop = agg.last_stop;
                            cur.unsorted_fired = agg.unsorted_fired;
                        } else {
                            let state = (agg.last_seq, agg.last_stop, agg.unsorted_fired);
                            resumed.insert(agg.idx, (tid.clone(), state));
                        }
                    }
                    cur.continuous |= agg.continuous;
                    cur.first_line = cur.first_line.min(agg.first_line);
                    if local < trip_remap.len() {
                        trip_remap[local] = cur.idx;
                    }
                }
                None => {
                    let mut moved = agg;
                    moved.idx = next;
                    self.trips_agg.insert(tid, moved);
                    if local < trip_remap.len() {
                        trip_remap[local] = next;
                    }
                }
            }
        }

        // ── STM_036 across the boundary ─────────────────────────────────────────
        // A trip is reported once, at its first row that does not increase. `other` started
        // counting afresh, so only its first row has to be compared with the rows seen so far:
        // if that one increases, its own check stands.
        if !resumed.is_empty() {
            let mut first_rows = Vec::new();
            let mut dropped: FxHashSet<SmolStr> = FxHashSet::default();
            for (row, t) in other.all_rows.iter().zip(&other.row_trip) {
                if resumed.is_empty() {
                    break;
                }
                if row.sequence == u32::MAX {
                    continue;
                }
                if let Some((tid, state)) = resumed.remove(t) {
                    let stop = stop_remap
                        .get(row.stop_idx as usize)
                        .map(|&i| self.stop_intern[i as usize].clone())
                        .unwrap_or_default();
                    first_rows.push((tid, state, row.sequence, stop, row.line as u64));
                }
            }
            // Rows without a trip_id are not stored.
            for (tid, state) in resumed.into_values() {
                if let Some((seq, stop, line)) = other.blank_trip_first.take() {
                    first_rows.push((tid, state, seq, stop, line));
                }
            }
            let mut found = Vec::new();
            for (tid, state, seq, stop, line) in first_rows {
                let Some(cur) = self.trips_agg.get_mut(&tid) else {
                    continue;
                };
                if cur.unsorted_fired {
                    dropped.insert(tid);
                } else if seq <= cur.last_seq {
                    let prev_stop = self
                        .stop_intern
                        .get(cur.last_stop as usize)
                        .cloned()
                        .unwrap_or_default();
                    let notice = stm036_notice(
                        &mut self.counter,
                        file,
                        &tid,
                        (seq, &stop),
                        (cur.last_seq, &prev_stop),
                        line,
                    );
                    found.push((notice, (tid.clone(), cur.last_seq, seq, line)));
                    cur.unsorted_fired = true;
                    dropped.insert(tid);
                } else {
                    (cur.last_seq, cur.last_stop, cur.unsorted_fired) = state;
                }
            }
            other.notices.retain(|n| {
                n.rule_id != "STM_036" || !dropped.contains(n.entity_id.as_deref().unwrap_or(""))
            });
            other.unsorted_seq_trips.retain(|(tid, ..)| !dropped.contains(tid));
            for (notice, trip) in found {
                other.notices.push(notice);
                other.unsorted_seq_trips.push(trip);
            }
            other.unsorted_seq_trips.sort_by_key(|&(.., line)| line);
            other.notices.sort_by_key(|n| n.line);
        }

        // ── move the body, translate indices ────────────────────────────────────
        self.all_rows.reserve(other.all_rows.len());
        for mut row in other.all_rows {
            if row.stop_idx != u32::MAX {
                row.stop_idx = stop_remap[row.stop_idx as usize];
            }
            self.all_rows.push(row);
        }
        self.row_trip.reserve(other.row_trip.len());
        for t in other.row_trip {
            self.row_trip.push(if (t as usize) < trip_remap.len() {
                trip_remap[t as usize]
            } else {
                t
            });
        }

        // ── aggregatable / mergeable state ──────────────────────────────────────
        // arc021: "ONCE per file". If this chunk already fired it, drop `other`'s—
        // filter BEFORE extend, otherwise we would also delete our own notice.
        let mut incoming = other.notices;
        if self.arc021_fired {
            incoming.retain(|n| n.rule_id != "ARC_021");
        }
        if self.arc030_fired {
            incoming.retain(|n| n.rule_id != "ARC_030");
        }
        self.notices.extend(incoming);
        self.stm018_pending.extend(other.stm018_pending);
        self.stm019_pending.extend(other.stm019_pending);
        self.stm018_dropped += other.stm018_dropped;
        self.stm019_dropped += other.stm019_dropped;
        compact_row_pending(&mut self.stm018_pending, &mut self.stm018_dropped);
        compact_row_pending(&mut self.stm019_pending, &mut self.stm019_dropped);
        self.arc021_fired |= other.arc021_fired;
        self.arc030_fired |= other.arc030_fired;
        self.counter += other.counter;
        self.trip_id_cache.extend(other.trip_id_cache);
        self.stop_headsigns.merge(other.stop_headsigns);
        self.flex_map.extend(other.flex_map);
        self.boarding_restrictions
            .extend(other.boarding_restrictions);
        for (sid, line) in other.stop_first_line {
            self.stop_first_line
                .entry(sid)
                .and_modify(|l| *l = (*l).min(line))
                .or_insert(line);
        }
        self.total_rows += other.total_rows;
        self.unsorted_seq_trips.extend(other.unsorted_seq_trips);
        self.stm050_empty += other.stm050_empty;
        self.stm050_examples.extend(other.stm050_examples);
        self.stm050_examples.sort_by_key(|(line, _)| *line);
        self.stm050_examples.truncate(STM050_EXAMPLES);
        self.dq016.merge(other.dq016);
        self.arc037.merge(other.arc037);
        self.arc032.merge(other.arc032);
    }
}

/// `HH:MM:SS` or `H:MM:SS` in seconds; `None` for anything else, also if `parse_gtfs_time_raw`
/// accepts it.
#[inline]
fn plain_time(raw: &[u8]) -> Option<u32> {
    let two = |tens: u8, ones: u8| {
        let (tens, ones) = (tens.wrapping_sub(b'0'), ones.wrapping_sub(b'0'));
        (tens <= 9 && ones <= 9).then_some(u32::from(tens) * 10 + u32::from(ones))
    };
    let (hour, rest) = match raw {
        [a, b, rest @ ..] if raw.len() == 8 => (two(*a, *b)?, rest),
        [b, rest @ ..] if raw.len() == 7 => (two(b'0', *b)?, rest),
        _ => return None,
    };
    let [b':', m1, m2, b':', s1, s2] = *rest else { return None };
    let (minute, second) = (two(m1, m2)?, two(s1, s2)?);
    (minute < 60 && second < 60).then_some(hour * 3600 + minute * 60 + second)
}

/// The f64 that `str::parse` gives, for a number of at most 15 digits: both the digits and the
/// power of ten are exact in an f64, so the division is the only rounding.
#[inline]
pub(super) fn plain_decimal(raw: &[u8]) -> Option<f64> {
    const POWERS: [f64; 16] = [
        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
    ];
    if raw.len() > 16 || !raw.first()?.is_ascii_digit() {
        return None;
    }
    let (mut value, mut digits, mut decimals, mut point) = (0u64, 0, 0, false);
    for &b in raw {
        if b == b'.' && !point {
            point = true;
            continue;
        }
        let digit = b.wrapping_sub(b'0');
        if digit > 9 {
            return None;
        }
        value = value * 10 + u64::from(digit);
        digits += 1;
        decimals += usize::from(point);
    }
    (digits <= 15).then(|| value as f64 / POWERS[decimals])
}

/// What the row loop needs to know about the file.
struct RowSource<'a> {
    file: &'a RawFile,
    cols: &'a Cols,
    has_flex_cols: bool,
}

/// Reads plain rows straight from the bytes into a `StChunk`, for rows on which no check has
/// anything to report. It must leave the chunk as the row handler would.
#[derive(Default)]
struct PlainRows {
    /// Trip of the last rows and its state, written back by `end_run`.
    run: Option<(SmolStr, TripAgg)>,
    run_start: usize,
    /// Where the run before this one starts: trips often share their stops, so its stops are
    /// tried before the lookup.
    previous_start: usize,
    /// By stop index: `stop_first_line` has the stop.
    stop_seen: Vec<bool>,
    taken: usize,
    refused: usize,
}

impl PlainRows {
    /// False when most rows are refused; trying them first would only cost time.
    #[inline]
    fn pays_off(&self) -> bool {
        self.refused < 64 || self.refused < self.taken / 8
    }

    /// The row handler looks the trip up itself, so this comes before every row given to it.
    fn end_run(&mut self, st: &mut StChunk) {
        if let Some((trip, agg)) = self.run.take() {
            if let Some(slot) = st.trips_agg.get_mut(&trip) {
                *slot = agg;
            }
        }
    }

    /// Stores the row and returns true, or returns false and leaves the row to the row handler;
    /// then no result has changed.
    #[inline]
    fn take(&mut self, st: &mut StChunk, buf: &[u8], row: &PlainLine, src: &RowSource<'_>, line: u64) -> bool {
        let taken = self.store(st, buf, row, src, line).is_some();
        if taken {
            self.taken += 1;
        } else {
            self.refused += 1;
        }
        taken
    }

    #[inline]
    fn store(&mut self, st: &mut StChunk, buf: &[u8], row: &PlainLine, src: &RowSource<'_>, line: u64) -> Option<()> {
        let cols = src.cols;
        let get = |col| row.value(buf, col);
        // A plain row is ASCII, so these conversions do not fail.
        let trip = std::str::from_utf8(get(cols.trip_id)).ok()?;
        let stop = std::str::from_utf8(get(cols.stop_id)).ok()?;
        let headsign = std::str::from_utf8(get(cols.stop_headsign)).ok()?;
        if trip.is_empty() || stop.is_empty() {
            return None;
        }
        // STM_042
        if headsign.bytes().any(|b| matches!(b, b'!' | b'$' | b'%' | b'\\' | b'*' | b'=' | b'_')) {
            return None;
        }
        // Digits only, so the row is not a repeated header either (ARC_034).
        let sequence = get(cols.stop_sequence);
        if sequence.is_empty() || sequence.len() > 9 || !sequence.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let sequence = sequence.iter().fold(0, |n, b| n * 10 + u32::from(b - b'0'));

        let choice = |col| match get(col) {
            [] => Some(None),
            [b @ b'0'..=b'3'] => Some(Some(u32::from(b - b'0'))),
            _ => None,
        };
        let pickup = choice(cols.pickup_type)?;
        let drop_off = choice(cols.drop_off_type)?;
        let continuous = [choice(cols.continuous_pickup)?, choice(cols.continuous_drop_off)?];
        // STM_059
        if st.has_booking_rules && (pickup == Some(2) || drop_off == Some(2)) {
            return None;
        }
        let flex = [
            cols.start_pickup_drop_off_window,
            cols.end_pickup_drop_off_window,
            cols.location_id,
            cols.location_group_id,
            cols.pickup_booking_rule_id,
            cols.drop_off_booking_rule_id,
        ];
        if src.has_flex_cols && flex.into_iter().any(|col| !get(col).is_empty()) {
            return None;
        }

        // Both times or none (STM_034).
        let (arrival, departure) = (get(cols.arrival_time), get(cols.departure_time));
        let times = match (arrival, departure) {
            ([], []) => None,
            _ if arrival == departure => plain_time(arrival).map(|t| Some((t, t)))?,
            _ => Some((plain_time(arrival)?, plain_time(departure)?)),
        };
        let mut empty_timepoint = false;
        match get(cols.timepoint) {
            b"0" => {}
            // STM_047
            b"1" if times.is_some() => {}
            // STM_050 counts these rows and describes the first ones.
            [] => {
                empty_timepoint = cols.timepoint.is_some() && times.is_some();
                if empty_timepoint && st.stm050_examples.len() < STM050_EXAMPLES {
                    return None;
                }
            }
            _ => return None,
        }
        let distance = match get(cols.shape_dist_traveled) {
            [] => f32::NAN,
            raw => {
                let value = match plain_decimal(raw) {
                    Some(value) => value,
                    None => std::str::from_utf8(raw).ok()?.parse::<f64>().ok()?,
                };
                // STM_030
                if value < 0.0 {
                    return None;
                }
                value as f32
            }
        };

        // STM_036: a row that does not increase is reported once per trip.
        let falls = |agg: &TripAgg| {
            !agg.unsorted_fired && agg.last_seq != u32::MAX && sequence <= agg.last_seq
        };
        match &self.run {
            Some((current, agg)) if current == trip => {
                if falls(agg) {
                    return None;
                }
                st.time_groups.rows += 1;
            }
            _ => {
                self.end_run(st);
                if st.trips_agg.get(trip).is_some_and(falls) {
                    return None;
                }
                let trip = intern_smolstr(trip, &mut st.trip_id_cache);
                let next = st.trips_agg.len() as u32;
                let agg = *st.trips_agg.entry(trip.clone()).or_insert_with(|| TripAgg::new(line, next));
                st.time_groups.row(&trip);
                self.previous_start = self.run_start;
                self.run_start = st.all_rows.len();
                self.run = Some((trip, agg));
            }
        }
        let (_, agg) = self.run.as_mut()?;

        let guess = st
            .all_rows
            .get(self.previous_start + (st.all_rows.len() - self.run_start))
            .map(|row| row.stop_idx)
            .filter(|&i| st.stop_intern.get(i as usize).is_some_and(|id| id == stop));
        let stop_idx = match guess.or_else(|| st.stop_id_to_idx.get(stop).copied()) {
            Some(i) => i,
            None => {
                let i = st.stop_intern.len() as u32;
                let id = SmolStr::new(stop);
                st.stop_id_to_idx.insert(id.clone(), i);
                st.stop_intern.push(id);
                i
            }
        };
        if self.stop_seen.get(stop_idx as usize) != Some(&true) {
            st.stop_first_line.entry(st.stop_intern[stop_idx as usize].clone()).or_insert(line);
            self.stop_seen.resize(st.stop_intern.len(), false);
            self.stop_seen[stop_idx as usize] = true;
        }

        if !agg.unsorted_fired {
            agg.last_seq = sequence;
            agg.last_stop = stop_idx;
        }
        agg.continuous |= continuous.iter().any(|c| matches!(c, Some(0 | 2 | 3)));
        st.stm050_empty += u32::from(empty_timepoint);
        st.total_rows += 1;
        if !headsign.is_empty() {
            st.stop_headsigns.insert(line as u32, &SmolStr::new(headsign));
        }
        let restriction = boarding_restriction_bits(pickup, drop_off);
        if restriction != 0 {
            st.boarding_restrictions.insert(line as u32, restriction);
        }
        let (arrival_secs, departure_secs) = times.unwrap_or((u32::MAX, u32::MAX));
        st.row_trip.push(agg.idx);
        st.all_rows.push(CompactStopTime {
            stop_idx,
            arrival_secs,
            departure_secs,
            sequence,
            dist_f32: distance,
            line: line as u32,
        });
        Some(())
    }
}

/// Reads the rows of `rdr` into `st`: plain ones with `PlainRows`, the others with `process`.
/// `first_line` is the file line that `rdr` starts on; `has_header`: its first row is the header.
fn read_rows<R: Read>(
    rdr: &mut ZipCsvReader<R>,
    st: &mut StChunk,
    src: &RowSource<'_>,
    first_line: u64,
    mut has_header: bool,
    process: impl Fn(&mut StChunk, &[Cow<'_, str>], u64),
) {
    let columns = src.file.headers.len();
    let mut fields: Vec<Vec<u8>> = Vec::with_capacity(columns + 1);
    let mut plain = PlainRows::default();
    loop {
        if !has_header && plain.pays_off() {
            if let Some(row) = rdr.plain_line::<false>(columns) {
                if plain.take(st, &rdr.buf, &row, src, first_line + rdr.lines_read) {
                    rdr.take_plain_line(&row);
                    continue;
                }
            } else {
                plain.refused += 1;
            }
        }
        plain.end_run(st);
        if !rdr.next_record(&mut fields) {
            break;
        }
        if fields.len() == 1 && fields[0].is_empty() {
            continue;
        }
        if has_header {
            has_header = false;
            continue;
        }
        let line = first_line + rdr.line() - 1;
        let row: Vec<Cow<'_, str>> = fields.iter().map(|f| String::from_utf8_lossy(f)).collect();
        st.unclosed |= rdr.unclosed;
        if let Some((k, ex, col)) = rdr.rfc.take() {
            st.rfc.observe(line, k, &ex, col);
            st.rfc.attach_row(line, &row, &src.file.headers, &src.file.name);
        }
        process(st, &row, line);
    }
}

/// `has_booking_rules`: does the feed contain `booking_rules.txt`? `STM_059` depends on this gate.
/// Writing a booking rule ID when the file is absent breaks the FK (`BKR_017`), so the recommendation
/// cannot apply and the rule must stay silent.
pub fn validate_stop_times(
    file: &RawFile,
    zip_bytes: Option<crate::gtfszip::ZipInput<'_>>,
    has_booking_rules: bool,
) -> (StopTimesIndex, Vec<gtfs_core::Notice>) {
    validate_stop_times_with_limits(file, zip_bytes, has_booking_rules, None, None)
}

pub fn validate_stop_times_with_limits(
    file: &RawFile,
    zip_bytes: Option<crate::gtfszip::ZipInput<'_>>,
    has_booking_rules: bool,
    max_data_rows: Option<usize>,
    stream_budget: Option<&mut StreamBudget>,
) -> (StopTimesIndex, Vec<gtfs_core::Notice>) {
    validate_stop_times_with_limits_and_trip_stop_set(
        file,
        zip_bytes,
        has_booking_rules,
        max_data_rows,
        stream_budget,
        true,
    )
}

pub fn validate_stop_times_with_limits_and_trip_stop_set(
    file: &RawFile,
    mut zip_bytes: Option<crate::gtfszip::ZipInput<'_>>,
    has_booking_rules: bool,
    max_data_rows: Option<usize>,
    mut stream_budget: Option<&mut StreamBudget>,
    build_trip_stop_set: bool,
) -> (StopTimesIndex, Vec<gtfs_core::Notice>) {
    let mut st = StChunk {
        has_booking_rules,
        ..StChunk::default()
    };
    let cols = Cols::from_headers(&file.headers);
    let has_trip_id_col = cols.trip_id.is_some();
    let has_stop_sequence_col = cols.stop_sequence.is_some();
    let has_stop_id_col = cols.stop_id.is_some();
    // B1: if the feed has no Flex columns, skip all per-row Flex work.
    // Output is exactly the same: get_col always returns "" → STM_037-041 empty/false, 6 fields None.
    let has_flex_cols = cols.start_pickup_drop_off_window.is_some()
        || cols.end_pickup_drop_off_window.is_some()
        || cols.location_id.is_some()
        || cols.location_group_id.is_some()
        || cols.pickup_booking_rule_id.is_some()
        || cols.drop_off_booking_rule_id.is_some();
    let source = RowSource { file, cols: &cols, has_flex_cols };
    // Intern cache: one Arc allocation per unique long (>22-byte) trip_id.
    // #38: stop_id intern table (u32 index instead of SmolStr → 4B stop field in CompactStopTime).
    // #38: side maps—keyed by CSV line (independent of sorting/permutation).
    // OOM/perf: ALL trip_id-keyed per-trip state in one map (TripAgg) → 1–2 hashmap ops per row
    // instead of ~8. Output sets (trip_id_set/trip_first_line/trip_stop_set/continuous_trips/trips)
    // are DERIVED from here in the finalize pass → StopTimesIndex shape and BEHAVIOR unchanged.
    // STM_050: empty-timepoint row count. NOT one notice per row (millions on large feeds → browser OOM,
    // see Kocaeli 2.4M); emit ONE feed-level summary at loop end.
    // OOM/perf (Stage 1b): NO per-trip Vec. All rows (tagged with trip_idx) are collected in one flat
    // buffer during file processing; finalize groups them by trip with counting-placement.
    // #15 W1: untagged CompactStopTime + parallel row_trip → in-place permutation during finalize
    // (a second full Vec<CompactStopTime> is NEVER allocated).
    // Avoid log₂(N) realloc/memcpy in the flat buffer: estimate row count from raw text.
    // A stop_times row is typically ≥~40 bytes → use a conservative
    // lower-bound divisor. CAPACITY ONLY; element values/order are unaffected.
    if let Some(text) = &file.raw_text {
        // #15: old text.len()/40 assumed 40B/row; VBB is actually ~71B/row → ~1.78x
        // EXCESS capacity (~454 MB free). Newline count gives an almost exact row count
        // (header + possible embedded newline = small UPPER estimate, safe; no realloc).
        // shrink_to_fit YAPILMAZ (1GB canliyken yeni buffer = transient peak/OOM).
        let est = text.bytes().filter(|&b| b == b'\n').count();
        st.all_rows.reserve(est);
        st.row_trip.reserve(est);
    } else if let Some(zb) = zip_bytes {
        // ZIP central-directory sizes are attacker-controlled metadata. Do not use
        // them as a Vec capacity hint; on wasm count the real lines instead (see
        // PRECOUNT_ZIP_ROWS), elsewhere grow from observed rows.
        if PRECOUNT_ZIP_ROWS {
            let limit = stream_budget
                .as_ref()
                .map(|budget| budget.limit())
                .unwrap_or(stream_byte_limit(max_data_rows));
            let name = file.zip_entry_name.as_deref().unwrap_or(&file.name);
            match (count_zip_entry_lines(zb, name, limit), stream_budget.as_mut()) {
                (Ok(lines), _) => {
                    let est = max_data_rows.map_or(lines, |m| lines.min(m.saturating_add(1)));
                    st.all_rows.reserve_exact(est);
                    st.row_trip.reserve_exact(est);
                }
                // Known before a single row is read: damaged data can give millions of findings,
                // more than the browser has memory for. Validation ends with a fatal error.
                (Err(Some(damage)), Some(budget)) => {
                    budget.mark_unread(&file.name, Some(&damage));
                    zip_bytes = None;
                }
                _ => {}
            }
        }
    }

    let mut stream_truncated = false;
    {
        // Row handler—called from both stream (raw_text) and rows paths.
        // All mutable state is captured by the closure (notices, counter, index, caches).
        let process = |st: &mut StChunk, row: &[Cow<'_, str>], line: u64| {
            // ── Carried file/row-level notices (from K1)—NO missing data ──
            // ARC_012: inconsistent column count.
            if let Some((msg, tip, observed, is_info, cause)) =
                crate::k1_parse::arc012_check(&file.name, line, row, &file.headers)
            {
                let mut n = make_k2_notice(
                    &mut st.counter,
                    "ARC_012",
                    EntityType::File,
                    Some(file.name.clone()),
                    None,
                    &file.name,
                    Some(line),
                    None,
                    Some(observed),
                    None,
                    msg,
                    tip,
                );
                n.details = cause;
                if is_info {
                    n.severity = Severity::Bilgi;
                }
                st.notices.push(n);
            }

            // ARC_034: repeated header → do NOT notice + index. K1 streams this file and reads only
            // the header; if the check stays there, it never runs here (#181).
            if crate::k1_parse::arc034_is_header_repeat(row, &file.headers) {
                st.notices.push(make_k2_notice(
                    &mut st.counter, "ARC_034", EntityType::File, Some(file.name.clone()),
                    None, &file.name, Some(line), None, None, None,
                    format!("'{}' line {line} repeats the header row — it is read as data.", file.name),
                    "Remove the repeated header row in the middle of the file; it usually comes from two files being concatenated.",
                ));
                return;
            }

            // Most rows cannot trigger any of the character checks below.
            let plain = is_plain_row(row);

            // ARC_018: completely empty row → do NOT notice + index (same continue as K1).
            if !plain && row.iter().all(|v| v.trim().is_empty()) {
                st.notices.push(make_k2_notice(
                    &mut st.counter,
                    "ARC_018",
                    EntityType::File,
                    Some(file.name.clone()),
                    None,
                    &file.name,
                    Some(line),
                    None,
                    None,
                    None,
                    format!("'{}' line {line} is completely empty.", file.name),
                    "Remove empty rows from the file.",
                ));
                return;
            }

            // ARC_021: non-printable/problematic character—once per file.
            if !plain && !st.arc021_fired {
                if let Some(cp) = crate::k1_parse::arc021_bad_char(row.iter().map(|v| v.as_ref())) {
                    st.arc021_fired = true;
                    let mut arc021 = make_k2_notice(
                        &mut st.counter,
                        "ARC_021",
                        EntityType::File,
                        Some(file.name.clone()),
                        None,
                        &file.name,
                        Some(line),
                        None,
                        Some(format!("U+{cp:04X}")),
                        None,
                        crate::k1_parse::arc021_message(&file.name, cp),
                        crate::k1_parse::ARC021_REMEDIATION,
                    );
                    crate::k1_parse::add_arc021_context(&mut arc021, &file.headers, row.iter().map(|v| v.as_ref()));
                    st.notices.push(arc021);
                }
            }

            // ARC_030: tab/newline in a field value—once per file.
            if !plain && !st.arc030_fired {
                if let Some(cp) =
                    crate::k1_parse::arc030_bad_whitespace(row.iter().map(|v| v.as_ref()))
                {
                    st.arc030_fired = true;
                    let mut arc030 = make_k2_notice(
                        &mut st.counter,
                        "ARC_030",
                        EntityType::File,
                        Some(file.name.clone()),
                        None,
                        &file.name,
                        Some(line),
                        None,
                        Some(format!("U+{cp:04X}")),
                        None,
                        crate::k1_parse::arc030_message(&file.name, cp),
                        crate::k1_parse::ARC030_REMEDIATION,
                    );
                    crate::k1_parse::add_arc030_context(&mut arc030, &file.headers, row.iter().map(|v| v.as_ref()));
                    st.notices.push(arc030);
                }
            }

            // DQ_016: leading/trailing whitespace in values.
            // DQ_016: file-level accumulation; ONE summary after the emit loop (prevents an explosion).
            if !plain {
                st.dq016
                    .observe(line, row.iter().map(|v| v.as_ref()), &file.headers);
                st.arc037
                    .observe(line, row.iter().map(|v| v.as_ref()), &file.headers);
                st.arc032
                    .observe(line, row.iter().map(|v| v.as_ref()), &file.headers);
            }

            // ── Existing STM_* validations + index ──
            let trip_id_raw = get_col_raw(row, cols.trip_id);
            let trip_id = intern_smolstr(trip_id_raw, &mut st.trip_id_cache);
            // entity_id is only materialized when a notice is actually pushed
            let eid = || (!trip_id.is_empty()).then(|| trip_id.to_string());

            // STM_046: trip_id required (if the column is absent, ARC_025 takes over → skip).
            // Its planner context (stop, sequence, times) is added once stop_time_details exists.
            let stm046_at = (trip_id.is_empty() && has_trip_id_col).then_some(st.notices.len());
            if trip_id.is_empty() && has_trip_id_col {
                st.notices.push(make_k2_notice(
                    &mut st.counter,
                    "STM_046",
                    EntityType::Trip,
                    None,
                    None,
                    &file.name,
                    Some(line),
                    Some("trip_id"),
                    Some(String::new()),
                    None,
                    "trip_id is required.".to_string(),
                    "Enter a valid trip_id on every stop_times row.",
                ));
            }

            // STM_005: stop_sequence required
            let seq_raw = get_col(row, cols.stop_sequence);
            let stop_sequence = match parse_u32_raw(seq_raw, "stop_sequence") {
                Ok(v) => {
                    if v.is_none() && has_stop_sequence_col {
                        st.notices.push(make_k2_notice(
                            &mut st.counter,
                            "STM_005",
                            EntityType::Trip,
                            eid(),
                            None,
                            &file.name,
                            Some(line),
                            Some("stop_sequence"),
                            Some(String::new()),
                            None,
                            "stop_sequence is required.".to_string(),
                            "Enter stop_sequence as a non-negative integer.",
                        ));
                    }
                    v
                }
                Err(err) => {
                    st.notices.push(make_k2_notice(
                        &mut st.counter,
                        "STM_005",
                        EntityType::Trip,
                        eid(),
                        None,
                        &file.name,
                        Some(line),
                        Some("stop_sequence"),
                        Some(seq_raw.to_string()),
                        None,
                        err,
                        "Enter stop_sequence as a non-negative integer.",
                    ));
                    None
                }
            };

            // STM_036: per-trip ordering tracking. STM_032 (duplicate seq) moved to post-finalize.
            let mut advance_last_stop = false;
            // `u32::MAX` stands for "no number" in `last_seq` and in the stored rows, so a row with
            // that value cannot take part; else the result depends on where the file is cut.
            if let Some(seq) = stop_sequence.filter(|&seq| seq != u32::MAX) {
                let cur_stop = get_col_raw(row, cols.stop_id);
                if trip_id.is_empty() && st.blank_trip_first.is_none() {
                    st.blank_trip_first = Some((seq, SmolStr::new(cur_stop), line));
                }
                let next_idx = st.trips_agg.len() as u32;
                let agg = st
                    .trips_agg
                    .entry(trip_id.clone())
                    .or_insert_with(|| TripAgg::new(line, next_idx));
                // STM_036 (a) subcase: file row order does not match stop_sequence order.
                // ONE firing per trip—the MD unsorted_stop_times parity depends on this.
                // (b) subcase (scattered rows) is in K6, using the finalized index.
                if !agg.unsorted_fired {
                    if agg.last_seq != u32::MAX {
                        let last = agg.last_seq;
                        // ⚠️ `<=`, NOT `<`. Spec: *"The values must increase along the trip"*—
                        // an EQUAL value does not increase either. Measured in the 2026-08-06 corpus
                        // run (mdb-1229): all rows of 24 trips contain `stop_sequence=0`; order
                        // neither decreases nor is scattered, it is always EQUAL. The old `seq < last`
                        // condition entered neither branch → STM_036 was silent, while MD reported
                        // `unsorted_stop_times` = 24.
                        // ⚠️ Does NOT OVERLAP `STM_032` (duplicate stop_sequence): that says per ROW
                        // "this value repeats" (exactly MD `duplicate_key`, 170,885),
                        // while this says per TRIP "rows are not ordered". MD also emits them as
                        // separate notices.
                        if seq <= last {
                            // A row with a smaller stop_sequence was written AFTER a row with a larger
                            // sequence → the file is not in ascending order. The message is stop-focused:
                            // which stop was written after which stop. prev_stop = the stop of the row
                            // that set the max.
                            let prev_stop = st
                                .stop_intern
                                .get(agg.last_stop as usize)
                                .map(SmolStr::as_str)
                                .unwrap_or("")
                                .to_string();
                            let n = stm036_notice(
                                &mut st.counter, &file.name, &trip_id,
                                (seq, cur_stop), (last, &prev_stop), line,
                            );
                            st.notices.push(n);
                            agg.unsorted_fired = true;
                            st.unsorted_seq_trips
                                .push((trip_id.clone(), last, seq, line));
                        } else if seq > last {
                            agg.last_seq = seq;
                            advance_last_stop = true;
                        }
                    } else {
                        agg.last_seq = seq;
                        advance_last_stop = true;
                    }
                }
            } // if let Some(seq)

            // STM_006: stop_id conditionally required (if the column is absent, ARC_025 takes over → skip).
            // Spec: "Required if stop_times.location_group_id AND stop_times.location_id are NOT
            // defined. Forbidden if ... are defined." Thus a Flex row may carry location_id or
            // location_group_id instead of stop_id and this is VALID. Without the guard, every
            // Flex row received a CRITICAL STM_006.
            let raw_stop = get_col_raw(row, cols.stop_id);
            let location_id_raw = get_col_raw(row, cols.location_id);
            let location_group_id_raw = get_col_raw(row, cols.location_group_id);
            let pickup_booking_rule_raw = get_col_raw(row, cols.pickup_booking_rule_id);
            let drop_off_booking_rule_raw = get_col_raw(row, cols.drop_off_booking_rule_id);
            let has_flex_location =
                !location_id_raw.is_empty() || !location_group_id_raw.is_empty();
            if raw_stop.is_empty() && !has_flex_location && has_stop_id_col {
                st.notices.push(make_k2_notice(
                    &mut st.counter,
                    "STM_006",
                    EntityType::Trip,
                    eid(),
                    None,
                    &file.name,
                    Some(line),
                    Some("stop_id"),
                    Some(String::new()),
                    None,
                    "stop_id is required.".to_string(),
                    "Fill in the stop_id field.",
                ));
            }
            // stop intern: raw_stop → u32 indeks (CompactStopTime.stop_idx)
            let stop_idx: u32 = if raw_stop.is_empty() {
                u32::MAX
            } else if let Some(&i) = st.stop_id_to_idx.get(raw_stop) {
                i
            } else {
                let i = st.stop_intern.len() as u32;
                let ss = SmolStr::new(raw_stop);
                st.stop_id_to_idx.insert(ss.clone(), i);
                st.stop_intern.push(ss);
                i
            };

            // For valid trips, leave the `last_stop` write to the single TripAgg access below;
            // this remains here to preserve existing behavior for an empty trip_id.
            if advance_last_stop && trip_id.is_empty() {
                if let Some(agg) = st.trips_agg.get_mut(&trip_id) {
                    agg.last_stop = stop_idx;
                }
            }

            // arrival_time
            st.time_groups.row(&trip_id);
            let arr_raw = get_col(row, cols.arrival_time);
            // `arr_malformed`: field PRESENT but could not be parsed. If placed in the same bucket
            // as `None`, rules claiming "value absent" (STM_015/016) would speak about a populated
            // field—see TIME_MALFORMED.
            let mut arr_malformed = false;
            let arrival_time = match parse_gtfs_time_raw(arr_raw, "arrival_time") {
                Ok(v) => v,
                Err(_) => {
                    st.time_groups.add(0, &trip_id, line, arr_raw);
                    arr_malformed = true;
                    None
                }
            };

            // departure_time
            let dep_raw = get_col(row, cols.departure_time);
            let mut dep_malformed = false;
            let departure_time = match parse_gtfs_time_raw(dep_raw, "departure_time") {
                Ok(v) => v,
                Err(_) => {
                    st.time_groups.add(1, &trip_id, line, dep_raw);
                    dep_malformed = true;
                    None
                }
            };

            // STM_007 (departure_time >= arrival_time) moved to K6: normalized service-day data
            // plus route/direction/service context is available there, eliminating midnight (00:xx
            // departure) false positives. See k6_analytics.rs.

            // STM_009: pickup_type 0-3
            let pickup_type_raw = get_col(row, cols.pickup_type);
            let drop_off_type_raw = get_col(row, cols.drop_off_type);
            let stop_time_details = || {
                let mut details = std::collections::BTreeMap::new();
                if !raw_stop.is_empty() {
                    details.insert("stop_id".to_string(), raw_stop.to_string());
                }
                if let Some(sequence) = stop_sequence {
                    details.insert("stop_sequence".to_string(), sequence.to_string());
                }
                for (key, value) in [
                    ("arrival", get_col(row, cols.arrival_time)),
                    ("departure", get_col(row, cols.departure_time)),
                ] {
                    if !value.is_empty() {
                        details.insert(key.to_string(), value.to_string());
                    }
                }
                details
            };
            // STM_046 has no trip to name: the stop, sequence and times let the planner find the row.
            if let Some(at) = stm046_at {
                let details = stop_time_details();
                if !details.is_empty() {
                    if let Some(notice) = st.notices.get_mut(at).filter(|n| n.rule_id == "STM_046")
                    {
                        notice.details = Some(details.into());
                    }
                }
            }
            let pickup_notice_start = st.notices.len();
            let pickup_type = parse_pickup_dropoff_col(
                pickup_type_raw,
                &mut st.notices,
                &mut st.counter,
                "STM_009",
                "pickup_type",
                trip_id.as_str(),
                line,
                &file.name,
            );
            for notice in &mut st.notices[pickup_notice_start..] {
                if notice.rule_id == "STM_009" {
                    let details = stop_time_details();
                    if !details.is_empty() {
                        notice.details = Some(details.into());
                    }
                }
            }

            // STM_010: drop_off_type 0-3
            let dropoff_notice_start = st.notices.len();
            let drop_off_type = parse_pickup_dropoff_col(
                drop_off_type_raw,
                &mut st.notices,
                &mut st.counter,
                "STM_010",
                "drop_off_type",
                trip_id.as_str(),
                line,
                &file.name,
            );
            for notice in &mut st.notices[dropoff_notice_start..] {
                if notice.rule_id == "STM_010" {
                    let details = stop_time_details();
                    if !details.is_empty() {
                        notice.details = Some(details.into());
                    }
                }
            }

            // STM_018: continuous_pickup 0-3
            let continuous_pickup = parse_pickup_dropoff_col(
                get_col(row, cols.continuous_pickup),
                &mut st.stm018_pending,
                &mut st.counter,
                "STM_018",
                "continuous_pickup",
                trip_id.as_str(),
                line,
                &file.name,
            );
            compact_row_pending(&mut st.stm018_pending, &mut st.stm018_dropped);

            // STM_019: continuous_drop_off 0-3
            let continuous_drop_off = parse_pickup_dropoff_col(
                get_col(row, cols.continuous_drop_off),
                &mut st.stm019_pending,
                &mut st.counter,
                "STM_019",
                "continuous_drop_off",
                trip_id.as_str(),
                line,
                &file.name,
            );
            compact_row_pending(&mut st.stm019_pending, &mut st.stm019_dropped);

            // STM_022: timepoint 0 or 1
            let tp_raw = get_col(row, cols.timepoint);
            let timepoint_notice_start = st.notices.len();
            // STM_050: timepoint column exists in the feed but is empty on this row (MD missing_timepoint_value).
            // GTFS asks for it only on rows "with defined arrival or departure times", so a row without
            // a time is not counted.
            // Empty timepoint implicitly counts as 1 (exact) → approximate times appear falsely exact;
            // an explicit value is recommended. Count it NOT per row; emit one feed-level summary at
            // loop end (large-feed OOM prevention).
            if cols.timepoint.is_some()
                && tp_raw.trim().is_empty()
                && !(get_col(row, cols.arrival_time).is_empty()
                    && get_col(row, cols.departure_time).is_empty())
            {
                st.stm050_empty += 1;
                // Rows arrive in line order within a chunk: the first ones are the smallest.
                if st.stm050_examples.len() < STM050_EXAMPLES {
                    let mut details = stop_time_details();
                    if !trip_id.is_empty() {
                        details.insert("trip_id".to_string(), trip_id.to_string());
                    }
                    st.stm050_examples.push((line, details));
                }
            }
            let timepoint =
                match parse_u32_raw(tp_raw, "timepoint") {
                    Ok(v) => {
                        if let Some(val) = v {
                            if val > 1 {
                                st.notices.push(make_k2_notice(
                            &mut st.counter, "STM_022", EntityType::Trip, eid(),
                            None, &file.name, Some(line), Some("timepoint"),
                            Some(val.to_string()), Some("0 or 1".to_string()),
                            "timepoint must be 0 or 1.".to_string(),
                            "Set timepoint to 0 (approximate) or 1 (exact).",
                        ));
                            }
                        }
                        v
                    }
                    Err(err) => {
                        // A NON-NUMERIC value used to be silently dropped: an out-of-range number produced STM_022,
                        // while "abc" produced no finding. Two branches of the same fact → one rule (PTH_027 precedent).
                        st.notices.push(make_k2_notice(
                            &mut st.counter,
                            "STM_022",
                            EntityType::Trip,
                            eid(),
                            None,
                            &file.name,
                            Some(line),
                            Some("timepoint"),
                            Some(tp_raw.to_string()),
                            Some("0 or 1".to_string()),
                            err,
                            "Set timepoint to 0 (approximate) or 1 (exact).",
                        ));
                        None
                    }
                };
            // Planner context for STM_022, as for STM_009: the stop and its times on this row.
            for notice in &mut st.notices[timepoint_notice_start..] {
                if notice.rule_id == "STM_022" {
                    let details = stop_time_details();
                    if !details.is_empty() {
                        notice.details = Some(details.into());
                    }
                }
            }

            let stm034_start = st.notices.len();
            // STM_034: exactly one of arrival or departure time is defined.
            //
            // `None` can mean two things: the field is genuinely empty, or it is present but malformed.
            // We treat malformed values as present in the occupancy check below; STM_003/004 already
            // report the format violation. When `timepoint=1`, both fields are separate Spec
            // requirements; STM_047 reports the missing side and STM_034 is not emitted.
            if timepoint != Some(1) {
                match (
                    arrival_time.or(arr_malformed.then_some((0, 0, 0))),
                    departure_time.or(dep_malformed.then_some((0, 0, 0))),
                ) {
                    (Some(_), None) => {
                        st.notices.push(make_k2_notice(
                            &mut st.counter,
                            "STM_034",
                            EntityType::Trip,
                            eid(),
                            None,
                            &file.name,
                            Some(line),
                            Some("departure_time"),
                            None,
                            Some("non-empty".to_string()),
                            format!(
                                "The row of trip_id '{}' has arrival_time but no departure_time.",
                                trip_id
                            ),
                            "Fill in both arrival_time and departure_time together or leave both empty.",
                        ));
                    }
                    (None, Some(_)) => {
                        st.notices.push(make_k2_notice(
                            &mut st.counter,
                            "STM_034",
                            EntityType::Trip,
                            eid(),
                            None,
                            &file.name,
                            Some(line),
                            Some("arrival_time"),
                            None,
                            Some("non-empty".to_string()),
                            format!(
                                "The row of trip_id '{}' has departure_time but no arrival_time.",
                                trip_id
                            ),
                            "Fill in both arrival_time and departure_time together or leave both empty.",
                        ));
                    }
                    _ => {}
                }
            }
            // Planner context for STM_034, as for STM_009: the stop and its times on this row.
            for notice in &mut st.notices[stm034_start..] {
                if notice.rule_id == "STM_034" {
                    let details = stop_time_details();
                    if !details.is_empty() {
                        notice.details = Some(details.into());
                    }
                }
            }

            // STM_047: when timepoint=1, arrival_time and departure_time are each required separately.
            // Only genuinely empty fields count as missing; present-but-malformed values are reported
            // by STM_003/STM_004 and are not repeated here.
            if timepoint == Some(1) {
                let arrival_missing = arrival_time.is_none() && !arr_malformed;
                let departure_missing = departure_time.is_none() && !dep_malformed;
                let missing = match (arrival_missing, departure_missing) {
                    (true, true) => Some((
                        "arrival_time and departure_time are",
                        "arrival_time|departure_time",
                        "Provide the missing arrival_time and departure_time on exact time points (timepoint=1).",
                        "missing_both",
                    )),
                    (true, false) => Some((
                        "arrival_time is",
                        "arrival_time",
                        "Provide the missing arrival_time on exact time points (timepoint=1).",
                        "missing_arrival",
                    )),
                    (false, true) => Some((
                        "departure_time is",
                        "departure_time",
                        "Provide the missing departure_time on exact time points (timepoint=1).",
                        "missing_departure",
                    )),
                    (false, false) => None,
                };
                if let Some((missing_fields, field, remediation, message_variant)) = missing {
                    let mut notice = make_k2_notice(
                        &mut st.counter,
                        "STM_047",
                        EntityType::Trip,
                        eid(),
                        None,
                        &file.name,
                        Some(line),
                        Some(field),
                        Some(String::new()),
                        Some("non-empty".to_string()),
                        format!(
                            "The row of trip_id '{}' has timepoint=1 (exact time point) but {} missing.",
                            trip_id, missing_fields
                        ),
                        remediation,
                    );
                    // The row's stop and times; aggregate_stm047 turns them into the trip's examples.
                    let mut details = stop_time_details();
                    details.insert("message_variant".to_string(), message_variant.to_string());
                    // GTFS forbids both times on a row with a pickup/drop-off window.
                    if !get_col(row, cols.start_pickup_drop_off_window).is_empty()
                        || !get_col(row, cols.end_pickup_drop_off_window).is_empty()
                    {
                        details.insert("window".to_string(), "1".to_string());
                    }
                    notice.details = Some(details.into());
                    st.notices.push(notice);
                }
            }

            // shape_dist_traveled: non-negative
            let sdt_raw = get_col(row, cols.shape_dist_traveled);
            let distance_notice_start = st.notices.len();
            let shape_dist_traveled = match parse_f64_raw(sdt_raw, "shape_dist_traveled") {
                Ok(v) => {
                    if let Some(d) = v {
                        if d < 0.0 {
                            st.notices.push(make_k2_notice(
                            &mut st.counter, "STM_030", EntityType::Trip, eid(),
                            None, &file.name, Some(line), Some("shape_dist_traveled"),
                            Some(d.to_string()), Some(">= 0".to_string()),
                            "shape_dist_traveled cannot be negative.".to_string(),
                            "Set shape_dist_traveled to zero or a positive number.",
                        ));
                        }
                    }
                    v
                }
                Err(err) => {
                    // A NON-NUMERIC value used to be silently dropped: an out-of-range number produced STM_030,
                    // while "abc" produced no finding. Two branches of the same fact → one rule (PTH_027 precedent).
                    st.notices.push(make_k2_notice(
                        &mut st.counter,
                        "STM_030",
                        EntityType::Trip,
                        eid(),
                        None,
                        &file.name,
                        Some(line),
                        Some("shape_dist_traveled"),
                        Some(sdt_raw.to_string()),
                        Some(">= 0".to_string()),
                        err,
                        "Set shape_dist_traveled to zero or a positive number.",
                    ));
                    None
                }
            };
            // Planner context for STM_030, as for STM_009: the stop and its times on this row.
            for notice in &mut st.notices[distance_notice_start..] {
                if notice.rule_id == "STM_030" {
                    let details = stop_time_details();
                    if !details.is_empty() {
                        notice.details = Some(details.into());
                    }
                }
            }

            let stop_headsign_raw = get_col(row, cols.stop_headsign);
            let stop_headsign = if stop_headsign_raw.is_empty() {
                None
            } else {
                Some(SmolStr::new(stop_headsign_raw))
            };

            // STM_042: characters forbidden by Google Transit in stop_headsign.
            if let Some(ref hs) = stop_headsign {
                const FORBIDDEN: &[char] = &['!', '$', '%', '\\', '*', '=', '_'];
                if let Some(bad) = hs.chars().find(|c| FORBIDDEN.contains(c)) {
                    let mut notice = make_k2_notice(
                    &mut st.counter, "STM_042", EntityType::Trip, eid(),
                    None, &file.name, Some(line), Some("stop_headsign"),
                    Some(bad.to_string()), None,
                    format!("stop_headsign '{}' contains a character Google Transit does not support: '{bad}'.", hs),
                    "Remove the characters ! $ % \\ * = _ from the stop_headsign value.",
                );
                    // Planner context: the stop row and the headsign text as written in the feed.
                    let mut details = stop_time_details();
                    details.insert("stop_headsign".to_string(), hs.to_string());
                    notice.details = Some(details.into());
                    st.notices.push(notice);
                }
            }

            // STM_059: when `pickup_type=2` / `drop_off_type=2` ("call the agency by phone"),
            // the spec RECOMMENDS the corresponding booking rule.
            //
            // ⚠️ THIS BLOCK IS OUTSIDE THE FLEX BLOCK and must remain so. `has_flex_cols` checks column
            // PRESENCE; when `pickup_booking_rule_id` is absent, the entire Flex block is skipped—but that
            // exact case is this rule's target (a classic dial-a-ride window also has no booking column).
            // It was inside the block in the first version and the `emit_proof` gate caught it saying
            // "STM_059 did not emit".
            //
            // ⚠️ Stays silent when `booking_rules.txt` is ABSENT: writing an ID without that file breaks the FK
            // (`BKR_017`). The measurement produced 97,355 rows without this gate and 27 with it.
            if st.has_booking_rules {
                let pu2 = pickup_type_raw == "2";
                let do2 = drop_off_type_raw == "2";
                let pbr = pickup_booking_rule_raw;
                let dobr = drop_off_booking_rule_raw;
                if (pu2 && pbr.is_empty()) || (do2 && dobr.is_empty()) {
                    let (which, field) = if pu2 && pbr.is_empty() {
                        ("pickup_type=2", "pickup_booking_rule_id")
                    } else {
                        ("drop_off_type=2", "drop_off_booking_rule_id")
                    };
                    st.notices.push(make_k2_notice(
                    &mut st.counter, "STM_059", EntityType::Trip, eid(),
                    None, &file.name, Some(line), Some(field),
                    None, None,
                    format!("trip_id '{}' has {which} (phone booking) but {field} is missing.", trip_id),
                    "Point this field at the matching rule in booking_rules.txt for on-demand pickup or drop-off.",
                ));
                    // Planner context: the row's stop (or zone and window) and both sides' settings.
                    let mut details = stop_time_details();
                    for (key, value) in [
                        ("location_id", location_id_raw),
                        ("location_group_id", location_group_id_raw),
                        (
                            "window_start",
                            get_col(row, cols.start_pickup_drop_off_window),
                        ),
                        ("window_end", get_col(row, cols.end_pickup_drop_off_window)),
                        ("pickup_type", pickup_type_raw),
                        ("drop_off_type", drop_off_type_raw),
                        ("pickup_booking_rule_id", pbr),
                        ("drop_off_booking_rule_id", dobr),
                    ] {
                        if !value.is_empty() {
                            details.insert(key.to_string(), value.to_string());
                        }
                    }
                    if let Some(notice) = st.notices.last_mut() {
                        notice.details = Some(details.into());
                    }
                }
            }

            // ── Flex GTFS fields (B1: processed only when the feed has Flex columns) ──
            type ParsedFlexColumns = (
                Option<(u32, u32, u32)>,
                Option<(u32, u32, u32)>,
                Option<SmolStr>,
                Option<SmolStr>,
                Option<SmolStr>,
                Option<SmolStr>,
            );
            let (
                start_window,
                end_window,
                location_id,
                location_group_id,
                pickup_booking_rule_id,
                drop_off_booking_rule_id,
            ): ParsedFlexColumns = if has_flex_cols {
                let flex_notice_start = st.notices.len();
                let start_window_raw = get_col(row, cols.start_pickup_drop_off_window);
                let end_window_raw = get_col(row, cols.end_pickup_drop_off_window);
                let loc_id_raw = location_id_raw;
                let loc_grp_raw = location_group_id_raw;
                let pbr_raw = pickup_booking_rule_raw;
                let dobr_raw = drop_off_booking_rule_raw;

                // STM_058: Flex window fields have type `Time`—format errors are REPORTED, like arrival_time.
                // They used to be swallowed by `.ok().flatten()`: the value disappeared, STM_038 had nothing
                // to compare, and entity rules stayed silent because the row was considered "windowed" → a
                // malformed booking window produced NO finding in the feed.
                let mut parse_window =
                    |raw: &str, field: &'static str| -> Option<(u32, u32, u32)> {
                        match parse_gtfs_time_raw(raw, field) {
                            Ok(v) => v,
                            Err(err) => {
                                st.notices.push(make_k2_notice(
                                    &mut st.counter,
                                    "STM_058",
                                    EntityType::Trip,
                                    eid(),
                                    None,
                                    &file.name,
                                    Some(line),
                                    Some(field),
                                    Some(raw.to_string()),
                                    Some("HH:MM:SS".to_string()),
                                    err,
                                    "Write the Flex window fields as HH:MM:SS.",
                                ));
                                None
                            }
                        }
                    };
                let start_window = parse_window(start_window_raw, "start_pickup_drop_off_window");
                let end_window = parse_window(end_window_raw, "end_pickup_drop_off_window");

                let has_start_window = !start_window_raw.is_empty();
                let has_end_window = !end_window_raw.is_empty();
                let has_any_window = has_start_window || has_end_window;
                let has_location = !loc_id_raw.is_empty() || !loc_grp_raw.is_empty();

                // STM_037: Flex penceresinde arrival_time/departure_time yasak
                if has_any_window && (arrival_time.is_some() || departure_time.is_some()) {
                    st.notices.push(make_k2_notice(
                &mut st.counter, "STM_037", EntityType::Trip, eid(),
                None, &file.name, Some(line), Some("arrival_time"),
                Some(arr_raw.to_string()), Some("(empty)".to_string()),
                format!("arrival_time/departure_time are forbidden for trip_id '{}' while a Flex window is set.", trip_id),
                "Remove arrival_time and departure_time fields from flex stop_times rows.",
            ));
                }

                // STM_051: when a Flex window is defined, pickup_type=0 (regular) or 3 (driver coordination) is forbidden.
                // GTFS spec [Kesin]: pickup_type 0/3 forbidden if start/end_pickup_drop_off_window defined.
                //
                // 🔴 IMPLICIT 0 (17th corpus run, 2026-09-11): the spec enum says
                // *"0 or empty - Regularly scheduled pickup/drop off"*—an EMPTY CELL IS 0 ITSELF,
                // not uncertainty. Leaving the field empty means the producer said "regular", exactly what
                // is forbidden when a window exists. The old `Some(0)` condition saw only an EXPLICIT 0;
                // cards called this an "FP risk", although the spec establishes the equality.
                // Measured with `mdb-2796`/`mdb-2926`: all 5 of 5 rows with a Flex window had
                // `pickup_type=0` EXPLICIT but `drop_off_type` EMPTY → `STM_051` produced 5 findings while
                // `STM_052` produced 0; MD said `forbidden_drop_off_type` = 5 and was RIGHT.
                //
                // ⚠️ EMPTY CELL and MALFORMED VALUE are distinct: `parse_pickup_dropoff_col` returns `None`
                // for both. Implicit 0 is assumed only when the cell is ACTUALLY empty; values such as `"abc"`
                // belong to `STM_009`/`STM_010` and are not double-reported here.
                //
                // ⚠️ Do NOT assume implicit 0 when the COLUMN IS ABSENT. In the spec, an ignored column also
                // means 0, but that claim produces a different volume (every row of every Flex feed without
                // pickup_type), and MD behavior for that case was NOT MEASURED. The narrow scope is deliberate:
                // `cols.*.is_some()` fixes it.
                let implicit_pickup = cols.pickup_type.is_some() && pickup_type_raw.is_empty();
                let implicit_drop_off =
                    cols.drop_off_type.is_some() && drop_off_type_raw.is_empty();
                let effective_pickup = if implicit_pickup {
                    Some(0)
                } else {
                    pickup_type
                };
                let effective_drop_off = if implicit_drop_off {
                    Some(0)
                } else {
                    drop_off_type
                };

                if has_any_window {
                    if let Some(pt) = effective_pickup {
                        if pt == 0 || pt == 3 {
                            st.notices.push(make_k2_notice(
                        &mut st.counter, "STM_051", EntityType::Trip, eid(),
                        None, &file.name, Some(line), Some("pickup_type"),
                Some(if implicit_pickup {
                    "value=0; source=implicit_default".to_string()
                } else {
                    pt.to_string()
                }),
                        Some("1 or 2".to_string()),
                        format!(
                            "pickup_type={pt} is forbidden for trip_id '{trip_id}' while a Flex window is set.{}",
                            if implicit_pickup { " The field is empty; the spec counts an empty value as 0." } else { "" }
                        ),
                        "Use pickup_type 1 (none) or 2 (phone agency) on stop_times that have a Flex window.",
                    ));
                        }
                    }
                    // STM_052: when a Flex window is defined, drop_off_type=0 (regular) is forbidden.
                    // Includes implicit 0—the rationale is above.
                    if effective_drop_off == Some(0) {
                        st.notices.push(make_k2_notice(
                    &mut st.counter, "STM_052", EntityType::Trip, eid(),
                    None, &file.name, Some(line), Some("drop_off_type"),
                Some(if implicit_drop_off {
                    "value=0; source=implicit_default".to_string()
                } else {
                    "0".to_string()
                }),
                    Some("1 or 2".to_string()),
                    format!(
                        "drop_off_type=0 is forbidden for trip_id '{trip_id}' while a Flex window is set.{}",
                        if implicit_drop_off { " The field is empty; the spec counts an empty value as 0." } else { "" }
                    ),
                    "Use drop_off_type 1 (none) or 2 (phone agency) on stop_times that have a Flex window.",
                ));
                    }
                    // STM_054/055: when a Flex window is defined, continuous_pickup/continuous_drop_off values
                    // other than 1 (or empty) are forbidden. GTFS spec [Certain]: the stop_times condition is
                    // ROW-scoped ("Forbidden if start/end_pickup_drop_off_window are defined")—do not confuse it
                    // with the route-scoped condition in routes (RTS_028, K4).
                    // Out-of-enum values (>3) belong to STM_018/019 and are filtered here to avoid double emission.
                    if matches!(continuous_pickup, Some(0) | Some(2) | Some(3)) {
                        let cp = continuous_pickup.unwrap();
                        st.notices.push(make_k2_notice(
                    &mut st.counter, "STM_054", EntityType::Trip, eid(),
                    None, &file.name, Some(line), Some("continuous_pickup"),
                    Some(cp.to_string()), Some("1 or empty".to_string()),
                    format!("continuous_pickup={cp} is forbidden for trip_id '{trip_id}' while a Flex window is set."),
                    "Set continuous_pickup to 1 or leave it empty on stop_times that have a Flex window.",
                ));
                    }
                    if matches!(continuous_drop_off, Some(0) | Some(2) | Some(3)) {
                        let cd = continuous_drop_off.unwrap();
                        st.notices.push(make_k2_notice(
                    &mut st.counter, "STM_055", EntityType::Trip, eid(),
                    None, &file.name, Some(line), Some("continuous_drop_off"),
                    Some(cd.to_string()), Some("1 or empty".to_string()),
                    format!("continuous_drop_off={cd} is forbidden for trip_id '{trip_id}' while a Flex window is set."),
                    "Set continuous_drop_off to 1 or leave it empty on stop_times that have a Flex window.",
                ));
                    }
                }

                // STM_038: start_window >= end_window
                // Equality is also an error: a zero-length window means the service is never open.
                // The Spec does NOT state this ordering; the rule is Interop and its shape is defined by
                // MobilityData: "end_pickup_drop_off_window must be
                // strictly later than the start_pickup_drop_off_window". We used to check only `>` and
                // missed equality (MD 38 in mdb-2741, ours 0).
                if let (Some(sw), Some(ew)) = (start_window, end_window) {
                    let sw_secs = sw.0 * 3600 + sw.1 * 60 + sw.2;
                    let ew_secs = ew.0 * 3600 + ew.1 * 60 + ew.2;
                    if sw_secs >= ew_secs {
                        st.notices.push(make_k2_notice(
                    &mut st.counter, "STM_038", EntityType::Trip, eid(),
                    None, &file.name, Some(line), Some("start_pickup_drop_off_window"),
                    Some(format!("{start_window_raw} >= {end_window_raw}")), None,
                    format!("For trip_id '{}', start_pickup_drop_off_window is not before end_pickup_drop_off_window.", trip_id),
                    "Set start_pickup_drop_off_window to be strictly earlier than end_pickup_drop_off_window.",
                ));
                    }
                }

                // STM_039: location_id/group_id present but window missing, or only one end of a window
                // (each end is "Required if" the other "is defined").
                if (has_location && !has_any_window) || has_start_window != has_end_window {
                    let missing = if !has_start_window {
                        "start_pickup_drop_off_window"
                    } else {
                        "end_pickup_drop_off_window"
                    };
                    st.notices.push(make_k2_notice(
                &mut st.counter, "STM_039", EntityType::Trip, eid(),
                None, &file.name, Some(line), Some(missing),
                None, Some("HH:MM:SS".to_string()),
                format!("{missing} is missing on a Flex stop time of trip_id '{}'.", trip_id),
                "Enter both start_pickup_drop_off_window and end_pickup_drop_off_window for flex stop_times.",
            ));
                }

                // STM_040: Flex window present but booking_rule_id missing.
                if has_any_window && pbr_raw.is_empty() && dobr_raw.is_empty() {
                    st.notices.push(make_k2_notice(
                &mut st.counter, "STM_040", EntityType::Trip, eid(),
                None, &file.name, Some(line), Some("pickup_booking_rule_id"),
                None, None,
                format!("Trip_id '{}' has a Flex window but no pickup/drop_off_booking_rule_id.", trip_id),
                "Enter pickup_booking_rule_id or drop_off_booking_rule_id for flex booking.",
            ));
                }

                // STM_041: more than one of stop_id, location_id and location_group_id.
                let places = [raw_stop.is_empty(), loc_id_raw.is_empty(), loc_grp_raw.is_empty()];
                if places.iter().filter(|empty| !**empty).count() > 1 {
                    st.notices.push(make_k2_notice(
                &mut st.counter, "STM_041", EntityType::Trip, eid(),
                None, &file.name, Some(line),
                // The conflict is between three fields; previously only "location_id" was written, so when
                // the conflict was with location_group_id the user looked at the wrong field.
                Some("stop_id|location_id|location_group_id"),
                Some(if loc_id_raw.is_empty() { loc_grp_raw.to_string() } else { loc_id_raw.to_string() }),
                Some("(empty)".to_string()),
                format!("Only one of stop_id, location_id and location_group_id can be set for trip_id '{}'.", trip_id),
                "For a standard stop use only stop_id; for a flex stop use only location_id or location_group_id.",
            ));
                }
                // Planner context for the Flex row findings (STM_037–041, STM_051/052/054/055, STM_058): the
                // stop row, the zone and its window, the booking rules and the fixed times written
                // next to the window.
                for notice in &mut st.notices[flex_notice_start..] {
                    if !matches!(
                        notice.rule_id.as_str(),
                        "STM_037"
                            | "STM_038"
                            | "STM_039"
                            | "STM_040"
                            | "STM_041"
                            | "STM_051"
                            | "STM_052"
                            | "STM_054"
                            | "STM_055"
                            | "STM_058"
                    ) {
                        continue;
                    }
                    let mut details = stop_time_details();
                    for (key, value) in [
                        ("location_id", loc_id_raw),
                        ("location_group_id", loc_grp_raw),
                        ("window_start", start_window_raw),
                        ("window_end", end_window_raw),
                        ("pickup_booking_rule_id", pbr_raw),
                        ("drop_off_booking_rule_id", dobr_raw),
                    ] {
                        if !value.is_empty() {
                            details.insert(key.to_string(), value.to_string());
                        }
                    }
                    if !details.is_empty() {
                        notice.details = Some(details.into());
                    }
                }

                let smol_opt = |s: &str| {
                    if s.is_empty() {
                        None
                    } else {
                        Some(SmolStr::new(s))
                    }
                };

                let location_id = smol_opt(loc_id_raw);
                let location_group_id = smol_opt(loc_grp_raw);
                let pickup_booking_rule_id = smol_opt(pbr_raw);
                let drop_off_booking_rule_id = smol_opt(dobr_raw);
                (
                    start_window,
                    end_window,
                    location_id,
                    location_group_id,
                    pickup_booking_rule_id,
                    drop_off_booking_rule_id,
                )
            } else {
                (None, None, None, None, None, None)
            };

            // ── Per-trip toplama ──
            st.total_rows += 1;
            if !trip_id.is_empty() {
                let next_idx = st.trips_agg.len() as u32;
                let agg = st
                    .trips_agg
                    .entry(trip_id.clone())
                    .or_insert_with(|| TripAgg::new(line, next_idx));
                if stop_idx != u32::MAX {
                    let stop_smol = st.stop_intern[stop_idx as usize].clone();
                    st.stop_first_line.entry(stop_smol).or_insert(line);
                    // stop_idx_set removed; trip_stop_set is built from rows after finalization.
                }
                if matches!(continuous_pickup, Some(0) | Some(2) | Some(3))
                    || matches!(continuous_drop_off, Some(0) | Some(2) | Some(3))
                {
                    agg.continuous = true;
                }
                if advance_last_stop {
                    agg.last_stop = stop_idx;
                }
                let trip_idx = agg.idx;
                st.row_trip.push(trip_idx);
                // side maps: keyed by CSV line number (independent of permutation).
                if let Some(ref hs) = stop_headsign {
                    st.stop_headsigns.insert(line as u32, hs);
                }
                let restriction = boarding_restriction_bits(pickup_type, drop_off_type);
                if restriction != 0 {
                    st.boarding_restrictions.insert(line as u32, restriction);
                }
                if let Some(mut flex) = build_flex(
                    start_window,
                    end_window,
                    location_id.clone(),
                    location_group_id.clone(),
                    pickup_booking_rule_id.clone(),
                    drop_off_booking_rule_id.clone(),
                    pickup_type,
                    drop_off_type,
                ) {
                    if start_window.is_none() {
                        flex.context_window_start = parse_gtfs_time_raw(
                            get_col(row, cols.context_window_start),
                            "start_pickup_dropoff_window",
                        )
                        .ok()
                        .flatten();
                    }
                    if end_window.is_none() {
                        flex.context_window_end = parse_gtfs_time_raw(
                            get_col(row, cols.context_window_end),
                            "end_pickup_dropoff_window",
                        )
                        .ok()
                        .flatten();
                    }
                    st.flex_map.insert(line as u32, flex);
                }
                st.all_rows.push(CompactStopTime {
                    stop_idx,
                    // A malformed value does NOT FALL to u32::MAX: "field absent" and "field present but unreadable"
                    // are separate sentinels, otherwise STM_015/016 would call a populated field "missing".
                    arrival_secs: arrival_time
                        .map(|(h, m, s)| h * 3600 + m * 60 + s)
                        .unwrap_or(if arr_malformed {
                            TIME_MALFORMED
                        } else {
                            u32::MAX
                        }),
                    departure_secs: departure_time
                        .map(|(h, m, s)| h * 3600 + m * 60 + s)
                        .unwrap_or(if dep_malformed {
                            TIME_MALFORMED
                        } else {
                            u32::MAX
                        }),
                    sequence: stop_sequence.unwrap_or(u32::MAX),
                    dist_f32: shape_dist_traveled.map(|d| d as f32).unwrap_or(f32::NAN),
                    line: line as u32,
                });
            }
        };

        // ARC_033: `next_csv_record` writes to this variable; the loop adds the row number.
        let mut scan = CsvScanState::default();
        // ── Driver: stream raw_text (skip header), ZIP stream, or rows fallback ──
        if let Some(text) = &file.raw_text {
            let _t_raw_stream = crate::timing::Timer::start("K2::st::raw_text::stream_process");
            let mut pos = 0usize;
            let mut buf: Vec<Cow<'_, str>> = Vec::with_capacity(16);
            let mut data_idx = 0usize;
            let mut header_skipped = false;
            while next_csv_record(text, &mut pos, &mut buf, &mut scan) {
                // Empty row (one empty field)—same filter as tokenize_csv.
                if buf.len() == 1 && buf[0].is_empty() {
                    continue;
                }
                if !header_skipped {
                    header_skipped = true;
                    continue;
                }
                st.unclosed |= scan.unclosed;
                if let Some((k, ex, col)) = scan.rfc.take() {
                    st.rfc.observe(scan.line, k, &ex, col);
                    st.rfc.attach_row(scan.line, &buf, &file.headers, &file.name);
                }
                process(&mut st, &buf, scan.line);
                data_idx += 1;
            }
            drop(_t_raw_stream);
            crate::timing::mem_note(&format!("K2::st::raw_text rows={}", data_idx));
        } else if let Some(zb) = zip_bytes {
            // #38: K1 reads only the stop_times.txt header; K2 reopens the ZIP and streams it.
            match crate::gtfszip::open(zb) {
                Err(e) => {
                    st.notices.push(make_k2_notice(
                        &mut st.counter,
                        "ARC_009",
                        EntityType::File,
                        Some(file.name.clone()),
                        None,
                        &file.name,
                        None,
                        None,
                        None,
                        None,
                        format!("'{}' ZIP could not be reopened: {e}.", file.name),
                        "Check the ZIP archive.",
                    ));
                }
                Ok(mut archive) => {
                    match archive.by_name(file.zip_entry_name.as_deref().unwrap_or(&file.name)) {
                        Err(e) => {
                            st.notices.push(make_k2_notice(
                                &mut st.counter,
                                "ARC_009",
                                EntityType::File,
                                Some(file.name.clone()),
                                None,
                                &file.name,
                                None,
                                None,
                                None,
                                None,
                                format!("'{}' ZIP entry not found: {e}.", file.name),
                                "Check the ZIP archive.",
                            ));
                        }
                        #[cfg(feature = "parallel")]
                        Ok(entry) => {
                            use rayon::prelude::*;
                            if max_data_rows.is_none()
                                && entry.size() > PARALLEL_BODY_STREAM_THRESHOLD
                            {
                                const STREAM_CHUNK_BYTES: usize =
                                    if cfg!(test) { 1_500 } else { 128 * 1024 * 1024 };
                                let stream_limit = stream_budget
                                    .as_ref()
                                    .map(|budget| budget.limit())
                                    .unwrap_or(stream_byte_limit(max_data_rows));
                                let limits: DecompressionLimits = DEFAULT_DECOMPRESSION_LIMITS;
                                let compressed_size = entry.compressed_size();
                                let mut total_decompressed = 0u64;
                                let mut guarded = UntilError {
                                    inner: GuardedReader::new(
                                        entry,
                                        limits,
                                        &mut total_decompressed,
                                        compressed_size,
                                    ),
                                    failed: false,
                                    damage: None,
                                };
                                let mut pending = Vec::with_capacity(STREAM_CHUNK_BYTES);
                                let mut header_read = false;
                                let mut eof = false;
                                // Measured on 10 cores: more than 6 gain little and raise the peak
                                // memory (+7% with 10 on a 988 MB file).
                                let workers = std::thread::available_parallelism()
                                    .map(|v| v.get().clamp(1, 6))
                                    .unwrap_or(2);
                                let chunks = std::iter::from_fn(|| {
                                    if eof {
                                        return None;
                                    }
                                    let (mut chunk, quoted) = read_bounded_trip_chunk(
                                        &mut guarded,
                                        &mut pending,
                                        STREAM_CHUNK_BYTES,
                                        cols.trip_id,
                                        !header_read,
                                        &mut eof,
                                    )
                                    .ok()??;
                                    if guarded.damage.is_some() {
                                        return None;
                                    }
                                    if guarded.failed {
                                        cut_row(&mut chunk, &quoted);
                                    }
                                    let (data_start, lines) = if header_read {
                                        (0, 0)
                                    } else if let Some(found) = data_start_after_header(&chunk) {
                                        header_read = true;
                                        found
                                    } else {
                                        // Nothing but blank lines so far (or no line end at all):
                                        // the next chunk still has to find the header.
                                        (chunk.len(), count_lines(&chunk, 0, chunk.len(), &quoted))
                                    };
                                    Some((chunk, quoted, data_start, lines))
                                });
                                let mut next_line = 1u64;
                                let mut chunk_no = 0usize;
                                let parse = |chunks: &mut dyn Iterator<Item = StreamChunk>| {
                                    for (chunk, quoted, data_start, lines) in chunks {
                                        next_line += lines;
                                        // Chunks end on line boundaries, so a multibyte
                                        // character is never split here (security review #9).
                                        if let Err(e) = std::str::from_utf8(&chunk[data_start..]) {
                                            if let Some(budget) = stream_budget.as_mut() {
                                                let at = data_start + e.valid_up_to();
                                                let lines = lines_before_row(&chunk, data_start, at, &quoted);
                                                budget.mark_invalid_utf8(&file.name, next_line + lines);
                                            }
                                        }
                                        chunk_no += 1;
                                        crate::timing::mem_log(&format!(
                                            "K2 st chunk {chunk_no} read ({} MB)",
                                            chunk.len() >> 20
                                        ));
                                        // The split counts the chunk's lines as it cuts; they give
                                        // the next chunk's first line, so the chunk is read once.
                                        let (ranges, after) = split_chunk_at_trip_boundaries(
                                            &chunk,
                                            cols.trip_id,
                                            workers,
                                            data_start,
                                            next_line,
                                            &quoted,
                                        );
                                        let parts: Vec<StChunk> = ranges
                                            .par_iter()
                                            .map(|&(bs, be, first_line)| {
                                                let mut c = StChunk {
                                                    has_booking_rules,
                                                    ..StChunk::default()
                                                };
                                                c.rfc.piece = true;
                                                let mut rdr = ZipCsvReader::with_limits(
                                                    Cursor::new(&chunk[bs..be]),
                                                    stream_limit,
                                                    None,
                                                )
                                                    .after_header();
                                                read_rows(&mut rdr, &mut c, &source, first_line, false, process);
                                                c
                                            })
                                            .collect();
                                        crate::timing::mem_log(&format!(
                                            "K2 st chunk {chunk_no} parsed"
                                        ));
                                        // The parts own their data; free the raw chunk before the
                                        // merge grows `all_rows`, so both are not alive at once.
                                        drop(chunk);
                                        for c in parts {
                                            st.merge(c, &file.name);
                                        }
                                        crate::timing::mem_log(&format!(
                                            "K2 st chunk {chunk_no} merged"
                                        ));
                                        st.log_mem_report(&format!("chunk {chunk_no}"));
                                        next_line = after;
                                    }
                                };
                                // The next chunk is decompressed while this one is parsed. Two are
                                // held at most, as much as one of twice the size.
                                #[cfg(not(target_family = "wasm"))]
                                crate::prefetch::with_next_ready(chunks, parse);
                                // The WASM thread pool cannot start a thread of its own.
                                #[cfg(target_family = "wasm")]
                                {
                                    let (mut parse, mut chunks) = (parse, chunks);
                                    parse(&mut chunks);
                                }
                                let failed = guarded.failed;
                                let damage = guarded.damage.take();
                                if damage.is_some() {
                                    // Validation ends with a fatal error: drop the findings
                                    // about rows that decompression made up.
                                    st = StChunk::default();
                                }
                                if let Some(budget) = stream_budget.as_mut() {
                                    // The guard tripped or the deflate stream failed.
                                    if failed || !eof {
                                        budget.mark_unread(&file.name, damage.as_deref());
                                    }
                                    budget.consume(total_decompressed as usize);
                                }
                            } else {
                                // A deflate stream is not randomly accessible → open the body once, then split at row/trip
                                // boundaries and parse chunks in parallel. `file.bytes` in ZIP metadata is only an initial capacity;
                                // using Vec::with_capacity directly was vulnerable to an allocation attack using a fake
                                // central-directory size.
                                let stream_limit = stream_budget
                                    .as_ref()
                                    .map(|budget| budget.limit())
                                    .unwrap_or(stream_byte_limit(max_data_rows));
                                let mut limits: DecompressionLimits = DEFAULT_DECOMPRESSION_LIMITS;
                                if max_data_rows.is_some() {
                                    limits.max_entry_decompressed = stream_limit as u64;
                                    limits.max_total_decompressed = stream_limit as u64;
                                }
                                let compressed_size = entry.compressed_size();
                                let mut total_decompressed = 0u64;
                                let mut guarded = UntilError {
                                    inner: GuardedReader::new(
                                        entry,
                                        limits,
                                        &mut total_decompressed,
                                        compressed_size,
                                    ),
                                    failed: false,
                                    damage: None,
                                };
                                let mut body: Vec<u8> = Vec::new();
                                if read_body(&mut guarded, &mut body).is_ok() {
                                    if guarded.failed {
                                        let mut quoted = QuotedBreaks::default();
                                        quoted.scan(&body, true);
                                        cut_row(&mut body, &quoted.breaks);
                                        if guarded.damage.is_some() {
                                            // Validation ends with a fatal error: do not judge
                                            // rows that decompression made up.
                                            body.clear();
                                        }
                                        if let Some(budget) = stream_budget.as_mut() {
                                            budget.mark_unread(&file.name, guarded.damage.as_deref());
                                        }
                                    }
                                    crate::timing::mem_log("K2 st body read");
                                    if let Err(e) = std::str::from_utf8(&body) {
                                        if let Some(budget) = stream_budget.as_mut() {
                                            let mut quoted = QuotedBreaks::default();
                                            quoted.scan(&body, true);
                                            let lines = lines_before_row(&body, 0, e.valid_up_to(), &quoted.breaks);
                                            budget.mark_invalid_utf8(&file.name, 1 + lines);
                                        }
                                    }
                                    // A row limit counts from the start of the file, so it
                                    // needs one reader.
                                    let n = if max_data_rows.is_some() {
                                        1
                                    } else {
                                        std::thread::available_parallelism()
                                            .map(|v| v.get())
                                            .unwrap_or(4)
                                    };
                                    let ranges =
                                        split_body_at_trip_boundaries(&body, cols.trip_id, n);
                                    let parts: Vec<StChunk> = ranges
                                        .par_iter()
                                        .map(|&(bs, be, first_line)| {
                                            let mut c = StChunk {
                                                has_booking_rules,
                                                ..StChunk::default()
                                            };
                                            c.rfc.piece = true;
                                            // The flag MUST BE CARRIED INTO THE CHUNK: `StChunk::default()` is rebuilt for every chunk and
                                            // `has_booking_rules` would remain false → STM_059 would work only on single-chunk feeds.
                                            // `emit_proof` caught this.
                                            let mut rdr = ZipCsvReader::with_limits(
                                                Cursor::new(&body[bs..be]),
                                                stream_limit,
                                                max_data_rows,
                                            )
                                                .after_header();
                                            read_rows(&mut rdr, &mut c, &source, first_line, false, process);
                                            c.truncated = rdr.truncated();
                                            c
                                        })
                                        .collect();
                                    crate::timing::mem_log("K2 st body parsed");
                                    // The parts own their data; free the text before the merge.
                                    drop(body);
                                    let rows: usize = parts.iter().map(|p| p.all_rows.len()).sum();
                                    let mut it = parts.into_iter();
                                    if let Some(first) = it.next() {
                                        st = first;
                                        // With a row budget the body is one piece.
                                        stream_truncated |= st.truncated;
                                        st.rfc.close_piece();
                                        // Room for all parts at once: growing by doubling kept up to
                                        // half of the list empty.
                                        st.all_rows.reserve_exact(rows - st.all_rows.len());
                                        st.row_trip.reserve_exact(rows - st.row_trip.len());
                                    }
                                    for c in it {
                                        st.merge(c, &file.name);
                                    }
                                    crate::timing::mem_log("K2 st body merged");
                                } else if let Some(budget) = stream_budget.as_mut() {
                                    budget.mark_incomplete(&file.name);
                                }
                                if let Some(budget) = stream_budget.as_mut() {
                                    budget.consume(total_decompressed as usize);
                                }
                            }
                        }
                        #[cfg(not(feature = "parallel"))]
                        Ok(entry) => {
                            let stream_limit = stream_budget
                                .as_ref()
                                .map(|budget| budget.limit())
                                .unwrap_or(stream_byte_limit(max_data_rows));
                            let compressed_size = entry.compressed_size();
                            let mut guard_total = 0u64;
                            let mut csv_reader = ZipCsvReader::with_limits(
                                guard_entry(entry, compressed_size, &mut guard_total),
                                stream_limit,
                                max_data_rows,
                            );
                            // Experiment: use one StChunk for serial streaming. This avoids splitting rows into chunks and
                            // paying the cost of `StChunk::merge` 120 times.
                            let _t_stream =
                                crate::timing::Timer::start("K2::st::single::stream_process");
                            read_rows(&mut csv_reader, &mut st, &source, 1, true, process);
                            drop(_t_stream);
                            if csv_reader.damage().is_some() {
                                // Validation ends with a fatal error.
                                st = StChunk::default();
                            }
                            if let Some(budget) = stream_budget.as_mut() {
                                if csv_reader.incomplete() {
                                    budget.mark_unread(&file.name, csv_reader.damage());
                                }
                                if let Some(record) = csv_reader.first_invalid_utf8() {
                                    budget.mark_invalid_utf8(&file.name, record);
                                }
                                budget.consume(csv_reader.bytes_read());
                            }
                            stream_truncated |= csv_reader.truncated();
                        }
                    }
                }
            }
        } else {
            // Fallback (test/legacy): use pre-parsed rows. Wrap SmolStr values as Cow::Borrowed (no alloc)—
            // compatible with the closure's &[Cow] signature.
            for (row_idx, row) in file.rows.iter().enumerate() {
                let cow_row: Vec<Cow<'_, str>> =
                    row.iter().map(|s| Cow::Borrowed(s.as_str())).collect();
                process(&mut st, &cow_row, file.line_of(row_idx));
            }
        }
    }

    st.log_mem_report("stream-end");

    if stream_truncated {
        if let Some(max) = max_data_rows {
            st.total_rows = st.total_rows.max(max.saturating_add(1));
        }
    }

    // ARC_013: unclosed quote in the stream body (issue #84).
    if st.unclosed {
        st.notices.push(super::common::arc013_unclosed_stream(
            &file.name,
            &mut st.counter,
        ));
    }

    // ARC_033: ONE summary per FILE (chunks were combined with `StChunk::merge`).
    if let Some(n) = super::common::arc033_summary(&st.rfc, &file.name, &file.headers, &mut st.counter) {
        st.notices.push(n);
    }

    // ⚠️ ARC_022 is NOT HERE—it is in the single pass in `k2/mod.rs` (issue #75). Same rationale
    // as the note in shapes.rs.

    // ARC_035: `stop_times.txt` is a REQUIRED file; if it has a header but no data rows, the finding is
    // not "optional file empty" (ARC_009·Bilgi) but "required file empty" (Kritik·Spec). Because this
    // file uses the streaming path, K1's traversal CANNOT SEE it as empty; ownership is transferred here.
    let unread = stream_budget.as_ref().is_some_and(|b| b.is_incomplete(&file.name));
    if (file.raw_text.is_some() || zip_bytes.is_some()) && st.total_rows == 0 && !unread {
        st.notices.push(make_k2_notice(
            &mut st.counter,
            "ARC_035",
            EntityType::File,
            Some(file.name.clone()),
            None,
            &file.name,
            None,
            None,
            Some(file.name.clone()),
            None,
            format!(
                "Required GTFS file '{}' contains no data rows.",
                file.name
            ),
            "Add the real records to the file; leaving it empty is equivalent to omitting it.",
        ));
    }

    // DQ_016: ONE summary per FILE (not per row—prevents an explosion).
    if let Some((observed, msg, cols)) = st.dq016.summary(&file.name) {
        let mut n = make_k2_notice(
            &mut st.counter,
            "DQ_016",
            EntityType::File,
            Some(file.name.clone()),
            None,
            &file.name,
            st.dq016.first_line,
            Some(cols.as_str()),
            Some(observed),
            None,
            msg,
            crate::k1_parse::DQ016_REMEDIATION,
        );
        n.details = st.dq016.evidence_details().map(Into::into);
        st.notices.push(n);
    }

    let whole_file_times = st.time_groups.finish(&mut st.counter, &file.name, &mut st.notices);

    // ARC_032: HTML marker—ONE summary per FILE (same as K1). It did not run in streamed files until
    // 2026-10-13 (trip_headsign/stop_headsign were not checked).
    if let Some((observed, msg, cols)) = st.arc032.summary(&file.name) {
        let mut summary = make_k2_notice(
            &mut st.counter,
            "ARC_032",
            EntityType::File,
            Some(file.name.clone()),
            None,
            &file.name,
            st.arc032.first_line,
            Some(cols.as_str()),
            Some(observed),
            None,
            msg,
            crate::k1_parse::ARC032_REMEDIATION,
        );
        summary.details = Some(st.arc032.details());
        st.notices.push(summary);
    }

    // ARC_037: non-ASCII character in an ID field—ONE summary per FILE (same as K1).
    if let Some((observed, msg, cols)) = st.arc037.summary(&file.name) {
        let mut summary = make_k2_notice(
            &mut st.counter,
            "ARC_037",
            EntityType::File,
            Some(file.name.clone()),
            None,
            &file.name,
            st.arc037.first_line,
            Some(cols.as_str()),
            Some(observed),
            None,
            msg,
            crate::k1_parse::ARC037_REMEDIATION,
        );
        summary.details = Some(st.arc037.details());
        st.notices.push(summary);
    }

    // STM_050: ONE feed-level summary (not per row—large-feed OOM prevention).
    if st.stm050_empty > 0 {
        // Planner context: the counted rows (all have a time), the file's row count and the first
        // rows (trip, stop, sequence, times) so the card can name where to start.
        let mut details = std::collections::BTreeMap::new();
        details.insert("empty_rows".to_string(), st.stm050_empty.to_string());
        details.insert(
            "empty_rows_with_time".to_string(),
            st.stm050_empty.to_string(),
        );
        details.insert("total_rows".to_string(), st.total_rows.to_string());
        for (i, (_, example)) in st.stm050_examples.iter().enumerate() {
            for (key, value) in example {
                details.insert(format!("example_{i}_{key}"), value.clone());
            }
        }
        st.notices.push(make_k2_notice(
            &mut st.counter, "STM_050", EntityType::Feed, None,
            None, &file.name, None, Some("timepoint"),
            Some(format!("{}", st.stm050_empty)), None,
            format!("{} stop_times rows with a time have an empty timepoint; these rows implicitly count as 1 (exact time).", st.stm050_empty),
            "Set timepoint explicitly to 0 (approximate) or 1 (exact) for this stop_time.",
        ));
        if let Some(notice) = st.notices.last_mut() {
            notice.details = Some(details.into());
        }
    }

    // STM_042: one finding per distinct stop_headsign value (2026-11-18). The same headsign text
    // repeats on every row that shows it: corpus run 43302993350 had 133,331 STM_042 notices in
    // one feed. The row earliest in the file is kept with its message and context and carries the
    // row count, trip count, example trips and `instance_count` (so the score does not change).
    {
        let mut group_of: FxHashMap<String, usize> = FxHashMap::default();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (i, n) in st.notices.iter().enumerate() {
            if n.rule_id != "STM_042" {
                continue;
            }
            let value = n
                .details
                .as_ref()
                .and_then(|d| d.get("stop_headsign"))
                .cloned()
                .unwrap_or_default();
            match group_of.get(&value) {
                Some(&g) => groups[g].push(i),
                None => {
                    group_of.insert(value, groups.len());
                    groups.push(vec![i]);
                }
            }
        }
        if !groups.is_empty() {
            let mut drop = vec![false; st.notices.len()];
            for members in &groups {
                let rep = members
                    .iter()
                    .copied()
                    .min_by_key(|&m| st.notices[m].line.unwrap_or(u64::MAX))
                    .expect("a group has members");
                let mut trips: Vec<String> = members
                    .iter()
                    .filter_map(|&m| st.notices[m].entity_id.clone())
                    .collect();
                trips.sort_unstable();
                trips.dedup();
                for &m in members.iter().filter(|&&m| m != rep) {
                    drop[m] = true;
                }
                let d = st.notices[rep].details.get_or_insert_with(Default::default);
                d.insert("row_count".to_string(), members.len().to_string());
                d.insert("trip_count".to_string(), trips.len().to_string());
                d.insert(
                    "example_trips".to_string(),
                    trips.iter().take(10).cloned().collect::<Vec<_>>().join(","),
                );
                d.insert("instance_count".to_string(), members.len().to_string());
            }
            let mut i = 0;
            st.notices.retain(|_| {
                let keep = !drop[i];
                i += 1;
                keep
            });
        }
    }

    // STM_018/019 aggregation (#151): because the same enum violation often spans all stop_times rows
    // in producer feeds, reporting per row fills R2/R5/R9 with noise. As with SHP_010/STP_022, keep
    // pinpoint findings at low volume and emit one feed summary above the threshold.
    const STM018_019_AGG_THRESHOLD: usize = 50;
    finalize_stm_pending_with_tail(
        &mut st.stm018_pending,
        PendingTail {
            rows: st.stm018_dropped,
            ..PendingTail::default()
        },
        &mut st.notices,
        &mut st.counter,
        &file.name,
        "STM_018",
        "continuous_pickup",
        "Correct the continuous_pickup fields to one of 0, 1, 2 or 3.",
        "continuous_pickup is outside 0-3 — the same enum violation repeats at high volume.",
        STM018_019_AGG_THRESHOLD,
    );
    finalize_stm_pending_with_tail(
        &mut st.stm019_pending,
        PendingTail {
            rows: st.stm019_dropped,
            ..PendingTail::default()
        },
        &mut st.notices,
        &mut st.counter,
        &file.name,
        "STM_019",
        "continuous_drop_off",
        "Correct the continuous_drop_off fields to one of 0, 1, 2 or 3.",
        "continuous_drop_off is outside 0-3 — the same enum violation repeats at high volume.",
        STM018_019_AGG_THRESHOLD,
    );

    // Parsing is complete: the cache only kept temporary String -> SmolStr
    // interning aliases and is not read by finalize or the resulting index.
    // Drop it before the large sort/finalize phase so duplicate trip-id storage
    // cannot overlap with the finalized rows.
    let _t_finalize = crate::timing::Timer::start("K2::st::finalize");
    drop(std::mem::take(&mut st.trip_id_cache));
    st.log_mem_report("pre-finalize");
    crate::timing::mem_log("  stop_times: st.all_rows + st.trips_agg built (pre-finalize)");

    // ── Finalize: in-place grouping (Stage 1b + #15 W1) ──
    // counts/offsets are only for trip_ranges + output ordering; rows are grouped in all_rows
    // in place (permutation). The old counting-placement kept a second full rows Vec alongside
    // all_rows (~2x peak); removed.
    let n_trips = st.trips_agg.len();
    let mut counts = vec![0u32; n_trips];
    // STM_036 (b): row_trip is still in file order here, so a trip that starts a second run of
    // rows has rows somewhere else in the file.
    let mut runs = vec![0u8; n_trips];
    let mut prev_trip = u32::MAX;
    // Most files are written in the output order already; then nothing has to move.
    let mut in_order = true;
    let mut prev_seq = 0;
    for (&ti, row) in st.row_trip.iter().zip(&st.all_rows) {
        counts[ti as usize] += 1;
        if ti != prev_trip {
            runs[ti as usize] = runs[ti as usize].saturating_add(1);
            in_order &= prev_trip == u32::MAX || ti > prev_trip;
            prev_trip = ti;
        } else {
            in_order &= row.sequence >= prev_seq;
        }
        prev_seq = row.sequence;
    }
    // offsets[i] = start of trip i in rows; offsets[n_trips] = total.
    let mut offsets = vec![0u32; n_trips + 1];
    for i in 0..n_trips {
        offsets[i + 1] = offsets[i] + counts[i];
    }
    crate::timing::mem_note(&format!(
        "K2 finalize temp: counts len/cap {}/{} ~{:.1}MB; offsets len/cap {}/{} ~{:.1}MB",
        counts.len(),
        counts.capacity(),
        counts.capacity() as f64 * std::mem::size_of::<u32>() as f64 / 1_048_576.0,
        offsets.len(),
        offsets.capacity(),
        offsets.capacity() as f64 * std::mem::size_of::<u32>() as f64 / 1_048_576.0,
    ));
    // #15 W1: a second full Vec is NEVER allocated. Output order = (trip_idx ASC, stop_sequence
    // [None=MAX] ASC, file ordinal ASC). File ordinal is the final tie-breaker → TOTAL ordering;
    // no equal-key nondeterminism. Exactly the old behavior: trip grouping + within-trip
    // stable-by-sequence (file-order ties) == this total-order key.
    let n = st.all_rows.len();
    if in_order {
        drop(std::mem::take(&mut st.row_trip));
    } else {
        let mut perm: Vec<u32> = vec![0; n];
        let _t_sort = crate::timing::Timer::start("K2::st::fin::sort");
        // Place each trip's rows in its range in file order, then sort only the trips that need it.
        let mut next: Vec<u32> = offsets[..n_trips].to_vec();
        for (src, &ti) in st.row_trip.iter().enumerate() {
            let at = &mut next[ti as usize];
            perm[*at as usize] = src as u32;
            *at += 1;
        }
        drop(next);
        let all_rows = &st.all_rows;
        let key = |&src: &u32| (all_rows[src as usize].sequence, src);
        let sort_trip = |trip: &mut [u32]| {
            if !trip.is_sorted_by_key(key) {
                trip.sort_unstable_by_key(key);
            }
        };
        let mut trips = Vec::with_capacity(n_trips);
        let mut rest = perm.as_mut_slice();
        for &count in &counts {
            let (trip, tail) = std::mem::take(&mut rest).split_at_mut(count as usize);
            trips.push(trip);
            rest = tail;
        }
        #[cfg(feature = "parallel")]
        {
            use rayon::prelude::*;
            trips.into_par_iter().for_each(sort_trip);
        }
        #[cfg(not(feature = "parallel"))]
        trips.into_iter().for_each(sort_trip);
        drop(_t_sort);
        crate::timing::mem_note(&format!(
            "K2 finalize temp: perm len/cap {}/{} ~{:.1}MB",
            perm.len(),
            perm.capacity(),
            perm.capacity() as f64 * std::mem::size_of::<u32>() as f64 / 1_048_576.0,
        ));
        st.log_mem_report("after-sort");
        crate::timing::mem_log("K2 after stop_times perm sort");
        // Experiment B: invert perm in place without allocating a second `dest` Vec.
        // Sort result is perm[pos] = src; cycle-swap needs the direction src → pos.
        // The high bit is safe as a temporary visited marker: real indices in these WASM feeds are below
        // 2^31, and no second 228 MB buffer is created.
        const PERM_MARK: u32 = 1 << 31;
        debug_assert!(n < PERM_MARK as usize);
        for i in 0..n {
            if perm[i] & PERM_MARK != 0 {
                continue;
            }
            let mut current = i;
            let mut next = perm[current] as usize;
            loop {
                let next_next = perm[next] as usize;
                perm[next] = PERM_MARK | current as u32;
                current = next;
                next = next_next;
                if next == i {
                    break;
                }
            }
            perm[i] = PERM_MARK | current as u32;
        }
        for value in &mut perm {
            *value &= !PERM_MARK;
        }
        crate::timing::mem_note(&format!(
            "K2 finalize temp: perm inverse in-place len/cap {}/{} ~{:.1}MB",
            perm.len(),
            perm.capacity(),
            perm.capacity() as f64 * std::mem::size_of::<u32>() as f64 / 1_048_576.0,
        ));
        drop(std::mem::take(&mut st.row_trip)); // perm built; free the 4B/row tag ONCE before applying in place
                                                // perm[src] = pos. Cycle-swap is applied without a second Vec.
        st.log_mem_report("after-row_trip-perm-drop");
        crate::timing::mem_log("K2 after stop_times perm inverse");
        let _t_perm = crate::timing::Timer::start("K2::st::fin::permute");
        for k in 0..n {
            while perm[k] as usize != k {
                let d = perm[k] as usize;
                st.all_rows.swap(k, d);
                perm.swap(k, d);
            }
        }
        drop(_t_perm);
        drop(perm);
    }
    let rows = st.all_rows; // zero-copy: yerinde gruplandi + siralandi
    crate::timing::mem_log("K2 after stop_times in-place permute");

    // STM_032 post-finalize: adjacent equal stop_sequence in sorted rows → duplicate.
    // Not in the process closure (seen_seq set removed); detect it here with windows(2) in O(n).
    //
    // 🔑 **This measures the ENTIRE `stop_sequence` INCREASE requirement (#97).** Rows were sorted
    // immediately above by `(trip, stop_sequence, dosya-ordinali)`, so values within a trip cannot
    // decrease by definition in this view; EQUALITY is the ONLY possible violation.
    // Thus "values must increase along the trip" ⇔ "(trip_id, stop_sequence) is unique"—which the
    // spec says again in the `stop_times.txt` heading as "Primary key (trip_id, stop_sequence)".
    // A separate "decrease" rule would measure the EMPTY SET.
    // ⚠️ `STM_036` is NOT evidence for this requirement: it measures FILE ORDER (MD
    // `unsorted_stop_times`, INFO) and also fires in a valid feed whose values increase correctly.
    // The Spec does not require file rows to be ordered.
    {
        let _t_032 = crate::timing::Timer::start("K2::st::fin::stm032");
        let mut stm032_pending = Vec::new();
        let mut stm056_pending = Vec::new();
        // A broken column can fail millions of rows, and above the threshold they become one feed
        // summary. Everything the summary shows comes from the first violating trips in trip_id
        // order, so full notices are built only for the first PENDING_KEPT_TRIPS of them; later
        // rows are only counted (mdb-778: 2.25M STM_056 rows held 7.8 GB for one summary).
        let mut stm032_tail = PendingTail::default();
        let mut stm056_tail = PendingTail::default();
        // trips_agg is a HashMap; walk by trip_id for deterministic emission order.
        // Only trips with a violating pair matter below, and they are few.
        let all: Vec<(&SmolStr, u32)> = st.trips_agg.iter().map(|(tid, agg)| (tid, agg.idx)).collect();
        let mut tids: Vec<&SmolStr> = filter_map_ordered(&all, |&(tid, i)| {
            let trip = &rows[offsets[i as usize] as usize..offsets[i as usize + 1] as usize];
            trip.windows(2)
                .any(|w| {
                    (w[0].sequence != u32::MAX && w[0].sequence == w[1].sequence)
                        || w[1].dist_f32 <= w[0].dist_f32
                })
                .then_some(tid)
        });
        drop(all);
        tids.sort_unstable();
        for tid in tids {
            if tid.is_empty() {
                continue;
            }
            let agg = &st.trips_agg[tid];
            let (s, e) = (
                offsets[agg.idx as usize] as usize,
                offsets[agg.idx as usize + 1] as usize,
            );
            let trip_rows = &rows[s..e];
            // STM_056 planner context: every stop of the trip carries the same distance (an export
            // that wrote one value into the whole column). Then the trip, not a stop pair, is the
            // thing to fix.
            let trip_constant_distance = match trip_rows.first() {
                Some(first)
                    if trip_rows.len() > 1
                        && trip_rows
                            .iter()
                            .all(|r| r.dist_f32.is_finite() && r.dist_f32 == first.dist_f32) =>
                {
                    Some(first.dist_f32)
                }
                _ => None,
            };
            let mut stm032_keep = None;
            let mut stm056_keep = None;
            for i in 0..trip_rows.len().saturating_sub(1) {
                let a = &trip_rows[i];
                let b = &trip_rows[i + 1];
                if a.sequence != u32::MAX
                    && a.sequence == b.sequence
                    && stm032_tail.keep(&mut stm032_keep, false)
                {
                    let mut n032 = make_k2_notice(
                        &mut st.counter,
                        "STM_032",
                        EntityType::Trip,
                        Some(tid.to_string()),
                        None,
                        &file.name,
                        Some(b.line as u64),
                        Some("stop_sequence"),
                        Some(b.sequence.to_string()),
                        None,
                        format!(
                            "trip_id '{}': stop_sequence {} is repeated.",
                            tid, b.sequence
                        ),
                        "Each (trip_id, stop_sequence) pair must be unique in stop_times.txt.",
                    );
                    // Same pattern as STM_056: the feed-summary branch writes affected_rows/example_trips,
                    // and the pinpoint branch must carry them too because one template serves both branches.
                    {
                        let d = n032.details.get_or_insert_with(Default::default);
                        d.insert("affected_rows".to_string(), "1".to_string());
                        d.insert("example_trips".to_string(), tid.to_string());
                        // Planner context: the two rows sharing the sequence, with their stops
                        // and times, so the card can show which stops collide.
                        for (prefix, row) in [("first", a), ("second", b)] {
                            if let Some(id) = st.stop_intern.get(row.stop_idx as usize) {
                                d.insert(format!("{prefix}_stop_id"), id.to_string());
                            }
                            d.insert(format!("{prefix}_line"), row.line.to_string());
                            d.insert(
                                format!("{prefix}_arrival"),
                                row_time_label(row.arrival_secs, None),
                            );
                            d.insert(
                                format!("{prefix}_departure"),
                                row_time_label(row.departure_secs, None),
                            );
                        }
                    }
                    stm032_pending.push(n032);
                }
                // STM_056 (MD `decreasing_or_equal_stop_time_distance`): stop_sequence boyunca
                // shape_dist_traveled MUST INCREASE. Compare only when both rows have a value; a missing
                // value is STM_017's concern. NaN comparison returns false, so the guard is required.
                if a.dist_f32.is_finite()
                    && b.dist_f32.is_finite()
                    && b.dist_f32 <= a.dist_f32
                    && stm056_tail.keep(&mut stm056_keep, trip_constant_distance.is_some())
                {
                    let stop_id = |row: &CompactStopTime| {
                        st.stop_intern
                            .get(row.stop_idx as usize)
                            .map(|id| id.to_string())
                    };
                    let previous_stop_id = stop_id(a);
                    let current_stop_id = stop_id(b);
                    // The same stop entered twice in a row cannot gain distance; the repeat, not the
                    // distance, is what the producer has to fix, so say that.
                    let message = match (&previous_stop_id, &current_stop_id) {
                        (Some(p), Some(c)) if p == c => format!(
                            "On trip '{}' stop '{}' is listed twice in a row (stop #{} right after #{}), so the shape distance cannot increase there ({}). Remove the repeated row; if the vehicle waits at the stop, keep one row with the arrival of the first and the departure of the last.",
                            tid, c, b.sequence, a.sequence, b.dist_f32
                        ),
                        _ => format!(
                            "On trip '{}' the shape distance does not increase at stop #{}: previous stop #{} has {}, this stop has {}. The cumulative distance from the shape start must increase.",
                            tid, b.sequence, a.sequence, a.dist_f32, b.dist_f32
                        ),
                    };
                    let mut n056 = make_k2_notice(
                        &mut st.counter, "STM_056", EntityType::Trip, Some(tid.to_string()),
                        None, &file.name, Some(b.line as u64), Some("shape_dist_traveled"),
                        Some(format!("{}", b.dist_f32)), Some(format!("> {}", a.dist_f32)),
                        message,
                        "Correct shape_dist_traveled in stop_times.txt so the values increase along stop_sequence.",
                    );
                    let d = n056.details.get_or_insert_with(Default::default);
                    if let Some(id) = previous_stop_id {
                        d.insert("prev_stop_id".to_string(), id);
                    }
                    if let Some(id) = current_stop_id {
                        d.insert("stop_id".to_string(), id);
                    }
                    if let Some(previous2) = i.checked_sub(1).and_then(|j| trip_rows.get(j)) {
                        if let Some(id) = stop_id(previous2) {
                            d.insert("prev2_stop_id".to_string(), id);
                        }
                        d.insert("prev2_line".to_string(), previous2.line.to_string());
                        d.insert(
                            "prev2_stop_sequence".to_string(),
                            previous2.sequence.to_string(),
                        );
                        if previous2.dist_f32.is_finite() {
                            d.insert(
                                "prev2_shape_dist_traveled".to_string(),
                                previous2.dist_f32.to_string(),
                            );
                        }
                    }
                    d.insert("prev_line".to_string(), a.line.to_string());
                    d.insert("line".to_string(), b.line.to_string());
                    if let Some(next) = trip_rows.get(i + 2) {
                        if let Some(id) = stop_id(next) {
                            d.insert("next_stop_id".to_string(), id);
                        }
                        d.insert("next_line".to_string(), next.line.to_string());
                        d.insert("next_stop_sequence".to_string(), next.sequence.to_string());
                        if next.dist_f32.is_finite() {
                            d.insert(
                                "next_shape_dist_traveled".to_string(),
                                next.dist_f32.to_string(),
                            );
                        }
                    }
                    if let Some(next2) = trip_rows.get(i + 3) {
                        if let Some(id) = stop_id(next2) {
                            d.insert("next2_stop_id".to_string(), id);
                        }
                        d.insert("next2_line".to_string(), next2.line.to_string());
                        d.insert(
                            "next2_stop_sequence".to_string(),
                            next2.sequence.to_string(),
                        );
                        if next2.dist_f32.is_finite() {
                            d.insert(
                                "next2_shape_dist_traveled".to_string(),
                                next2.dist_f32.to_string(),
                            );
                        }
                    }
                    for (prefix, row) in [
                        ("prev2", i.checked_sub(1).and_then(|j| trip_rows.get(j))),
                        ("prev", Some(a)),
                        ("current", Some(b)),
                        ("next", trip_rows.get(i + 2)),
                        ("next2", trip_rows.get(i + 3)),
                    ] {
                        let Some(row) = row else { continue };
                        let arrival_key = if prefix == "current" {
                            "arrival".to_string()
                        } else {
                            format!("{prefix}_arrival")
                        };
                        let departure_key = if prefix == "current" {
                            "departure".to_string()
                        } else {
                            format!("{prefix}_departure")
                        };
                        d.insert(arrival_key, row_time_label(row.arrival_secs, None));
                        d.insert(departure_key, row_time_label(row.departure_secs, None));
                    }
                    d.insert("prev_stop_sequence".to_string(), a.sequence.to_string());
                    d.insert("stop_sequence".to_string(), b.sequence.to_string());
                    d.insert(
                        "prev_shape_dist_traveled".to_string(),
                        a.dist_f32.to_string(),
                    );
                    d.insert("shape_dist_traveled".to_string(), b.dist_f32.to_string());
                    if let Some(value) = trip_constant_distance {
                        d.insert("trip_constant_value".to_string(), value.to_string());
                        d.insert("trip_stop_count".to_string(), trip_rows.len().to_string());
                    }
                    // The feed-summary branch (`finalize_stm_pending_with_tail`) writes affected_rows/example_trips;
                    // the pinpoint branch carries the same keys so the one template is populated in both branches.
                    {
                        d.insert("affected_rows".to_string(), "1".to_string());
                        d.insert("example_trips".to_string(), tid.to_string());
                    }
                    stm056_pending.push(n056);
                }
            }
        }
        const STM032_AGG_THRESHOLD: usize = 50;
        finalize_stm_pending_with_tail(
            &mut stm032_pending,
            stm032_tail,
            &mut st.notices,
            &mut st.counter,
            &file.name,
            "STM_032",
            "stop_sequence",
            "Each (trip_id, stop_sequence) pair must be unique in stop_times.txt.",
            "stop_sequence repeats — the same (trip_id, stop_sequence) violation repeats at high volume.",
            STM032_AGG_THRESHOLD,
        );
        // Above the threshold STM_056 becomes one feed summary again (a broken distance column can
        // fail millions of rows). The summary carries STM056_EXAMPLE_CAP row examples with their full
        // row context, so the planner page can still list and map real failing rows.
        const STM056_AGG_THRESHOLD: usize = 50;
        finalize_stm_pending_with_tail(
            &mut stm056_pending,
            stm056_tail,
            &mut st.notices,
            &mut st.counter,
            &file.name,
            "STM_056",
            "shape_dist_traveled",
            "Correct shape_dist_traveled in stop_times.txt so the values increase along stop_sequence.",
            "shape_dist_traveled does not increase along stop_sequence — the same distance-order violation repeats at high volume.",
            STM056_AGG_THRESHOLD,
        );
    }

    // stop_id_set = stop_first_line keys (same guards → exactly the same set).
    let mut index = StopTimesIndex {
        total_rows: st.total_rows,
        unsorted_seq_trips: st.unsorted_seq_trips,
        stop_first_line: st.stop_first_line,
        rows,
        ..Default::default()
    };
    index.has_stop_headsign_field = cols.stop_headsign.is_some();
    // Without a trustworthy row count (ZIP sizes are not trusted) the row list grows by
    // doubling, so up to half of it can be empty for the rest of the run: the current mdb-2014
    // (69.5M rows) held 134.5M slots, 1.49 GB unused through K6, where the peak is. The rows are
    // in place and row_trip is gone, so the shrink happens well below that peak; for large
    // blocks the allocator shrinks in place.
    if index.rows.capacity() - index.rows.len() > index.rows.len() / 8 {
        index.rows.shrink_to_fit();
    }
    index.stop_id_set = index.stop_first_line.keys().cloned().collect();
    index.stop_intern = st.stop_intern;
    index.stop_id_to_idx = st.stop_id_to_idx;
    index.stop_headsigns = st.stop_headsigns;
    index.flex_map = st.flex_map;
    index.boarding_restrictions = st.boarding_restrictions;
    let _t_maps = crate::timing::Timer::start("K2::st::fin::maps");
    // An empty trip_id does not enter the output. Every map gets the trips in the same order.
    let trips: Vec<(SmolStr, TripAgg)> =
        st.trips_agg.into_iter().filter(|(tid, _)| !tid.is_empty()).collect();
    let range = |agg: &TripAgg| (offsets[agg.idx as usize], offsets[agg.idx as usize + 1]);
    let ranges = || trips.iter().for_each(|(tid, agg)| {
        index.trip_ranges.insert(tid.clone(), range(agg));
    });
    let ids = || trips.iter().for_each(|(tid, _)| {
        index.trip_id_set.insert(tid.clone());
    });
    let lines = || trips.iter().for_each(|(tid, agg)| {
        index.trip_first_line.insert(tid.clone(), agg.first_line as u64);
    });
    let flags = || for (tid, agg) in &trips {
        if agg.continuous {
            index.continuous_trips.insert(tid.clone());
        }
        if runs.get(agg.idx as usize).is_some_and(|&r| r > 1) {
            index.scattered_trips.insert(tid.clone());
        }
    };
    #[cfg(feature = "parallel")]
    rayon::join(|| rayon::join(ranges, ids), || rayon::join(lines, flags));
    #[cfg(not(feature = "parallel"))]
    {
        let (mut ranges, mut ids, mut lines, mut flags) = (ranges, ids, lines, flags);
        ranges();
        ids();
        lines();
        flags();
    }
    drop(trips);
    drop(_t_maps);

    // STM_048: record the raw GTFS service-day violation BEFORE normalization.
    // K6 later converts the same rows to 24:xx for analytical continuity; this Spec notice must
    // not disappear because of that correction.
    for violation in index.find_raw_midnight_wraps() {
        let observed = format_gtfs_time(violation.observed_secs);
        let expected = violation.plausible_time();
        let previous = format_gtfs_time(violation.previous_secs);
        let mut notice = make_k2_notice(
            &mut st.counter, "STM_048", EntityType::Trip,
            Some(violation.trip_id.to_string()), None, &file.name,
            Some(violation.line), Some(violation.field), Some(observed.clone()),
            expected.clone(),
            match &expected {
                Some(expected) => format!("In trip '{}', row {} writes {} as {}; the previous time is {}. Use {} for the GTFS service day.",
                    violation.trip_id, violation.line, violation.field, observed, previous, expected),
                None => format!("In trip '{}', row {} writes {} as {}; the previous time is {}. Even past midnight the gap would be over 4 hours, so the times may be wrong.",
                    violation.trip_id, violation.line, violation.field, observed, previous),
            },
            if expected.is_some() {
                "Write after-midnight times as 24:00:00, 25:00:00, etc. instead of 00:xx."
            } else {
                CHECK_TIMES_REMEDIATION
            },
        );
        notice.details = Some(
            [
                ("trip_id".to_string(), violation.trip_id.to_string()),
                ("stop_id".to_string(), violation.stop_id.to_string()),
                ("previous_time".to_string(), previous),
                ("observed_time".to_string(), observed),
                match expected {
                    Some(expected) => ("expected_time".to_string(), expected),
                    None => ("message_variant".to_string(), "check_times".to_string()),
                },
            ]
            .into_iter()
            .collect(),
        );
        st.notices.push(notice);
    }

    for violation in index.find_raw_same_row_midnight_departures() {
        let observed = format_gtfs_time(violation.observed_secs);
        let expected = violation.plausible_time();
        let previous = format_gtfs_time(violation.previous_secs);
        let mut notice = make_k2_notice(
            &mut st.counter, "STM_049", EntityType::Trip,
            Some(violation.trip_id.to_string()), None, &file.name,
            Some(violation.line), Some(violation.field), Some(observed.clone()),
            expected.clone(),
            match &expected {
                Some(expected) => format!("In trip '{}', row {} writes departure_time as {}; the arrival_time of the same row is {}. Use {} for the GTFS service day.",
                    violation.trip_id, violation.line, observed, previous, expected),
                None => format!("In trip '{}', row {} writes departure_time as {}; the arrival_time of the same row is {}. Even past midnight the gap would be over 4 hours, so the times may be wrong.",
                    violation.trip_id, violation.line, observed, previous),
            },
            if expected.is_some() {
                "Write after-midnight departure times as 24:00:00+ instead of 00:xx."
            } else {
                CHECK_TIMES_REMEDIATION
            },
        );
        notice.details = Some(
            [
                ("trip_id".to_string(), violation.trip_id.to_string()),
                ("stop_id".to_string(), violation.stop_id.to_string()),
                ("previous_time".to_string(), previous),
                ("observed_time".to_string(), observed),
                match expected {
                    Some(expected) => ("expected_time".to_string(), expected),
                    None => ("message_variant".to_string(), "check_times".to_string()),
                },
            ]
            .into_iter()
            .collect(),
        );
        st.notices.push(notice);
    }

    index.add_malformed_time_context(&mut st.notices, &st.time_groups.raw);
    for mut summary in whole_file_times {
        index.add_malformed_time_context(&mut summary.examples, &st.time_groups.raw);
        st.notices.push(summary.into_notice());
    }
    index.add_midnight_context(&mut st.notices);
    index.add_missing_stop_time_context(&mut st.notices);
    index.add_continuous_service_context(&mut st.notices);
    index.add_invalid_distance_context(&mut st.notices);

    // ── trip_stop_set post-finalize construction (#38 peak-2) ──────────────────
    // TripAggs were dropped (stop_idx_set heaps freed); rebuild per-trip unique stop_idx sets
    // from trip_ranges+rows. Semantics are identical: same sets.
    crate::timing::mem_log("K2 before trip_stop_set rebuild (st.trips_agg freed)");
    if build_trip_stop_set {
        let _t_tss = crate::timing::Timer::start("K2::st::fin::trip_stop_set");
        let trips: Vec<_> = index.trip_ranges.iter().collect();
        let sets = filter_map_ordered(&trips, |&(tid, &(s, e))| {
            let mut set: Vec<u32> = index.rows[s as usize..e as usize]
                .iter()
                .map(|st| st.stop_idx)
                .filter(|&i| i != u32::MAX)
                .collect();
            set.sort_unstable();
            set.dedup();
            (!set.is_empty()).then(|| (tid.clone(), set))
        });
        drop(trips);
        for (tid, set) in sets {
            index.trip_stop_set.insert(tid, set);
        }
    } else {
        crate::timing::mem_note("trip_stop_set skipped: K4 consumer files absent");
    }
    crate::timing::mem_log("K2 after trip_stop_set rebuild");

    crate::timing::mem_log(
        "  stop_times: index finalized (rows placed, st.all_rows freed, maps built)",
    );
    index.log_mem_report();
    drop(_t_finalize);
    (index, st.notices)
}

#[allow(clippy::too_many_arguments)]
/// Full notices are kept for the first violating trips only; the rest of the rows are counted.
const PENDING_KEPT_TRIPS: usize = 50;

/// Trips an STM_018/019 feed summary lists (`example_<i>_*`, smallest trip_id, its first row).
const ROW_SUMMARY_EXAMPLE_TRIPS: usize = 10;
/// Pending length that triggers [`compact_row_pending`]; far above every summary threshold.
const ROW_PENDING_COMPACT_AT: usize = 4096;

/// Shrinks a per-row pending list (STM_018/019) that is certain to become a feed summary to
/// the rows the summary reads: the first row (smallest line) of each of the
/// `ROW_SUMMARY_EXAMPLE_TRIPS` smallest trip_ids. The other rows are only counted in
/// `dropped`. A dropped row never matters again: it is beaten by rows that stay. The rows
/// arrive unsorted (chunks), so the "first N trips" cut of [`PendingTail`] cannot be used.
/// tfs-1014 held 1.5M such notices per rule.
fn compact_row_pending(pending: &mut Vec<Notice>, dropped: &mut usize) {
    if pending.len() < ROW_PENDING_COMPACT_AT {
        return;
    }
    let before = pending.len();
    pending.retain(|n| n.entity_id.is_some() && n.line.is_some());
    pending.sort_by(|a, b| a.entity_id.cmp(&b.entity_id).then_with(|| a.line.cmp(&b.line)));
    pending.dedup_by(|later, first| later.entity_id == first.entity_id);
    pending.truncate(ROW_SUMMARY_EXAMPLE_TRIPS);
    *dropped += before - pending.len();
}

/// Rows of a per-row check that were counted but not built as notices (see `PENDING_KEPT_TRIPS`).
#[derive(Default)]
struct PendingTail {
    kept_trips: usize,
    rows: usize,
    /// Counted trips whose every stop carries one distance (STM_056 `constant_trips`).
    constant_trips: usize,
}

impl PendingTail {
    /// Whether this violation is built as a notice. `trip` holds the decision for the current
    /// trip (taken at its first violation), so a trip is either kept whole or counted whole.
    fn keep(&mut self, trip: &mut Option<bool>, constant: bool) -> bool {
        let keep = *trip.get_or_insert_with(|| {
            let keep = self.kept_trips < PENDING_KEPT_TRIPS;
            if keep {
                self.kept_trips += 1;
            } else if constant {
                self.constant_trips += 1;
            }
            keep
        });
        if !keep {
            self.rows += 1;
        }
        keep
    }
}

/// Emits a per-row pending list: one notice per row up to `threshold`, one feed summary above it.
/// `tail` holds rows that were counted but not built ([`PendingTail`], [`compact_row_pending`]);
/// both cut only lists already above the threshold, so a list at or below it is complete.
#[allow(clippy::too_many_arguments)]
fn finalize_stm_pending_with_tail(
    pending: &mut Vec<Notice>,
    tail: PendingTail,
    notices: &mut Vec<Notice>,
    counter: &mut u32,
    file_name: &str,
    rule_id: &str,
    field: &str,
    remediation: &str,
    summary: &str,
    threshold: usize,
) {
    let n = pending.len() + tail.rows;
    if n > threshold {
        // The pending list comes from HashMap/chunk iteration, so a raw take(5) is not deterministic.
        // Sort first, then take the first 5. One trip may have multiple violating rows; duplicates must
        // not fill the sample list.
        let mut examples: Vec<String> =
            pending.iter().filter_map(|x| x.entity_id.clone()).collect();
        examples.sort_unstable();
        examples.dedup();
        examples.truncate(5);
        let summary_message = if rule_id == "STM_056" {
            let mut violation_examples: Vec<String> = pending
                .iter()
                .filter_map(|notice| {
                    let trip_id = notice.entity_id.as_deref()?;
                    let line = notice.line?;
                    let observed = notice.observed_value.as_deref()?;
                    let expected = notice.expected_value.as_deref()?;
                    Some(format!(
                        "{trip_id} (line {line}: {observed}, expected {expected})"
                    ))
                })
                .collect();
            violation_examples.sort_unstable();
            violation_examples.dedup();
            violation_examples.truncate(3);
            // The count is written out so each length has its own template in the Turkish
            // dictionary (a one-example template must not swallow a longer list).
            let examples = match violation_examples.len() {
                0 => String::new(),
                1 => format!(" First example: {}.", violation_examples[0]),
                k => format!(" First {k} examples: {}.", violation_examples.join("; ")),
            };
            format!(
                "In {n} stop_times rows, shape_dist_traveled of the next stop_sequence in the same \
                 trip is less than or equal to the previous stop. The value must increase along \
                 stop_sequence.{examples}"
            )
        } else {
            format!("{n} stop_times rows: {summary}")
        };
        let mut notice = make_k2_notice(
            counter,
            rule_id,
            EntityType::Feed,
            None,
            None,
            file_name,
            None,
            Some(field),
            Some(n.to_string()),
            None,
            summary_message,
            remediation,
        );
        let mut d = std::collections::BTreeMap::new();
        d.insert("affected_rows".to_string(), n.to_string());
        if !examples.is_empty() {
            d.insert("example_trips".to_string(), examples.join(", "));
        }
        if matches!(rule_id, "STM_018" | "STM_019") {
            let mut rows: Vec<&Notice> = pending
                .iter()
                .filter(|notice| notice.entity_id.is_some() && notice.line.is_some())
                .collect();
            rows.sort_by(|a, b| {
                a.entity_id
                    .cmp(&b.entity_id)
                    .then_with(|| a.line.cmp(&b.line))
            });
            let mut last_trip: Option<&str> = None;
            let mut index = 0;
            for row in rows {
                let trip = row.entity_id.as_deref().unwrap_or_default();
                if last_trip == Some(trip) {
                    continue;
                }
                last_trip = Some(trip);
                d.insert(format!("example_{index}_trip"), trip.to_string());
                d.insert(
                    format!("example_{index}_line"),
                    row.line.unwrap_or_default().to_string(),
                );
                if let Some(value) = row.observed_value.as_ref() {
                    d.insert(format!("example_{index}_observed"), value.clone());
                }
                if let Some(value) = row.expected_value.as_ref() {
                    d.insert(format!("example_{index}_expected"), value.clone());
                }
                index += 1;
                if index == ROW_SUMMARY_EXAMPLE_TRIPS {
                    break;
                }
            }
        }
        if rule_id == "STM_056" {
            add_stm056_examples(pending, tail.constant_trips, &mut d);
        }
        notice.details = Some(d.into());
        notices.push(notice);
    } else {
        notices.append(pending);
    }
}

/// Maximum number of row examples in an STM_056 feed summary.
const STM056_EXAMPLE_CAP: usize = 50;

/// Writes up to [`STM056_EXAMPLE_CAP`] row examples into an STM_056 feed summary as
/// `example_<i>_*` keys. Rows are taken round-robin over trips (trip_id order, then line), so
/// every trip contributes its first failing row before any trip contributes a second one.
/// Each example copies the pinpoint row's details except the per-summary counters.
fn add_stm056_examples(
    pending: &[Notice],
    counted_constant_trips: usize,
    d: &mut std::collections::BTreeMap<String, String>,
) {
    // Trips whose every stop carries one and the same distance, across the whole feed.
    let constant_trips: std::collections::HashSet<&str> = pending
        .iter()
        .filter(|n| {
            n.details
                .as_ref()
                .is_some_and(|d| d.get("trip_constant_value").is_some())
        })
        .filter_map(|n| n.entity_id.as_deref())
        .collect();
    let constant_trip_count = constant_trips.len() + counted_constant_trips;
    if constant_trip_count > 0 {
        d.insert(
            "constant_trips".to_string(),
            constant_trip_count.to_string(),
        );
    }
    let mut rows: Vec<&Notice> = pending
        .iter()
        .filter(|notice| notice.entity_id.is_some() && notice.line.is_some())
        .collect();
    rows.sort_by(|a, b| {
        a.entity_id
            .cmp(&b.entity_id)
            .then_with(|| a.line.cmp(&b.line))
    });
    let mut by_trip: Vec<Vec<&Notice>> = Vec::new();
    for row in rows {
        match by_trip.last_mut() {
            Some(group) if group[0].entity_id == row.entity_id => group.push(row),
            _ => by_trip.push(vec![row]),
        }
    }
    let mut index = 0;
    let mut round = 0;
    while index < STM056_EXAMPLE_CAP {
        let mut took_any = false;
        for group in &by_trip {
            let Some(row) = group.get(round) else {
                continue;
            };
            took_any = true;
            let prefix = format!("example_{index}_");
            d.insert(
                format!("{prefix}trip"),
                row.entity_id.clone().unwrap_or_default(),
            );
            d.insert(
                format!("{prefix}line"),
                row.line.unwrap_or_default().to_string(),
            );
            if let Some(value) = row.observed_value.as_ref() {
                d.insert(format!("{prefix}observed"), value.clone());
            }
            if let Some(value) = row.expected_value.as_ref() {
                d.insert(format!("{prefix}expected"), value.clone());
            }
            if let Some(details) = row.details.as_ref() {
                for (key, value) in details.iter() {
                    if matches!(key, "affected_rows" | "example_trips" | "line") {
                        continue;
                    }
                    d.insert(format!("{prefix}{key}"), value.to_string());
                }
            }
            index += 1;
            if index == STM056_EXAMPLE_CAP {
                break;
            }
        }
        if !took_any {
            break;
        }
        round += 1;
    }
}

// This validator carries raw value, field, and trip-row context together; a one-use parameter
// struct would not make the emitted notice's sources clearer.
#[allow(clippy::too_many_arguments)]
fn parse_pickup_dropoff_col(
    raw: &str,
    notices: &mut Vec<gtfs_core::Notice>,
    counter: &mut u32,
    rule_id: &str,
    field: &str,
    trip_id: &str,
    line: u64,
    file_name: &str,
) -> Option<u32> {
    match parse_u32_raw(raw, field) {
        Ok(v) => {
            if let Some(val) = v {
                if val > 3 {
                    let entity_id = (!trip_id.is_empty()).then(|| trip_id.to_string());
                    notices.push(make_k2_notice(
                        counter,
                        rule_id,
                        EntityType::Trip,
                        entity_id,
                        None,
                        file_name,
                        Some(line),
                        Some(field),
                        Some(val.to_string()),
                        Some("0-3".to_string()),
                        format!("{field} must be one of 0, 1, 2, 3."),
                        "Set the field to a valid GTFS pickup/drop-off enum value (0-3).",
                    ));
                }
            }
            v
        }
        Err(err) => {
            let entity_id = (!trip_id.is_empty()).then(|| trip_id.to_string());
            notices.push(make_k2_notice(
                counter,
                rule_id,
                EntityType::Trip,
                entity_id,
                None,
                file_name,
                Some(line),
                Some(field),
                Some(raw.to_string()),
                Some("0-3".to_string()),
                err,
                "Set the field to a valid GTFS pickup/drop-off enum value (0-3).",
            ));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    /// The first chunk must respect the target size. The header check used to run once on the
    /// still-empty buffer, so the reader kept going to EOF and held the whole body in memory.
    #[cfg(feature = "parallel")]
    #[test]
    fn bounded_chunk_reader_splits_the_first_chunk() {
        let mut body = String::from("trip_id,stop_id\n");
        for t in 0..200 {
            for s in 0..5 {
                body.push_str(&format!("T{t},S{s}\n"));
            }
        }
        let mut reader = Cursor::new(body.into_bytes());
        let mut pending = Vec::new();
        let mut eof = false;
        let (first, _) = read_bounded_trip_chunk(&mut reader, &mut pending, 100, Some(0), true, &mut eof)
            .unwrap()
            .unwrap();
        assert!(!eof, "the first chunk read the whole body");
        assert!(first.len() < 200, "first chunk is {} bytes", first.len());
        let last_row = first[..first.len() - 1].rsplit(|&b| b == b'\n').next().unwrap();
        let next_row = pending.split(|&b| b == b'\n').next().unwrap();
        assert_ne!(
            last_row.split(|&b| b == b',').next(),
            next_row.split(|&b| b == b',').next(),
            "a trip was split across chunks"
        );
    }

    /// Reading that fails half-way keeps the same rows in the parallel readers as in the serial one,
    /// wherever it breaks off (in a value, inside quotes, between CR and LF).
    #[cfg(feature = "parallel")]
    #[test]
    fn a_broken_stream_keeps_the_rows_the_serial_reader_keeps() {
        struct Broken<'a>(&'a [u8]);
        impl Read for Broken<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.0.is_empty() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "broken"));
                }
                self.0.read(buf)
            }
        }
        fn rows<R: Read>(reader: R) -> Vec<Vec<Vec<u8>>> {
            let mut reader = ZipCsvReader::with_limits(reader, usize::MAX, None);
            let (mut out, mut row) = (Vec::new(), Vec::new());
            while reader.next_record(&mut row) {
                out.push(row.clone());
            }
            out
        }
        for end in ["\n", "\r\n", "\r"] {
            let body = ["trip_id,stop_id", "T1,S1", "T1,\"a\nb\r\nc\"", "", "T2,\"x\"\"y\"", "T2,S3", ""].join(end);
            for cut in 0..=body.len() {
                let part = &body.as_bytes()[..cut];
                let mut reader = UntilError { inner: Broken(part), failed: false, damage: None };
                let mut kept = Vec::new();
                read_body(&mut reader, &mut kept).unwrap();
                assert!(reader.failed);
                assert_eq!(kept, part);
                let mut quoted = QuotedBreaks::default();
                quoted.scan(&kept, true);
                cut_row(&mut kept, &quoted.breaks);
                assert_eq!(rows(kept.as_slice()), rows(Broken(part)), "{end:?} cut at {cut}");
            }
        }
    }

    /// However a body is cut, the pieces must read as the whole body does: same rows, same line
    /// numbers, no trip in two pieces. Bodies mix quoted line breaks, escaped and stray quotes,
    /// commas in quotes before trip_id, blank lines and CRLF.
    #[cfg(feature = "parallel")]
    #[test]
    fn pieces_read_like_the_whole_body() {
        fn rows(body: &[u8], first_line: u64) -> Vec<(u64, Vec<Vec<u8>>)> {
            let mut reader = ZipCsvReader::new(Cursor::new(body));
            let (mut fields, mut out) = (Vec::new(), Vec::new());
            while reader.next_record(&mut fields) {
                // Blank lines only: a cut-off line of one field is a row.
                if fields.len() > 1 || !fields[0].is_empty() {
                    out.push((first_line + reader.line() - 1, fields.clone()));
                }
            }
            assert!(!reader.unclosed, "a piece ends inside quotes");
            out
        }
        const NOTES: [&str; 9] = [
            "x", "", "\"a,b\"", "\"line\nT7,S1\"", "\"say \"\"hi\"\"\nT8\"", "12\" wide", "\"\"",
            "\"\n\n\"", "\"\"\"q\"\"\"",
        ];
        let mut seed = 1u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut cuts = 0;
        for round in 0..400 {
            let eol = ["\n", "\r\n"][round % 2];
            let mut body = format!("{}note,trip_id,headsign{eol}", ["", "\n", "\r\n\n"][rnd(3)]);
            for trip in 0..rnd(25) + 1 {
                for _ in 0..rnd(6) + 1 {
                    let quote = ["", "\""][trip % 2];
                    body += &format!("{},{quote}T{trip}{quote},{}{eol}", NOTES[rnd(9)], NOTES[rnd(9)]);
                    if rnd(8) == 0 {
                        body += eol;
                    }
                }
            }
            if rnd(3) == 0 {
                body.truncate(body.trim_end().len());
            }
            if round % 3 == 0 {
                // A file cut off in the first field of its last row.
                if !body.ends_with('\n') {
                    body += eol;
                }
                body += "cut";
            }
            let body = body.into_bytes();
            let (start, lines) = data_start_after_header(&body).expect("header");
            let whole = rows(&body[start..], 1 + lines);
            if round % 3 == 0 {
                assert_eq!(whole.last().map(|row| row.1.clone()), Some(vec![b"cut".to_vec()]));
            }

            let check = |pieces: Vec<Vec<(u64, Vec<Vec<u8>>)>>, how: &str| {
                for pair in pieces.windows(2) {
                    if let (Some(a), Some(b)) = (pair[0].last(), pair[1].first()) {
                        assert_ne!(a.1.get(1), b.1.get(1), "{how}: a trip is in two pieces");
                    }
                }
                let text = String::from_utf8_lossy(&body);
                assert_eq!(pieces.concat(), whole, "{how} differs from the whole body:\n{text}");
            };
            let ranges = split_body_at_trip_boundaries(&body, Some(1), 5);
            cuts += ranges.len() - 1;
            check(ranges.iter().map(|&(a, b, l)| rows(&body[a..b], l)).collect(), "split");

            let mut reader = Cursor::new(&body);
            let (mut pending, mut eof, mut first) = (Vec::new(), false, true);
            let (mut pieces, mut line) = (Vec::new(), 1u64);
            let target = rnd(120) + 1;
            // 64 KB reads would swallow the body at once.
            let mut slow = SlowReader(&mut reader);
            while let Some((chunk, quoted)) =
                read_bounded_trip_chunk(&mut slow, &mut pending, target, Some(1), first, &mut eof).unwrap()
            {
                let (from, skipped) = match first.then(|| data_start_after_header(&chunk)).flatten() {
                    Some(found) => {
                        first = false;
                        found
                    }
                    None if first => (chunk.len(), count_breaks(&chunk)),
                    None => (0, 0),
                };
                line += skipped;
                for (a, b, l) in split_chunk_at_trip_boundaries(&chunk, Some(1), 3, from, line, &quoted).0 {
                    pieces.push(rows(&chunk[a..b], l));
                }
                line += count_breaks(&chunk[from..]);
                cuts += 1;
                if eof {
                    break;
                }
            }
            pieces.retain(|p| !p.is_empty());
            check(pieces, "chunks");
        }
        assert!(cuts > 2000, "only {cuts} cuts");
    }

    /// The findings must not depend on how many pieces the file is read in, also when the rows of
    /// a trip are scattered over it (`STM_036`) or it has many broken values (`ARC_033`).
    #[cfg(feature = "parallel")]
    #[test]
    fn findings_do_not_depend_on_the_number_of_pieces() {
        use std::io::Write;
        let mut seed = 7u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let headers = vec![
            "trip_id", "arrival_time", "departure_time", "stop_id", "stop_sequence", "stop_headsign",
        ];
        let (mut scattered, mut broken, mut grouped, mut whole_file) = (0, 0, 0, 0);
        for round in 0..100 {
            // Every tenth feed writes every time `HH:MM`: one STM_003/004 for the file.
            let all_bad = round % 10 == 9;
            let mut body = headers.join(",") + ["\n", "\r"][usize::from(round % 4 > 1)];
            let trips = rnd(30) + 2;
            let mut seq = vec![0usize; trips + 1];
            let mut data_rows = 0;
            for _ in 0..rnd(300) + 20 {
                let t = rnd(trips + 1);
                for _ in 0..rnd(4) + 1 {
                    seq[t] += rnd(12);
                    if rnd(40) == 0 {
                        seq[t] = 0;
                    }
                    let trip = if t == 0 { String::new() } else { format!("T{t}") };
                    let time = match rnd(8) {
                        _ if all_bad => format!("{:02}:{:02}", 5 + rnd(3), rnd(60)),
                        0 => format!("{:02}:{:02}", 5 + rnd(3), rnd(60)),
                        _ => format!("{:02}:{:02}:00", 5 + rnd(3), rnd(60)),
                    };
                    let seq = if rnd(15) == 0 { "x".to_string() } else { seq[t].to_string() };
                    let stop = if rnd(20) == 0 { String::new() } else { format!("S{}", rnd(50)) };
                    let sign = match rnd(6) {
                        0 | 2 | 3 => format!("Gate \"{}\"", rnd(400)),
                        1 => ["\"two\nlines\"", "\"two\rlines\""][rnd(2)].to_string(),
                        _ => "Centre".to_string(),
                    };
                    let eol = match round % 4 {
                        0 | 1 => "\n",
                        2 => "\r",
                        _ => ["\n", "\r\n", "\r"][rnd(3)],
                    };
                    body += &format!("{trip},{time},{time},{stop},{seq},{sign}{eol}");
                    // Rows that are reported and skipped, also inside a trip.
                    data_rows += 1;
                    if round % 3 == 0 && data_rows % 5 == 0 {
                        body += &[headers.join(","), " , ,,,,".to_string()][data_rows % 2];
                        body += eol;
                    }
                }
            }
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            writer
                .start_file("stop_times.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(body.as_bytes()).unwrap();
            let zip = writer.finish().unwrap().into_inner();
            let mut file = make_file(headers.clone(), vec![]);
            let run = |file: &RawFile| {
                let (index, notices) =
                    validate_stop_times(file, Some((&zip[..]).into()), false);
                let mut trips: Vec<String> = index
                    .iter_trips()
                    .map(|(t, rows)| {
                        let rows = rows.iter().map(|r| {
                            let stop = index.stop_intern.get(r.stop_idx as usize);
                            (r.line, r.sequence, r.arrival_secs, stop)
                        });
                        format!("{t} {:?}", rows.collect::<Vec<_>>())
                    })
                    .collect();
                trips.sort();
                let mut notices: Vec<String> = notices
                    .iter()
                    .map(|n| {
                        let mut n = n.clone();
                        n.id = Default::default();
                        serde_json::to_string(&n).unwrap()
                    })
                    .collect();
                notices.sort();
                (trips, notices, index.unsorted_seq_trips)
            };
            file.bytes = body.len() as _;
            file.raw_text = None;
            file.zip_entry_name = Some("stop_times.txt".to_string());
            let pieces = run(&file);
            // A body held as text is read in one go.
            file.zip_entry_name = None;
            file.raw_text = Some(body);
            let whole = run(&file);
            scattered += whole.2.len();
            broken += whole.1.iter().filter(|n| n.contains("ungrouped_rows")).count();
            grouped += whole.1.iter().filter(|n| n.contains("instance_count")).count();
            whole_file += whole.1.iter().filter(|n| n.contains("\"affected_rows\"") && n.contains("STM_00")).count();
            assert_eq!(pieces.2, whole.2, "round {round}: STM_036 trips differ");
            assert_eq!(pieces.1, whole.1, "round {round}: findings differ");
            assert_eq!(pieces.0, whole.0, "round {round}: rows differ");
        }
        assert!(
            scattered > 500 && broken > 20 && grouped > 500 && whole_file == 20,
            "{scattered} trips, {broken} feeds past the group limit, {grouped} grouped times, \
             {whole_file} whole-file times"
        );
    }

    /// STM_036: a row with stop_sequence 4294967295 (`u32::MAX`, "no number") does not hide that
    /// the row after it is lower than the row before it.
    #[test]
    fn the_largest_stop_sequence_does_not_reset_the_order_check() {
        let row = |stop: &'static str, seq: &'static str| vec!["T1", "08:00:00", "08:00:00", stop, seq];
        let file = make_file(
            vec!["trip_id", "arrival_time", "departure_time", "stop_id", "stop_sequence"],
            vec![row("S1", "2"), row("S2", "4294967295"), row("S3", "1"), row("S4", "3")],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let found: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_036").collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line, Some(4));
        assert_eq!(found[0].observed_value.as_deref(), Some("1 @ 'S3'"));
    }

    /// A row called plain must be one that every check it skips passes over; every character up to
    /// U+3000 is tried at both ends and in the middle of a value.
    #[test]
    fn a_plain_row_has_nothing_for_the_checks_it_skips() {
        let headers = vec!["trip_id".to_string(), "stop_id".to_string()];
        let mut plain = 0;
        let values = (0..=0x3000).filter_map(char::from_u32).flat_map(|c| {
            [format!("{c}"), format!("{c}ab"), format!("a{c}b"), format!("ab{c}")]
        });
        for value in values.chain([String::new()]) {
            let row = [Cow::Borrowed(""), Cow::Borrowed(value.as_str())];
            if !is_plain_row(&row) {
                continue;
            }
            plain += 1;
            let cells = || row.iter().map(|v| v.as_ref());
            assert!(!row.iter().all(|v| v.trim().is_empty()), "ARC_018 {value:?}");
            assert_eq!(crate::k1_parse::arc021_bad_char(cells()), None, "ARC_021 {value:?}");
            assert_eq!(crate::k1_parse::arc030_bad_whitespace(cells()), None, "ARC_030 {value:?}");
            let mut st = StChunk::default();
            st.dq016.observe(2, cells(), &headers);
            st.arc037.observe(2, cells(), &headers);
            st.arc032.observe(2, cells(), &headers);
            assert_eq!((st.dq016.rows, st.arc037.rows, st.arc032.rows), (0, 0, 0), "{value:?}");
        }
        // 95 printable characters, less the space, `<` and `&`; each fits all four shapes. A
        // space is plain in the middle only.
        assert_eq!(plain, 92 * 4 + 1);
        assert!(!is_plain_row(&[]) && !is_plain_row(&[Cow::Borrowed(""), Cow::Borrowed("")]));
    }

    /// `plain_line` takes only lines that `next_record` reads as the same plain values, and leaves
    /// the reader where `next_record` would.
    #[test]
    fn a_plain_line_is_the_record_the_reader_gives() {
        let (mut plain, mut other) = (0, 0);
        let mut check = |line: &[u8]| {
            let body = [line, b"\nnext,row,3\n"].concat();
            let mut reader = ZipCsvReader::new(&body[..]);
            let mut expected = ZipCsvReader::new(&body[..]);
            // The first call only looks at the window, so it has to be filled.
            let filled = reader.next_byte();
            assert!(filled.is_some());
            reader.pos = 0;
            let mut fields = Vec::new();
            assert!(expected.next_record(&mut fields));
            let Some(found) = reader.plain_line::<false>(3) else {
                other += 1;
                return;
            };
            plain += 1;
            let values: Vec<&[u8]> = (0..3).map(|i| found.value(&reader.buf, Some(i))).collect();
            assert_eq!(values, fields, "{line:?}");
            assert!(found.value(&reader.buf, None).is_empty());
            let row: Vec<Cow<'_, str>> = fields.iter().map(|f| String::from_utf8_lossy(f)).collect();
            assert!(is_plain_row(&row) || row.iter().all(|v| v.is_empty()), "{line:?}");
            reader.take_plain_line(&found);
            assert_eq!((reader.line(), reader.records_seen), (expected.line(), expected.records_seen));
            let mut next = Vec::new();
            loop {
                let more = expected.next_record(&mut fields);
                assert_eq!(reader.next_record(&mut next), more, "{line:?}");
                assert_eq!((&next, reader.line()), (&fields, expected.line()), "{line:?}");
                if !more {
                    break;
                }
            }
        };
        for b in 0..=255u8 {
            for at in 0..=9 {
                let mut line = b"T1,ab,cd9".to_vec();
                line.insert(at, b);
                check(&line);
            }
        }
        for line in ["a,b,c\r", ",,", ",,\r", "a,b", "a,b,c,d", "", "a, b,c", "a,b ,c", "a,b c,d"] {
            check(line.as_bytes());
        }
        // Quoted values: every byte at every place of a line with one, two and three of them.
        for quoted in ["\"T1\",ab,cd9", "T1,\"a,b\",cd9", "T1,ab,\"cd9\"", "\"\",\"ab\",\"9\""] {
            for b in 0..=255u8 {
                for at in 0..=quoted.len() {
                    let mut line = quoted.as_bytes().to_vec();
                    line.insert(at, b);
                    check(&line);
                }
            }
        }
        for line in [
            "\"a\",\"b\",\"c\"\r", "\"\",\"\",\"\"", "\"a\"\"b\",c,d", "\"a\"b,c,d", "a\"b\",c,d", "\"a,b,c",
            "\" a\",b,c", "\"a \",b,c", "\"a\" ,b,c", " \"a\",b,c", "a,b,\"c\nd\"", "a,b,\"c", "\"a,b\",\"c,d\",\",\"",
            "\"a\n,b,c", "\"a\r\n,b,c", "a,\"b\n,c",
        ] {
            check(line.as_bytes());
        }
        assert!(plain > 4000 && other > 5000, "{plain} plain, {other} other");
        // A line that goes on after the window is left to `next_record`.
        let mut cut = ZipCsvReader::new(&b"a,b,c"[..]);
        cut.next_byte();
        cut.pos = 0;
        assert!(cut.plain_line::<false>(3).is_none());
    }

    #[test]
    fn plain_values_parse_like_the_full_parsers() {
        let pieces = ["", "0", "7", "9", "59", "60", "08", "24", "99", "123", ":", ".", "-", "+", "e", "x", " "];
        let (mut times, mut numbers) = (0, 0);
        let mut check = |text: &str| {
            if let Some(secs) = plain_time(text.as_bytes()) {
                times += 1;
                let (h, m, s) = parse_gtfs_time_raw(text, "").unwrap().unwrap();
                assert_eq!(secs, h * 3600 + m * 60 + s, "{text}");
            }
            if let Some(value) = plain_decimal(text.as_bytes()) {
                numbers += 1;
                assert_eq!(value.to_bits(), text.parse::<f64>().unwrap().to_bits(), "{text}");
            }
        };
        for a in pieces {
            for b in pieces {
                for c in pieces {
                    for d in pieces {
                        check(&format!("{a}{b}{c}{d}"));
                        check(&format!("{a}:{b}:{c}{d}"));
                    }
                }
            }
        }
        let mut seed = 11u64;
        for _ in 0..200_000 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let digits = format!("{}", (seed >> 8) % 10u64.pow(1 + (seed >> 60) as u32));
            check(&digits);
            let at = (seed >> 40) as usize % digits.len() + 1;
            check(&format!("{}.{}", &digits[..at], &digits[at..]));
        }
        assert!(times > 50 && numbers > 300_000, "{times} times, {numbers} numbers");
    }

    /// Ordinary rows do not reach the row handler, and rows without a timepoint are still counted
    /// once STM_050 has its examples (the pieces in the other tests are too short for that).
    #[test]
    fn ordinary_rows_are_read_as_plain_rows() {
        let headers = vec!["trip_id", "arrival_time", "departure_time", "stop_id", "stop_sequence", "timepoint"];
        let mut body = headers.join(",") + "\n";
        for i in 0..5000 {
            let timepoint = ["", "1", "0"][i % 3];
            body += &format!("T{},08:00:00,08:00:30,S{},{},{timepoint}\r\n", i / 20, i % 20, i % 20);
        }
        let file = make_file(headers, vec![]);
        let cols = Cols::from_headers(&file.headers);
        let source = RowSource { file: &file, cols: &cols, has_flex_cols: false };
        let mut st = StChunk { stm050_examples: vec![Default::default(); STM050_EXAMPLES], ..StChunk::default() };
        let handled = std::cell::Cell::new(0);
        let mut reader = ZipCsvReader::new(body.as_bytes());
        read_rows(&mut reader, &mut st, &source, 1, true, |_, _, _| handled.set(handled.get() + 1));
        // One row at most for each time the 64 KB window is filled.
        assert!(handled.get() <= body.len() / 65_536 + 1, "{} rows handled", handled.get());
        assert_eq!(st.total_rows + handled.get(), 5000);
        assert!((1667 - handled.get()..=1667).contains(&(st.stm050_empty as usize)), "{}", st.stm050_empty);
        assert_eq!((st.trips_agg.len(), st.stop_intern.len()), (250, 20));
    }

    /// Rows read by `PlainRows` leave the same index and the same findings as the row handler,
    /// which reads every row of a body held as text.
    #[test]
    fn plain_rows_leave_what_the_row_handler_leaves() {
        use std::io::Write;
        let mut seed = 5u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        // Column, its usual values and its odd ones.
        type Column = (&'static str, &'static [&'static str], &'static [&'static str]);
        let columns: [Column; 17] = [
            ("trip_id", &[], &["", "T1", "T2", " T3", "T\u{e9}"]),
            ("arrival_time", &[], &["", "25:10:00", "7:05:00", "007:05:00", "08:60:00", "08:00", "123:00:00"]),
            ("departure_time", &[], &["", "25:10:00", "7:05:00", "08:00:60", "ab:cd:ef"]),
            ("stop_id", &[], &["", "S1", "S 2", "nowhere"]),
            ("stop_sequence", &[], &["", "0", "-1", "+3", "1", "4294967295", "4294967296", "999999999", "007", "x"]),
            ("stop_headsign", &["", "Centre", "North"], &["A!", "50%", "a_b", "\"Q\"", "<b>", "A&B"]),
            ("pickup_type", &["", "0", "1"], &["2", "3", "4", "01", "x"]),
            ("drop_off_type", &["", "0", "1"], &["2", "3", "4", "x"]),
            ("continuous_pickup", &["", "1"], &["0", "2", "3", "9"]),
            ("continuous_drop_off", &["", "1"], &["0", "2", "3", "9"]),
            ("shape_dist_traveled", &["", "0", "12.5", "431.77700000000004"], &["-1", "-0", "1e3", "nan", ".5", "5.", "1.2.3"]),
            ("timepoint", &["", "0", "1"], &["2", "x"]),
            ("start_pickup_drop_off_window", &[""], &["08:00:00", "x"]),
            ("end_pickup_drop_off_window", &[""], &["09:00:00"]),
            ("location_id", &[""], &["L1"]),
            ("pickup_booking_rule_id", &[""], &["B1"]),
            ("extra", &["", "q"], &["~", "a\u{1}b", "a\tb"]),
        ];
        let mut findings = std::collections::BTreeMap::<String, usize>::new();
        for round in 0..150 {
            let mut used: Vec<Column> = columns
                .into_iter()
                .enumerate()
                .filter(|(i, _)| *i < 5 || rnd(2) == 0)
                .map(|(_, column)| column)
                .collect();
            if rnd(3) == 0 {
                let by = rnd(used.len());
                used.rotate_left(by);
            }
            let odd = [0, 400, 60, 12][round % 4];
            let long_ids = rnd(3) == 0;
            let headers: Vec<&str> = used.iter().map(|c| c.0).collect();
            let mut body = headers.join(",") + "\n";
            // Some feeds have more than STM050_EXAMPLES rows in every piece, and in some the rows of
            // two trips alternate.
            let trips = if round % 10 == 0 { 700 } else { rnd(60) + 5 };
            let alternate = rnd(3) == 0;
            for first_trip in 0..trips {
                let without_times = rnd(4) == 0;
                for stop in 0..rnd(9) + 1 {
                    let trip = first_trip + usize::from(alternate && stop % 2 == 1);
                    let minute = 300 + first_trip * 7 % 1000 + stop * 3;
                    let row: Vec<String> = used
                        .iter()
                        .map(|&(name, usual, odd_values)| {
                            if odd > 0 && rnd(odd) == 0 {
                                return odd_values[rnd(odd_values.len())].to_string();
                            }
                            match name {
                                "trip_id" if long_ids => format!("a-trip-id-of-more-than-22-bytes-{trip}"),
                                "trip_id" => format!("T{trip}"),
                                "arrival_time" | "departure_time" if without_times && stop % 3 == 1 => String::new(),
                                "arrival_time" => format!("{:02}:{:02}:00", minute / 60, minute % 60),
                                "departure_time" => format!("{:02}:{:02}:30", minute / 60, minute % 60),
                                "stop_id" => format!("S{}", (stop + trip % 3) % 12),
                                "stop_sequence" => (stop + 1).to_string(),
                                _ => usual[rnd(usual.len())].to_string(),
                            }
                        })
                        .collect();
                    body += &row.join(",");
                    body += ["\n", "\n", "\r\n"][rnd(3)];
                    if odd > 0 && rnd(odd * 4) == 0 {
                        body += &["\n".to_string(), headers.join(",") + "\n", "x\n".to_string()][rnd(3)];
                    }
                }
            }
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            writer.start_file("stop_times.txt", zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
            let zip = writer.finish().unwrap().into_inner();
            let mut file = make_file(headers, vec![]);
            let has_booking_rules = rnd(3) == 0;
            let run = |file: &RawFile| {
                let (index, notices) =
                    validate_stop_times(file, Some((&zip[..]).into()), has_booking_rules);
                let mut rows: Vec<String> = index
                    .iter_trips()
                    .flat_map(|(trip, rows)| rows.iter().map(move |row| (trip, row)))
                    .map(|(trip, row)| {
                        let stop = index.stop_intern.get(row.stop_idx as usize);
                        let sign = index.stop_headsigns.get(row.line);
                        let limits = index.boarding_restrictions.get(&row.line);
                        let flex = index.flex_map.get(&row.line);
                        format!(
                            "{trip} {stop:?} {} {} {} {} {} {sign:?} {limits:?} {flex:?}",
                            row.line, row.sequence, row.arrival_secs, row.departure_secs, row.dist_f32
                        )
                    })
                    .collect();
                rows.sort();
                let mut notices: Vec<String> = notices
                    .into_iter()
                    .map(|mut n| {
                        n.id = Default::default();
                        serde_json::to_string(&n).unwrap()
                    })
                    .collect();
                notices.sort();
                let mut first_lines = [
                    index.stop_first_line.iter().map(|(id, line)| format!("{id} {line}")).collect::<Vec<_>>(),
                    index.trip_first_line.iter().map(|(id, line)| format!("{id} {line}")).collect(),
                    index.continuous_trips.iter().map(|id| id.to_string()).collect(),
                ];
                first_lines.iter_mut().for_each(|list| list.sort());
                (rows, notices, first_lines, index.unsorted_seq_trips, index.total_rows)
            };
            file.raw_text = None;
            file.zip_entry_name = Some("stop_times.txt".to_string());
            let from_zip = run(&file);
            file.zip_entry_name = None;
            file.raw_text = Some(body);
            let from_text = run(&file);
            for notice in &from_text.1 {
                let id = notice.split("\"rule_id\":\"").nth(1).unwrap_or_default();
                *findings.entry(id.split('"').next().unwrap_or_default().to_string()).or_default() += 1;
            }
            assert_eq!(from_zip.1, from_text.1, "round {round}: findings differ");
            assert_eq!(from_zip.0, from_text.0, "round {round}: rows differ");
            assert_eq!(from_zip.2, from_text.2, "round {round}: trips or stops differ");
            assert_eq!((from_zip.3, from_zip.4), (from_text.3, from_text.4), "round {round}");
        }
        // Every check that a plain row skips had something to find.
        for rule in [
            "ARC_012", "ARC_021", "ARC_030", "ARC_032", "ARC_034", "ARC_037", "DQ_016", "STM_003", "STM_004", "STM_005", "STM_006",
            "STM_009", "STM_010", "STM_018", "STM_019", "STM_022", "STM_030", "STM_034", "STM_036", "STM_037",
            "STM_042", "STM_046", "STM_047", "STM_050", "STM_059",
        ] {
            assert!(findings.contains_key(rule), "{rule} is not in the test feeds: {findings:?}");
        }
    }

    /// Wherever the rows are cut, the merged groups are those of one pass over all rows: a cut
    /// inside a trip must not split its group.
    #[cfg(feature = "parallel")]
    #[test]
    fn time_groups_do_not_depend_on_the_cuts() {
        let mut seed = 3u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        fn read(rows: &[(u64, SmolStr, [bool; 2])]) -> TimeGroups {
            let mut groups = TimeGroups::default();
            for (line, trip, bad) in rows {
                groups.row(trip);
                for which in (0..2).filter(|&w| bad[w]) {
                    groups.add(which, trip, *line, &format!("bad{which}-{line}"));
                }
            }
            groups
        }
        fn show(g: &TimeGroups) -> String {
            let groups: Vec<_> =
                g.groups.iter().map(|g| (&g.trip, g.line, &g.raw, g.rows, g.which)).collect();
            let raw: std::collections::BTreeMap<_, _> = g.raw.iter().collect();
            format!("{groups:?} {raw:?} {} {:?}", g.rows, g.bad)
        }
        for _ in 0..3000 {
            let mut rows = Vec::new();
            for _ in 0..rnd(5) + 1 {
                let trip = SmolStr::new(["", "T1", "T2"][rnd(3)]);
                for _ in 0..rnd(6) + 1 {
                    let bad = [rnd(3) > 0, rnd(3) > 0];
                    rows.push((rows.len() as u64 + 2, trip.clone(), bad));
                }
            }
            let mut merged = TimeGroups::default();
            let mut from = 0;
            while from < rows.len() {
                // An empty piece now and then: a piece of skipped rows only.
                let to = (from + rnd(5)).min(rows.len());
                merged.merge(read(&rows[from..to]));
                from = to;
            }
            assert_eq!(show(&merged), show(&read(&rows)), "{rows:?}");
        }
    }

    /// A row's line end is not part of its last field: a trip_id in the last column compares
    /// alike in LF, CRLF and CR rows.
    #[cfg(feature = "parallel")]
    #[test]
    fn trip_of_ignores_the_line_end() {
        for row in ["S1,T5\n", "S1,T5\r\n", "S1,T5\r", "\nS1,T5\r\n"] {
            assert_eq!(trip_of(row.as_bytes(), 1), b"T5", "{row:?}");
        }
        assert_eq!(trip_of(b"S1,\"T\r5\"\n", 1), b"\"T\r5\"");
    }

    #[cfg(feature = "parallel")]
    fn count_breaks(bytes: &[u8]) -> u64 {
        bytes.iter().filter(|&&b| b == b'\n').count() as u64
    }

    /// Hands out a few bytes per call, so a quote and the byte after it arrive separately.
    #[cfg(feature = "parallel")]
    struct SlowReader<R>(R);
    #[cfg(feature = "parallel")]
    impl<R: Read> Read for SlowReader<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(3);
            self.0.read(&mut buf[..n])
        }
    }

    /// Security review 11-12 #1: native K2 reopen is never unbounded; the shared budget
    /// caps each entry and the archive total, and does not wrap to 0 on 32-bit targets.
    /// A read error mid-body (decompression guard trip, corrupt deflate) used to look
    /// exactly like EOF. It must now be visible as `incomplete`.
    #[test]
    fn zip_csv_reader_read_error_is_incomplete_not_eof() {
        struct FailAfter(Vec<u8>, bool);
        impl Read for FailAfter {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.1 {
                    return Err(std::io::Error::other("guard tripped"));
                }
                self.1 = true;
                let n = self.0.len().min(buf.len());
                buf[..n].copy_from_slice(&self.0[..n]);
                Ok(n)
            }
        }
        let mut reader = ZipCsvReader::with_limits(
            FailAfter(b"a,b\n1,2\n".to_vec(), false),
            usize::MAX,
            None,
        );
        let mut fields = Vec::new();
        while reader.next_record(&mut fields) {}
        assert!(reader.incomplete());
        let mut clean = ZipCsvReader::with_limits(Cursor::new(b"a,b\n1,2\n"), usize::MAX, None);
        while clean.next_record(&mut fields) {}
        assert!(!clean.incomplete(), "a normal EOF is complete");

        // The record in which reading failed is not a row; one that merely ends the file is.
        for (body, rows) in [("a,b\n1,2\n3,08:0", 2), ("a,b\n1,\"x", 1), ("a,b\n1,\"x\"", 1)] {
            let mut cut = ZipCsvReader::with_limits(
                FailAfter(body.as_bytes().to_vec(), false),
                usize::MAX,
                None,
            );
            let mut read = 0;
            while cut.next_record(&mut fields) {
                read += 1;
            }
            assert_eq!((read, cut.unclosed, cut.incomplete()), (rows, false, true), "{body}");
            let mut whole = ZipCsvReader::with_limits(Cursor::new(body), usize::MAX, None);
            let mut read = 0;
            while whole.next_record(&mut fields) {
                read += 1;
            }
            assert_eq!(read, rows + 1, "{body}");
        }
    }

    /// A file whose data cannot be read is not an empty file: only a full read without rows is.
    #[test]
    fn an_unreadable_streamed_file_is_not_reported_as_empty() {
        use std::io::Write;
        for (name, header, rule) in [
            ("stop_times.txt", "trip_id,stop_id,stop_sequence", "ARC_035"),
            ("trips.txt", "route_id,service_id,trip_id", "ARC_035"),
            ("shapes.txt", "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence", "ARC_009"),
        ] {
            let run = |zip: &[u8]| {
                let mut file = make_file(header.split(',').collect(), vec![]);
                file.name = name.to_string();
                file.raw_text = None;
                file.zip_entry_name = Some(name.to_string());
                let mut budget = StreamBudget::new(1 << 20);
                let input = Some(zip.into());
                let notices = match name {
                    "stop_times.txt" => {
                        validate_stop_times_with_limits(&file, input, false, None, Some(&mut budget)).1
                    }
                    "trips.txt" => {
                        super::super::trips::validate_trips_with_limits(
                            &file, input, None, Some(&mut budget),
                        )
                        .2
                    }
                    _ => {
                        super::super::shapes::validate_shapes_with_limits(
                            &file, input, None, Some(&mut budget),
                        )
                        .2
                    }
                };
                let empty = notices.iter().any(|n| n.rule_id == rule);
                let (incomplete, _, damaged) = budget.into_parts();
                (empty, incomplete, damaged.into_iter().map(|(file, _)| file).collect::<Vec<_>>())
            };
            let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
            writer.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(format!("{header}\n").as_bytes()).unwrap();
            let mut zip = writer.finish().unwrap().into_inner();
            assert_eq!(run(&zip), (true, vec![], vec![]), "{name}: header only");

            // Block type 3 does not exist, so decompression fails at the first byte.
            let data = 30
                + usize::from(u16::from_le_bytes([zip[26], zip[27]]))
                + usize::from(u16::from_le_bytes([zip[28], zip[29]]));
            zip[data] = 0x07;
            let unread = vec![name.to_string()];
            assert_eq!(run(&zip), (false, unread.clone(), unread), "{name}: unreadable");
        }
    }

    /// A ZIP entry that breaks in the middle: the rows before the break may already be made up, so
    /// every path (chunks, whole body, serial) reports the damage and nothing about the rows.
    #[test]
    fn a_damaged_file_reports_no_rows() {
        use std::io::Write;
        let headers = vec!["trip_id", "arrival_time", "departure_time", "stop_id", "stop_sequence"];
        for rows in [150, 12_000] {
            let mut seed = 5u64;
            let mut body = headers.join(",") + "\n";
            for row in 0..rows {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                body += &format!("T{},08:00:00,08:00:00,S{},{}\n", row / 9, seed >> 40, row % 9);
            }
            #[cfg(feature = "parallel")]
            assert_eq!(body.len() as u64 > PARALLEL_BODY_STREAM_THRESHOLD, rows > 150);
            let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
            writer.start_file("stop_times.txt", zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
            let zip = writer.finish().unwrap().into_inner();
            let mut file = make_file(headers.clone(), vec![]);
            file.raw_text = None;
            file.zip_entry_name = Some("stop_times.txt".to_string());
            for percent in [55, 65, 75, 85] {
                let mut zip = zip.clone();
                let at = zip.len() * percent / 100;
                zip[at..at + 40].fill(0xFF);

                let mut budget = StreamBudget::new(8 << 20);
                let input = Some((&zip[..]).into());
                let (index, notices) =
                    validate_stop_times_with_limits(&file, input, false, None, Some(&mut budget));
                assert_eq!(index.iter_trips().count(), 0, "{rows} rows, {percent}%");
                assert!(notices.iter().all(|n| n.line.is_none()), "{rows} rows, {percent}%: {notices:?}");
                let (incomplete, _, damaged) = budget.into_parts();
                assert_eq!(incomplete, vec!["stop_times.txt".to_string()], "{rows} rows, {percent}%");
                assert_eq!(damaged.len(), 1, "{rows} rows, {percent}%");
            }
        }
    }

    /// A file over the decompression limits is too large, not damaged: it must stay a partial
    /// validation and not become "the ZIP file is damaged".
    #[test]
    fn a_decompression_limit_is_not_damage() {
        use crate::decompress_guard::{DecompressionLimits, GuardedReader};
        let limits = DecompressionLimits {
            max_total_decompressed: 100,
            max_entry_decompressed: 100,
            ratio_floor: 1000,
            max_ratio: 10,
        };
        let mut total = 0;
        let body = [b'x'; 500];
        let guarded = GuardedReader::new(&body[..], limits, &mut total, 500);
        let mut reader = ZipCsvReader::with_limits(guarded, usize::MAX, None);
        while reader.next_record(&mut Vec::new()) {}
        assert!(reader.incomplete());
        assert_eq!(reader.damage(), None);
    }

    /// ARC_002 names the line on which the first unreadable record starts. The parallel paths (whole
    /// body and chunks) must name the line the serial reader names, also after quoted line breaks.
    #[cfg(feature = "parallel")]
    #[test]
    fn the_first_invalid_utf8_line_does_not_depend_on_the_path() {
        use std::io::Write;
        const NOTES: [&[u8]; 6] =
            [b"x", b"\"a,b\"", b"\"cr\rhere\"", b"\"two\nlines\"", b"\"cr\r\nlf\"", b"\"say \"\"hi\"\"\""];
        const BAD: [&[u8]; 5] =
            [b"\xFF", b"K\xF6ln", b"\"one\ntwo\rthree \xFF\"", b"\"\xE2\x82\r\nx\"", b"\"\n\n\xFF\n\""];
        let mut seed = 11u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let headers = vec!["trip_id", "stop_id", "stop_sequence", "stop_headsign"];
        let mut large = 0;
        for round in 0..300 {
            let eol = ["\n", "\r\n", "\r"][round % 3].as_bytes();
            let mut body = [headers.join(",").as_bytes(), eol].concat();
            let rows = rnd(500) + 2;
            let bad = [rnd(rows), rnd(rows)];
            for row in 0..rows {
                body.extend_from_slice(format!("T{},S{},{},", row / 7, row % 7, row % 7).as_bytes());
                body.extend_from_slice(if bad.contains(&row) { BAD[rnd(5)] } else { NOTES[rnd(6)] });
                body.extend_from_slice(eol);
                if rnd(20) == 0 {
                    body.extend_from_slice(eol);
                }
            }
            large += usize::from(body.len() as u64 > PARALLEL_BODY_STREAM_THRESHOLD);
            let mut serial = ZipCsvReader::new(Cursor::new(&body[..]));
            let mut fields = Vec::new();
            while serial.next_record(&mut fields) {}
            let expected = serial.first_invalid_utf8().expect("a bad row");

            let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
            writer.start_file("stop_times.txt", zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(&body).unwrap();
            let zip = writer.finish().unwrap().into_inner();
            let mut file = make_file(headers.clone(), vec![]);
            file.raw_text = None;
            file.zip_entry_name = Some("stop_times.txt".to_string());
            let mut budget = StreamBudget::new(8 << 20);
            validate_stop_times_with_limits(&file, Some((&zip[..]).into()), false, None, Some(&mut budget));
            let found = budget.into_parts().1;
            assert_eq!(found, vec![("stop_times.txt".to_string(), expected)], "round {round}, {} bytes", body.len());
        }
        assert!((50..250).contains(&large), "{large} bodies take the chunked path");
    }

    /// The parallel paths read the rows after the header with readers of their own. None of them
    /// starts at the start of the file: a byte order mark there is data, so the quote after it is
    /// a violation, and the header is already counted in the row budget.
    #[test]
    fn a_reader_of_a_piece_does_not_take_its_first_row_for_the_header() {
        use std::io::Write;
        let run = |trips: usize, max_rows: Option<usize>| {
            let mut body = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
            for trip in 0..trips {
                body += &format!("\u{feff}\"T{trip}\",08:00:00,08:00:00,S1,1\n");
                body += &format!("\u{feff}\"T{trip}\",08:10:00,08:10:00,S2,2\n");
            }
            let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
            writer.start_file("stop_times.txt", zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
            let zip = writer.finish().unwrap().into_inner();
            let header = body.lines().next().unwrap().split(',').collect();
            let mut file = make_file(header, vec![]);
            file.raw_text = None;
            file.zip_entry_name = Some("stop_times.txt".to_string());
            let mut budget = StreamBudget::new(8 << 20);
            let (index, notices) = validate_stop_times_with_limits(
                &file, Some(zip.as_slice().into()), false, max_rows, Some(&mut budget),
            );
            let quotes = notices
                .iter()
                .find(|n| n.rule_id == "ARC_033")
                .and_then(|n| Some(n.observed_value.as_ref()?.split(';').next()?.to_string()));
            (index.rows.len(), quotes, index.total_rows)
        };
        // One piece, several pieces of one body, and several chunks of a streamed body.
        for trips in [1, 20, 2_000] {
            let rows = trips * 2;
            assert_eq!(run(trips, None), (rows, Some(format!("rows={rows}")), rows), "{trips} trips");
        }
        for max in [0, 1, 3] {
            let (read, _, total) = run(20, Some(max));
            // One more than the budget says that the file has more rows (`ARC_022`).
            assert_eq!((read, total), (max, max + 1), "row budget {max}");
        }
    }

    /// Security review #9: invalid UTF-8 anywhere in a streamed body is located, not
    /// silently replaced; valid bodies report nothing.
    #[test]
    fn zip_csv_reader_reports_first_invalid_utf8_record() {
        let mut body = b"a,b\n".to_vec();
        for i in 0..1000 {
            body.extend_from_slice(format!("{i},ok\n").as_bytes());
        }
        body.extend_from_slice(b"x,\xFF\xFE\ny,\xFF\n");
        let mut reader = ZipCsvReader::with_limits(Cursor::new(body), usize::MAX, None);
        let mut fields = Vec::new();
        while reader.next_record(&mut fields) {}
        assert_eq!(reader.first_invalid_utf8(), Some(1002), "header=1, 1000 rows, then the bad one");
        let mut clean = ZipCsvReader::with_limits(Cursor::new(b"a,b\n1,\xC3\xA9\n"), usize::MAX, None);
        while clean.next_record(&mut fields) {}
        assert_eq!(clean.first_invalid_utf8(), None);
    }

    #[test]
    fn native_stream_budget_is_bounded() {
        assert_ne!(stream_byte_limit(None), usize::MAX);
        const { assert!(K2_NATIVE_MAX_ENTRY_BYTES > 0 && K2_NATIVE_MAX_TOTAL_BYTES > 0) };
        let mut budget = StreamBudget::with_entry_limit(100, 60);
        assert_eq!(budget.limit(), 60);
        budget.consume(60);
        assert_eq!(budget.limit(), 40);
        budget.consume(60);
        assert_eq!(budget.limit(), 0);
    }

    use super::*;
    use crate::k1_parse::RawFile;

    #[test]
    fn zip_csv_reader_enforces_row_and_byte_budgets() {
        let body = b"a\n1\n2\n3\n";
        let mut reader = ZipCsvReader::with_limits(Cursor::new(body), body.len() + 1, Some(2));
        let mut fields = Vec::new();
        assert!(reader.next_record(&mut fields)); // header
        assert!(reader.next_record(&mut fields));
        assert!(reader.next_record(&mut fields));
        assert!(!reader.next_record(&mut fields));
        assert!(reader.truncated(), "satır bütçesi aşımı görünür olmalı");

        let mut byte_limited = ZipCsvReader::with_limits(Cursor::new(body), body.len() - 1, None);
        while byte_limited.next_record(&mut fields) {}
        assert!(
            byte_limited.truncated(),
            "byte bütçesi aşımı görünür olmalı"
        );
    }

    #[test]
    fn normalize_service_day_wraps_midnight_keeps_real_errors() {
        let rec = |tid: &str, seq: u32, t: (u32, u32, u32)| StopTimeRecord {
            trip_id: SmolStr::new(tid),
            stop_id: SmolStr::new(format!("S{seq}")),
            stop_sequence: Some(seq),
            arrival_time: Some(t),
            departure_time: Some(t),
            ..Default::default()
        };
        // T1: midnight rollover—23:58 → 00:01 (00:01 < 03:00 threshold) → normalized to 24:01.
        // T2: real regression—08:00 → 07:55 (07:55 ≥ 03:00) → untouched.
        let recs = vec![
            rec("T1", 1, (23, 58, 0)),
            rec("T1", 2, (0, 1, 0)),
            rec("T2", 1, (8, 0, 0)),
            rec("T2", 2, (7, 55, 0)),
        ];

        let mut idx = StopTimesIndex::from_records(&recs);
        idx.normalize_service_day(3);
        let t1 = idx.sorted_stops("T1").unwrap();
        assert_eq!(
            t1[0].departure_time(),
            Some((23, 58, 0)),
            "ilk durak dokunulmamalı"
        );
        assert_eq!(
            t1[1].arrival_time(),
            Some((24, 1, 0)),
            "00:01 → 24:01 normalize"
        );
        assert_eq!(
            t1[1].departure_time(),
            Some((24, 1, 0)),
            "departure aynı offset'i takip eder"
        );
        let t2 = idx.sorted_stops("T2").unwrap();
        assert_eq!(
            t2[1].arrival_time(),
            Some((7, 55, 0)),
            "gerçek hata (eşik üstü) korunur"
        );

        // A small step back after midnight is a wrong time, not another day, before and after a
        // real midnight. 6 hours back is a midnight.
        let times = |list: &[(u32, u32)]| -> Vec<Option<(u32, u32, u32)>> {
            let recs: Vec<_> =
                list.iter().zip(1..).map(|(&(h, m), seq)| rec("T3", seq, (h, m, 0))).collect();
            let mut idx = StopTimesIndex::from_records(&recs);
            idx.normalize_service_day(3);
            idx.sorted_stops("T3").unwrap().iter().map(|st| st.arrival_time()).collect()
        };
        assert_eq!(times(&[(0, 10), (0, 5), (0, 20)]), [Some((0, 10, 0)), Some((0, 5, 0)), Some((0, 20, 0))]);
        assert_eq!(
            times(&[(23, 50), (0, 10), (0, 5), (1, 0)]),
            [Some((23, 50, 0)), Some((24, 10, 0)), Some((24, 5, 0)), Some((25, 0, 0))]
        );
        assert_eq!(times(&[(8, 0), (2, 0)]), [Some((8, 0, 0)), Some((26, 0, 0))]);
        assert_eq!(times(&[(7, 59), (2, 0)]), [Some((7, 59, 0)), Some((2, 0, 0))]);
        // A second midnight, after times already written past 24:00 too.
        assert_eq!(
            times(&[(23, 0), (1, 0), (23, 0), (1, 0)]),
            [Some((23, 0, 0)), Some((25, 0, 0)), Some((47, 0, 0)), Some((49, 0, 0))]
        );

        // start_hour = 0 → normalization disabled.
        let mut idx0 = StopTimesIndex::from_records(&recs);
        idx0.normalize_service_day(0);
        assert_eq!(
            idx0.sorted_stops("T1").unwrap()[1].arrival_time(),
            Some((0, 1, 0))
        );
    }

    fn make_file(headers: Vec<&str>, rows: Vec<Vec<&str>>) -> RawFile {
        // OOM fix Plan A: tests also use the streaming path—headers+rows are serialized to CSV and rows
        // are left empty. (Test values contain no commas/quotes.)
        let mut text = headers.join(",");
        text.push('\n');
        for r in &rows {
            text.push_str(&r.join(","));
            text.push('\n');
        }
        RawFile {
            name: "stop_times.txt".to_string(),
            headers: headers.into_iter().map(str::to_string).collect(),
            rows: Vec::new(),
            bytes: 0,
            raw_text: Some(text),
            zip_entry_name: None,
            skipped: Default::default(),
        }
    }

    /// However the rows are ordered in the file, each trip gets its own rows by stop_sequence (an
    /// empty one last, equal ones in file order), and the checks that follow see exactly those. The
    /// expected values are worked out here from the rows, without the index.
    #[test]
    fn rows_are_grouped_by_trip_whatever_the_order_of_the_file() {
        type Row = (usize, Option<u32>, u32, u32, u32, u32);
        let mut seed = 7u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        // (trip, sequence, stop, arrival, departure, distance); a few trips break a rule.
        let mut sorted: Vec<Row> = Vec::new();
        for trip in 0..900 {
            for k in 0..(1 + trip % 6) as u32 {
                let seq = match trip {
                    100 | 700 if k > 0 => Some(k - 1),
                    200 if k > 0 => None,
                    _ => Some(k),
                };
                let time = if trip == 299 && k >= 3 { 60 * k } else { 86_000 + 60 * k };
                let left = if trip == 401 && k == 2 { 30 } else { time };
                let dist = if trip == 503 { 5 } else { k };
                sorted.push((trip, seq, (trip as u32 + k) % 11, time, left, dist));
            }
        }
        let clock = |s: u32| format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
        for order in ["sorted", "swapped", "reversed", "halves", "rotated", "one trip apart", "shuffled"] {
            let mut rows = sorted.clone();
            let n = rows.len();
            match order {
                "sorted" => {}
                "swapped" => rows.swap(1500, 1501),
                "reversed" => rows.reverse(),
                "halves" => rows = (0..2).flat_map(|h| sorted.iter().skip(h).step_by(2).copied()).collect(),
                "rotated" => rows.rotate_left(1000),
                "one trip apart" => {
                    let row = rows.remove(1200);
                    rows.push(row);
                }
                _ => (1..n).rev().for_each(|i| rows.swap(i, rnd(i + 1))),
            }
            let mut text = "trip_id,arrival_time,departure_time,stop_id,stop_sequence,shape_dist_traveled\n".to_string();
            for &(trip, seq, stop, arrival, departure, dist) in &rows {
                let seq = seq.map(|s| s.to_string()).unwrap_or_default();
                text += &format!("T{trip},{},{},S{stop},{seq},{dist}\n", clock(arrival), clock(departure));
            }
            let headers = text.lines().next().unwrap().split(',').collect();
            let mut file = make_file(headers, vec![]);
            file.raw_text = Some(text.clone());
            let (index, notices) =
                validate_stop_times_with_limits_and_trip_stop_set(&file, None, false, None, None, true);

            let mut found: Vec<(&str, u64)> = Vec::new();
            for trip in 0..900 {
                let id = format!("T{trip}");
                let mut own: Vec<(u64, Row)> = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row.0 == trip)
                    .map(|(i, row)| (i as u64 + 2, *row))
                    .collect();
                assert_eq!(index.trip_first_line[id.as_str()], own[0].0, "{order} {id}");
                let apart = own.windows(2).any(|w| w[1].0 != w[0].0 + 1);
                assert_eq!(index.scattered_trips.contains(id.as_str()), apart, "{order} {id}");
                assert!(index.trip_id_set.contains(id.as_str()));
                own.sort_by_key(|(_, row)| row.1.unwrap_or(u32::MAX));
                let got = index.sorted_stops(&id).unwrap();
                assert!(got.iter().map(|r| r.line as u64).eq(own.iter().map(|r| r.0)), "{order} {id}");
                let stops = |ids: &mut dyn Iterator<Item = String>| ids.collect::<std::collections::BTreeSet<_>>();
                assert_eq!(
                    stops(&mut index.trip_stop_set[id.as_str()].iter().map(|&i| index.stop_id_of_idx(i).to_string())),
                    stops(&mut own.iter().map(|(_, row)| format!("S{}", row.2))),
                    "{order} {id}"
                );
                for (_, row) in own.iter().filter(|(_, row)| raw_midnight_rollover(row.3, row.4)) {
                    let line = own.iter().find(|(_, r)| r == row).unwrap().0;
                    found.push(("STM_049", line));
                }
                for pair in own.windows(2) {
                    let ((_, a), (line, b)) = (pair[0], pair[1]);
                    if raw_midnight_rollover(a.3, b.3) {
                        found.push(("STM_048", line));
                    }
                    if a.1.is_some() && a.1 == b.1 {
                        found.push(("STM_032", line));
                    }
                    if b.5 <= a.5 {
                        found.push(("STM_056", line));
                    }
                }
            }
            for rule in ["STM_032", "STM_048", "STM_049", "STM_056"] {
                assert!(found.iter().any(|f| f.0 == rule), "{order}: the rows should break {rule}");
                let mut lines: Vec<u64> = found.iter().filter(|f| f.0 == rule).map(|f| f.1).collect();
                let mut got: Vec<u64> =
                    notices.iter().filter(|n| n.rule_id == rule).map(|n| n.line.unwrap()).collect();
                lines.sort();
                got.sort();
                assert_eq!(got, lines, "{order} {rule}");
            }
        }
    }

    #[test]
    fn valid_stop_time_produces_no_notices() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "1"],
                vec!["T1", "08:10:00", "08:10:00", "S2", "2"],
            ],
        );
        let (records_idx, notices) = validate_stop_times(&file, None, false);
        assert_eq!(records_idx.rows.len(), 2);
        assert!(
            notices.is_empty(),
            "Geçerli stop_times notice üretmemeli: {:?}",
            notices
        );
    }

    #[test]
    fn zip_csv_reader_accepts_quoted_final_field_at_eof() {
        let mut reader = ZipCsvReader::new(Cursor::new(b"a,b\n\"1\",\"a\"\"b\""));
        let mut fields = Vec::new();

        assert!(reader.next_record(&mut fields));
        assert_eq!(fields, vec![b"a".to_vec(), b"b".to_vec()]);
        assert!(reader.next_record(&mut fields));
        assert_eq!(fields, vec![b"1".to_vec(), b"a\"b".to_vec()]);
        assert!(!reader.next_record(&mut fields));
        assert!(
            !reader.unclosed,
            "kapanış tırnağından sonraki EOF ARC_013 olmamalı"
        );
    }

    #[test]
    fn zip_csv_reader_reads_a_quoted_header_after_a_bom() {
        /// Hands out one byte per call, so the BOM is split between reads.
        struct OneByte<'a>(&'a [u8]);
        impl std::io::Read for OneByte<'_> {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.len().min(out.len()).min(1);
                out[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let body = b"\xEF\xBB\xBF\"a,1\",\"b\"\n\"x\",\"y\"\n";
        let mut reader = ZipCsvReader::new(OneByte(body));
        let mut fields = Vec::new();
        assert!(reader.next_record(&mut fields));
        assert_eq!(fields, vec![b"a,1".to_vec(), b"b".to_vec()]);
        assert!(reader.next_record(&mut fields));
        assert_eq!(fields, vec![b"x".to_vec(), b"y".to_vec()]);
        assert_eq!(reader.rfc, None);

        // Only at the start of the file: elsewhere the quote is still a violation.
        let mut reader = ZipCsvReader::new(OneByte(b"a,b\n\xEF\xBB\xBF\"x\",y\n"));
        assert!(reader.next_record(&mut fields));
        assert!(reader.next_record(&mut fields));
        assert_eq!(reader.rfc.take().map(|(kind, _, col)| (kind, col)), Some((RFC4180_BARE_QUOTE, 0)));
    }

    #[test]
    fn zip_csv_reader_does_not_depend_on_read_sizes() {
        // The 64 KiB window can end anywhere: between CR and LF, between two quotes, inside a
        // multi-byte character. Short reads put a window edge at every such place.
        struct Short<'a>(&'a [u8], usize);
        impl std::io::Read for Short<'_> {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.len().min(out.len()).min(self.1);
                out[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        fn read_all(body: &[u8], step: usize) -> String {
            let mut reader = ZipCsvReader::new(Short(body, step));
            let (mut fields, mut seen) = (Vec::new(), String::new());
            while reader.next_record(&mut fields) {
                seen += &format!("{} {fields:?} {:?}\n", reader.line(), reader.rfc.take());
            }
            seen + &format!("{} {:?}", reader.unclosed, reader.first_invalid_utf8())
        }
        const PARTS: [&[u8]; 10] = [
            b"a", b",", b"\"", b"\"\"", b"\r", b"\n", b"\r\n", b"\xC3\xA9", b"\xEF\xBB\xBF", b"\xFF",
        ];
        let mut seed = 0x2026_1224u32;
        for _ in 0..3_000 {
            let mut body = Vec::new();
            for _ in 0..24 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                body.extend_from_slice(PARTS[seed as usize % PARTS.len()]);
            }
            let whole = read_all(&body, usize::MAX);
            for step in [1, 2, 3, 7] {
                assert_eq!(read_all(&body, step), whole, "step {step}, body {body:?}");
            }
        }
    }

    #[test]
    fn zip_csv_reader_keeps_the_whole_arc033_cell_and_its_column() {
        // Both violations must report the cell AS WRITTEN; the example used to stop at the quote.
        let mut reader = ZipCsvReader::new(Cursor::new(
            "a,b,c\n1,\"Hotel \"Sowa\"\",x\n2,y,12\" Street\n".as_bytes(),
        ));
        let mut fields = Vec::new();
        assert!(reader.next_record(&mut fields));
        assert!(reader.next_record(&mut fields));
        assert_eq!(
            reader.rfc.take(),
            Some((RFC4180_AFTER_CLOSE, "\"Hotel \"Sowa\"\"".to_string(), 1))
        );
        assert!(reader.next_record(&mut fields));
        assert_eq!(
            reader.rfc.take(),
            Some((RFC4180_BARE_QUOTE, "12\" Street".to_string(), 2))
        );
    }

    #[test]
    fn zip_csv_reader_reports_unclosed_final_quoted_field() {
        let mut reader = ZipCsvReader::new(Cursor::new(b"a,b\n\"1\",\"unclosed"));
        let mut fields = Vec::new();

        assert!(reader.next_record(&mut fields));
        assert_eq!(fields, vec![b"a".to_vec(), b"b".to_vec()]);
        assert!(reader.next_record(&mut fields));
        assert_eq!(fields, vec![b"1".to_vec(), b"unclosed".to_vec()]);
        assert!(
            reader.unclosed,
            "kapanış tırnağı olmadan EOF ARC_013 üretmeli"
        );
    }

    #[test]
    fn missing_stop_sequence_produces_stm_005() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![vec!["T1", "08:00:00", "08:00:00", "S1", ""]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(notices.iter().any(|n| n.rule_id == "STM_005"));
    }

    #[test]
    fn missing_stop_id_produces_stm_006() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![
                vec!["T1", "07:55:00", "07:55:00", "S1", "1"],
                vec!["T1", "08:00:00", "08:00:00", "", "2"],
                vec!["T1", "08:05:00", "08:05:00", "S3", "3"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let notice = notices.iter().find(|n| n.rule_id == "STM_006").unwrap();
        assert_eq!(notice.entity_type, EntityType::Trip);
        assert_eq!(
            notice.details.as_ref().unwrap().get("arrival").unwrap(),
            "08:00:00"
        );
        assert_eq!(
            notice.details.as_ref().unwrap().get("departure").unwrap(),
            "08:00:00"
        );
        assert_eq!(
            notice
                .details
                .as_ref()
                .unwrap()
                .get("prev_stop_id")
                .unwrap(),
            "S1"
        );
        assert_eq!(
            notice
                .details
                .as_ref()
                .unwrap()
                .get("prev_arrival")
                .unwrap(),
            "07:55:00"
        );
        assert_eq!(
            notice
                .details
                .as_ref()
                .unwrap()
                .get("next_stop_id")
                .unwrap(),
            "S3"
        );
        assert_eq!(
            notice
                .details
                .as_ref()
                .unwrap()
                .get("next_arrival")
                .unwrap(),
            "08:05:00"
        );
    }

    // STM_007 test moved to K6 (k6_analytics.rs: departure_before_arrival_*).

    #[test]
    fn invalid_pickup_type_produces_stm_009() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "pickup_type",
            ],
            vec![vec!["T1", "08:00:00", "08:00:00", "S1", "1", "9"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let notice = notices.iter().find(|n| n.rule_id == "STM_009").unwrap();
        let details = notice.details.as_ref().unwrap();
        assert_eq!(details.get("stop_id").map(String::as_str), Some("S1"));
        assert_eq!(details.get("stop_sequence").map(String::as_str), Some("1"));
        assert_eq!(details.get("arrival").map(String::as_str), Some("08:00:00"));
        assert_eq!(
            details.get("departure").map(String::as_str),
            Some("08:00:00")
        );
    }

    #[test]
    fn invalid_drop_off_type_produces_stm_010_with_stop_context() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "drop_off_type",
            ],
            vec![vec!["T1", "08:00:00", "08:00:00", "S2", "7", "invalid"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let notice = notices.iter().find(|n| n.rule_id == "STM_010").unwrap();
        let details = notice.details.as_ref().unwrap();
        assert_eq!(details.get("stop_id").map(String::as_str), Some("S2"));
        assert_eq!(details.get("stop_sequence").map(String::as_str), Some("7"));
        assert_eq!(details.get("arrival").map(String::as_str), Some("08:00:00"));
        assert_eq!(
            details.get("departure").map(String::as_str),
            Some("08:00:00")
        );
    }

    #[test]
    fn invalid_timepoint_produces_stm_022() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "08:00:00", "08:00:00", "S1", "1", "5"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(notices.iter().any(|n| n.rule_id == "STM_022"));
    }

    #[test]
    fn timepoint_one_without_times_produces_stm_047() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "", "", "S1", "1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let ids: Vec<&str> = notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(
            ids.contains(&"STM_047"),
            "timepoint=1 + saatsiz → STM_047: {:?}",
            ids
        );
        assert!(
            !ids.contains(&"STM_034"),
            "Her ikisi boşken STM_034 tetiklenmemeli: {:?}",
            ids
        );
    }

    #[test]
    fn timepoint_one_with_one_time_is_stm_047_not_034() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "08:00:00", "", "S1", "1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let ids: Vec<&str> = notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(
            ids.contains(&"STM_047"),
            "timepoint=1 + yalnız arrival dolu → STM_047: {:?}",
            ids
        );
        assert!(
            !ids.contains(&"STM_034"),
            "timepoint=1 iken STM_034 üretilmemeli: {:?}",
            ids
        );
        let hit = notices
            .iter()
            .find(|n| n.rule_id == "STM_047")
            .expect("STM_047 notice");
        assert_eq!(hit.field.as_deref(), Some("departure_time"));
        assert_eq!(hit.observed_value.as_deref(), Some(""));
        assert_eq!(hit.expected_value.as_deref(), Some("non-empty"));
        assert!(hit.message.contains("departure_time is missing"));
    }

    #[test]
    fn timepoint_one_with_only_departure_is_stm_047_not_034() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "", "08:00:00", "S1", "1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let ids: Vec<&str> = notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(ids.contains(&"STM_047"), "ids: {ids:?}");
        assert!(!ids.contains(&"STM_034"), "ids: {ids:?}");
        let hit = notices
            .iter()
            .find(|n| n.rule_id == "STM_047")
            .expect("STM_047 notice");
        assert_eq!(hit.field.as_deref(), Some("arrival_time"));
        assert_eq!(hit.observed_value.as_deref(), Some(""));
        assert_eq!(hit.expected_value.as_deref(), Some("non-empty"));
        assert!(hit.message.contains("arrival_time is missing"));
    }

    #[test]
    fn timepoint_one_with_malformed_arrival_is_stm_003_not_047() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "not-a-time", "08:00:00", "S1", "1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(notices.iter().any(|n| n.rule_id == "STM_003"));
        assert!(!notices.iter().any(|n| n.rule_id == "STM_047"));
    }

    #[test]
    fn timepoint_one_with_malformed_departure_is_stm_004_not_047() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "08:00:00", "not-a-time", "S1", "1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(notices.iter().any(|n| n.rule_id == "STM_004"));
        assert!(!notices.iter().any(|n| n.rule_id == "STM_047"));
    }

    #[test]
    fn timepoint_zero_with_one_missing_time_is_stm_034_not_047() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "08:00:00", "", "S1", "1", "0"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(notices.iter().any(|n| n.rule_id == "STM_034"));
        assert!(!notices.iter().any(|n| n.rule_id == "STM_047"));
    }

    #[test]
    fn empty_timepoint_with_one_missing_time_is_stm_034_not_047() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "08:00:00", "", "S1", "1", ""]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(notices.iter().any(|n| n.rule_id == "STM_034"));
        assert!(!notices.iter().any(|n| n.rule_id == "STM_047"));
    }

    #[test]
    fn timepoint_one_with_both_valid_times_is_silent_for_stm_034_and_047() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "08:00:00", "08:00:00", "S1", "1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(!notices.iter().any(|n| n.rule_id == "STM_034"));
        assert!(!notices.iter().any(|n| n.rule_id == "STM_047"));
    }

    #[test]
    fn timepoint_zero_without_times_silent_for_stm_047() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![vec!["T1", "", "", "S1", "1", "0"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_047"),
            "timepoint=0 (yaklaşık) → STM_047 tetiklenmemeli: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn empty_timepoint_value_produces_stm_050() {
        // 3 empty-timepoint rows → ONE feed-level STM_050 summary (NOT per row), observed_value = 3.
        // (Large-feed OOM prevention: see Kocaeli 2.4M.)
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "timepoint",
            ],
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "1", ""],
                vec!["T1", "08:10:00", "08:10:00", "S2", "2", ""],
                vec!["T2", "09:00:00", "09:00:00", "S1", "1", ""],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm050: Vec<&_> = notices.iter().filter(|n| n.rule_id == "STM_050").collect();
        assert_eq!(
            stm050.len(),
            1,
            "STM_050 satır-başına değil TEK özet olmalı: {}",
            stm050.len()
        );
        assert_eq!(
            stm050[0].observed_value.as_deref(),
            Some("3"),
            "özet 3 boş satır saymalı"
        );
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_022"),
            "boş değer STM_022 tetiklememeli"
        );
    }

    #[test]
    fn absent_timepoint_column_silent_for_stm_050() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![vec!["T1", "08:00:00", "08:00:00", "S1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_050"),
            "timepoint kolonu yok → STM_050 tetiklenmemeli: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn flex_window_forbidden_pickup_type_produces_stm_051() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_type",
                "drop_off_type",
            ],
            vec![vec!["T1", "1", "Z1", "08:00:00", "18:00:00", "0", "2"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let ids: Vec<&str> = notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(
            ids.contains(&"STM_051"),
            "Flex penceresi + pickup_type=0 → STM_051: {:?}",
            ids
        );
    }

    #[test]
    fn flex_window_forbidden_drop_off_type_produces_stm_052() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_type",
                "drop_off_type",
            ],
            vec![vec!["T1", "1", "Z1", "08:00:00", "18:00:00", "2", "0"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_052"),
            "Flex penceresi + drop_off_type=0 → STM_052: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
    }

    /// Measurement, 17th corpus run (`mdb-2796`/`mdb-2926`): all 5 of 5 rows with a Flex window
    /// had `pickup_type=0` EXPLICIT but `drop_off_type` EMPTY. `STM_051` produced 5 findings, `STM_052` 0;
    /// MD said `forbidden_drop_off_type` = 5 and was RIGHT. The spec enum says
    /// *"0 or empty - Regularly scheduled drop off"*—an empty cell IS 0 ITSELF.
    #[test]
    fn flex_window_with_empty_drop_off_type_produces_stm_052_implicit_zero() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_group_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_type",
                "drop_off_type",
            ],
            vec![vec!["T1", "0", "G1", "37:00:46", "16:00:46", "0", ""]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let hit = notices
            .iter()
            .find(|n| n.rule_id == "STM_052")
            .expect("boş drop_off_type örtük 0'dır, STM_052 bekleniyor");
        assert_eq!(
            hit.observed_value.as_deref(),
            Some("value=0; source=implicit_default")
        );
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_051"),
            "aynı satırda pickup_type=0 açık yazılı → STM_051 de konuşmalı"
        );
    }

    /// The same implicit-0 rule applies on the pickup side; leaving an asymmetry would create a new blind spot.
    #[test]
    fn flex_window_with_empty_pickup_type_produces_stm_051_implicit_zero() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_group_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_type",
                "drop_off_type",
            ],
            vec![vec!["T1", "0", "G1", "08:00:00", "18:00:00", "", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let hit = notices
            .iter()
            .find(|n| n.rule_id == "STM_051")
            .expect("boş pickup_type örtük 0'dır, STM_051 bekleniyor");
        assert_eq!(
            hit.observed_value.as_deref(),
            Some("value=0; source=implicit_default")
        );
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_052"),
            "drop_off_type=1 açıkça yazılı → STM_052 susmalı"
        );
    }

    /// 🔴 REAL RISK: a MALFORMED value does not count as implicit 0. `parse_pickup_dropoff_col` returns
    /// `None` for both empty and malformed values; distinguish them by checking whether the cell is truly empty.
    /// A malformed value belongs to `STM_009`/`STM_010` and must not be double-reported here.
    #[test]
    fn flex_window_with_unparseable_pickup_type_is_not_treated_as_implicit_zero() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_group_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_type",
                "drop_off_type",
            ],
            vec![vec!["T1", "0", "G1", "08:00:00", "18:00:00", "abc", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_051"),
            "'abc' örtük 0 değildir: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
    }

    /// ⚠️ Do not assume implicit 0 when the COLUMN IS ABSENT—a deliberate narrow scope (MD behavior was not measured).
    #[test]
    fn flex_window_without_a_drop_off_type_column_stays_silent() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_group_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
            ],
            vec![vec!["T1", "0", "G1", "08:00:00", "18:00:00"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        for rule in ["STM_051", "STM_052"] {
            assert!(
                !notices.iter().any(|n| n.rule_id == rule),
                "{rule} sütun yokken konuşmamalı: {:?}",
                notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn no_flex_window_pickup_type_zero_silent_for_stm_051() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "pickup_type",
            ],
            vec![vec!["T1", "08:00:00", "08:00:00", "S1", "1", "0"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_051"),
            "Flex penceresi yok → pickup_type=0 STM_051 üretmemeli: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
    }

    // ── STM_054/055: Flex window + continuous_pickup/drop_off (row-scoped) ──
    #[test]
    fn flex_window_forbidden_continuous_pickup_produces_stm_054() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_type",
                "continuous_pickup",
            ],
            vec![vec!["T1", "1", "Z1", "08:00:00", "18:00:00", "2", "0"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let ids: Vec<&str> = notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(
            ids.contains(&"STM_054"),
            "Flex penceresi + continuous_pickup=0 → STM_054: {ids:?}"
        );
    }

    #[test]
    fn flex_window_forbidden_continuous_drop_off_produces_stm_055() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "drop_off_type",
                "continuous_drop_off",
            ],
            vec![vec!["T1", "1", "Z1", "08:00:00", "18:00:00", "2", "3"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let ids: Vec<&str> = notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(
            ids.contains(&"STM_055"),
            "Flex penceresi + continuous_drop_off=3 → STM_055: {ids:?}"
        );
    }

    #[test]
    fn flex_window_continuous_one_or_empty_silent_for_stm_054_055() {
        // 1 → allowed; empty → allowed (implicit 1, stays silent).
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "continuous_pickup",
                "continuous_drop_off",
            ],
            vec![vec!["T1", "1", "Z1", "08:00:00", "18:00:00", "1", ""]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let ids: Vec<&str> = notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(
            !ids.contains(&"STM_054") && !ids.contains(&"STM_055"),
            "continuous 1/boş → STM_054/055 üretmemeli: {ids:?}"
        );
    }

    #[test]
    fn no_flex_window_continuous_zero_silent_for_stm_054() {
        // Without a window, continuous_pickup=0 is fully valid (the route-scoped condition belongs to RTS_028).
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "continuous_pickup",
            ],
            vec![vec!["T1", "08:00:00", "08:00:00", "S1", "1", "0"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let ids: Vec<&str> = notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(
            !ids.contains(&"STM_054"),
            "Flex penceresi yok → STM_054 üretmemeli: {ids:?}"
        );
    }

    #[test]
    fn invalid_continuous_enum_with_flex_window_only_produces_stm_018() {
        // 9 = outside the enum → STM_018's job; STM_054 MUST NOT double-emit.
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "continuous_pickup",
            ],
            vec![vec!["T1", "1", "Z1", "08:00:00", "18:00:00", "9"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let ids: Vec<&str> = notices.iter().map(|n| n.rule_id.as_str()).collect();
        assert!(
            ids.contains(&"STM_018"),
            "continuous_pickup=9 → STM_018: {ids:?}"
        );
        assert!(
            !ids.contains(&"STM_054"),
            "enum dışı değer STM_054'ü de tetiklememeli: {ids:?}"
        );
    }

    #[test]
    fn stm018_above_threshold_aggregates_with_sorted_examples() {
        // Input is reversed: the feed summary must not depend on HashMap/chunk iteration order.
        let ids: Vec<String> = (0..51).rev().map(|i| format!("T{i:02}")).collect();
        let rows: Vec<Vec<&str>> = ids
            .iter()
            .map(|id| vec![id.as_str(), id.as_str(), "9"])
            .collect();
        let file = make_file(vec!["trip_id", "stop_id", "continuous_pickup"], rows);
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm018: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_018").collect();
        assert_eq!(
            stm018.len(),
            1,
            "51 ihlal tek feed-özeti olmalı: {stm018:?}"
        );
        assert_eq!(stm018[0].entity_type, EntityType::Feed);
        assert_eq!(stm018[0].observed_value.as_deref(), Some("51"));
        assert_eq!(
            stm018[0]
                .details
                .as_ref()
                .and_then(|d| d.get("affected_rows"))
                .map(String::as_str),
            Some("51"),
        );
        assert_eq!(
            stm018[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_trips"))
                .map(String::as_str),
            Some("T00, T01, T02, T03, T04"),
        );
        assert_eq!(
            stm018[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_0_trip"))
                .map(String::as_str),
            Some("T00"),
        );
        assert_eq!(
            stm018[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_0_observed"))
                .map(String::as_str),
            Some("9"),
        );
        assert_eq!(
            stm018[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_0_stop_id"))
                .map(String::as_str),
            Some("T00"),
        );
    }

    #[test]
    fn stm018_summary_is_the_same_when_the_pending_list_is_compacted() {
        // 2,000 trips × 3 rows: 6,000 pending rows pass the compaction size, so only the 10
        // smallest trips' first rows are kept. The summary must still count every row and show
        // the same trips and lines. Ascending order compacts the smallest trips themselves;
        // reverse order brings them last, after the other trips were compacted away.
        for ascending in [true, false] {
            let order: Vec<u32> = if ascending {
                (0..2000).collect()
            } else {
                (0..2000).rev().collect()
            };
            let mut ids: Vec<String> = Vec::new();
            for &t in &order {
                for _ in 0..3 {
                    ids.push(format!("T{t:04}"));
                }
            }
            let rows: Vec<Vec<&str>> =
                ids.iter().map(|id| vec![id.as_str(), "S1", "9"]).collect();
            let file = make_file(vec!["trip_id", "stop_id", "continuous_pickup"], rows);
            let (_, notices) = validate_stop_times(&file, None, false);
            let stm018: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_018").collect();
            assert_eq!(stm018.len(), 1);
            let d = stm018[0].details.as_ref().expect("summary details");
            assert_eq!(stm018[0].observed_value.as_deref(), Some("6000"));
            assert_eq!(d.get("affected_rows").map(String::as_str), Some("6000"));
            assert_eq!(
                d.get("example_trips").map(String::as_str),
                Some("T0000, T0001, T0002, T0003, T0004")
            );
            for i in 0..ROW_SUMMARY_EXAMPLE_TRIPS {
                // File line of trip i's first row (header is line 1).
                let pos = order.iter().position(|&t| t as usize == i).unwrap();
                let line = (3 * pos + 2).to_string();
                let trip = format!("T{i:04}");
                assert_eq!(d.get(&format!("example_{i}_trip")), Some(&trip), "ascending={ascending}");
                assert_eq!(d.get(&format!("example_{i}_line")), Some(&line), "ascending={ascending}");
            }
            assert!(d.get(&format!("example_{ROW_SUMMARY_EXAMPLE_TRIPS}_trip")).is_none());
        }
    }

    #[test]
    fn stm018_at_or_below_threshold_keeps_pinpoint_notices() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "continuous_pickup",
            ],
            vec![
                vec!["T2", "09:00:00", "09:00:00", "S2", "1", "9"],
                vec!["T2", "09:05:00", "09:05:00", "S3", "2", "1"],
                vec!["T1", "08:00:00", "08:00:00", "S1", "1", "9"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm018: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_018").collect();
        assert_eq!(
            stm018.len(),
            2,
            "düşük hacimde iki pinpoint notice korunmalı"
        );
        assert!(stm018.iter().all(|n| n.entity_type == EntityType::Trip));
        let t2 = stm018
            .iter()
            .find(|n| n.entity_id.as_deref() == Some("T2"))
            .expect("T2 STM_018 notice");
        let details = t2.details.as_ref().expect("pinpoint stop context");
        assert_eq!(details.get("stop_id").map(String::as_str), Some("S2"));
        assert_eq!(details.get("stop_sequence").map(String::as_str), Some("1"));
        assert_eq!(details.get("next_stop_id").map(String::as_str), Some("S3"));
        assert_eq!(
            details.get("next_stop_sequence").map(String::as_str),
            Some("2")
        );
        assert_eq!(
            details.get("next_arrival").map(String::as_str),
            Some("09:05:00")
        );
    }

    #[test]
    fn stm019_above_threshold_aggregates_with_sorted_examples() {
        let ids: Vec<String> = (0..51).rev().map(|i| format!("T{i:02}")).collect();
        let rows: Vec<Vec<&str>> = ids
            .iter()
            .map(|id| vec![id.as_str(), id.as_str(), "9"])
            .collect();
        let file = make_file(vec!["trip_id", "stop_id", "continuous_drop_off"], rows);
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm019: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_019").collect();
        assert_eq!(
            stm019.len(),
            1,
            "51 ihlal tek feed-özeti olmalı: {stm019:?}"
        );
        assert_eq!(stm019[0].entity_type, EntityType::Feed);
        assert_eq!(stm019[0].observed_value.as_deref(), Some("51"));
        assert_eq!(
            stm019[0]
                .details
                .as_ref()
                .and_then(|d| d.get("affected_rows"))
                .map(String::as_str),
            Some("51"),
        );
        assert_eq!(
            stm019[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_trips"))
                .map(String::as_str),
            Some("T00, T01, T02, T03, T04"),
        );
        assert_eq!(
            stm019[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_0_trip"))
                .map(String::as_str),
            Some("T00"),
        );
        assert_eq!(
            stm019[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_0_observed"))
                .map(String::as_str),
            Some("9"),
        );
        assert_eq!(
            stm019[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_0_stop_id"))
                .map(String::as_str),
            Some("T00"),
        );
    }

    #[test]
    fn stm019_aggregate_examples_do_not_repeat_trips() {
        let rows: Vec<Vec<String>> = (0..52)
            .map(|i| {
                vec![
                    format!("T{:02}", i / 2),
                    format!("S{i:02}"),
                    "9".to_string(),
                ]
            })
            .collect();
        let rows: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect();
        let file = make_file(vec!["trip_id", "stop_id", "continuous_drop_off"], rows);
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm019: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_019").collect();
        assert_eq!(
            stm019.len(),
            1,
            "52 ihlal tek feed-özeti olmalı: {stm019:?}"
        );
        assert_eq!(stm019[0].observed_value.as_deref(), Some("52"));
        assert_eq!(
            stm019[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_trips"))
                .map(String::as_str),
            Some("T00, T01, T02, T03, T04"),
        );
    }

    #[test]
    fn stm019_at_or_below_threshold_keeps_pinpoint_notices() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "continuous_drop_off",
            ],
            vec![
                vec!["T2", "09:00:00", "09:00:00", "S2", "1", "9"],
                vec!["T2", "09:05:00", "09:05:00", "S3", "2", "1"],
                vec!["T1", "08:00:00", "08:00:00", "S1", "1", "9"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm019: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_019").collect();
        assert_eq!(
            stm019.len(),
            2,
            "düşük hacimde iki pinpoint notice korunmalı"
        );
        assert!(stm019.iter().all(|n| n.entity_type == EntityType::Trip));
        let t2 = stm019
            .iter()
            .find(|n| n.entity_id.as_deref() == Some("T2"))
            .expect("T2 STM_019 notice");
        let details = t2.details.as_ref().expect("pinpoint stop context");
        assert_eq!(details.get("stop_id").map(String::as_str), Some("S2"));
        assert_eq!(details.get("stop_sequence").map(String::as_str), Some("1"));
        assert_eq!(details.get("next_stop_id").map(String::as_str), Some("S3"));
        assert_eq!(
            details.get("next_stop_sequence").map(String::as_str),
            Some("2")
        );
        assert_eq!(
            details.get("next_arrival").map(String::as_str),
            Some("09:05:00")
        );
    }

    // ── STM_036/032 + finalize output fields (K2 hashmap-merge refactor safety net) ──
    #[test]
    fn duplicate_stop_sequence_produces_stm_032() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "1"],
                vec!["T1", "08:10:00", "08:10:00", "S2", "1"], // repeated stop_sequence
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_032"),
            "STM_032 bekleniyor: {:?}",
            notices
        );
    }

    #[test]
    fn stm032_above_threshold_aggregates_with_sorted_examples() {
        let ids: Vec<String> = (0..51).rev().map(|i| format!("T{i:02}")).collect();
        let mut rows = Vec::with_capacity(102);
        for id in &ids {
            rows.push(vec![id.as_str(), "08:00:00", "08:00:00", "S1", "1"]);
            rows.push(vec![id.as_str(), "08:10:00", "08:10:00", "S2", "1"]);
        }
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            rows,
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm032: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_032").collect();
        assert_eq!(
            stm032.len(),
            1,
            "51 ihlal tek feed-özeti olmalı: {stm032:?}"
        );
        assert_eq!(stm032[0].entity_type, EntityType::Feed);
        assert_eq!(stm032[0].observed_value.as_deref(), Some("51"));
        assert_eq!(
            stm032[0]
                .details
                .as_ref()
                .and_then(|d| d.get("affected_rows"))
                .map(String::as_str),
            Some("51"),
        );
        assert_eq!(
            stm032[0]
                .details
                .as_ref()
                .and_then(|d| d.get("example_trips"))
                .map(String::as_str),
            Some("T00, T01, T02, T03, T04"),
        );
    }

    #[test]
    fn stm032_at_or_below_threshold_keeps_pinpoint_notices() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![
                vec!["T2", "08:00:00", "08:00:00", "S1", "1"],
                vec!["T2", "08:10:00", "08:10:00", "S2", "1"],
                vec!["T1", "09:00:00", "09:00:00", "S1", "1"],
                vec!["T1", "09:10:00", "09:10:00", "S2", "1"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm032: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_032").collect();
        assert_eq!(
            stm032.len(),
            2,
            "düşük hacimde iki pinpoint notice korunmalı"
        );
        assert!(stm032.iter().all(|n| n.entity_type == EntityType::Trip));
        // Same contract change as STM_056: the pinpoint branch also carries `affected_rows`/`example_trips`,
        // because one message template serves both the per-row and feed-summary branches.
        assert!(
            stm032.iter().all(|n| n
                .details
                .as_ref()
                .and_then(|d| d.get("affected_rows"))
                .map(|v| v == "1")
                .unwrap_or(false)),
            "pinpoint notice affected_rows=1 taşımalı"
        );
    }

    /// #97 acceptance matrix: the rule measuring the `stop_sequence` INCREASE requirement must be in
    /// the SPEC class and must stay silent for two legitimate forms that do NOT violate the requirement.
    #[test]
    fn stop_sequence_increase_provision_is_measured_by_a_spec_rule() {
        let meta = gtfs_rules::RULES
            .iter()
            .find(|r| r.id == "STM_032")
            .expect("STM_032 registry'de olmalı");
        assert_eq!(
            meta.rule_class,
            gtfs_core::RuleClass::Spec,
            "artış hükmünü ölçen kural Spec sınıfında olmalı (#97)"
        );
    }

    #[test]
    fn non_consecutive_increasing_stop_sequence_is_silent() {
        // The Spec EXPLICITLY allows: "do not need to be consecutive" (1, 5, 9).
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "1"],
                vec!["T1", "08:10:00", "08:10:00", "S2", "5"],
                vec!["T1", "08:20:00", "08:20:00", "S3", "9"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_032"),
            "ardışık olmayan ama artan değerler STM_032 üretmemeli: {notices:?}"
        );
    }

    #[test]
    fn file_order_decrease_with_increasing_values_produces_no_spec_finding() {
        // 🔑 #97 false-positive gate: rows are reversed IN THE FILE (seq 2 first),
        // but the trip's values increase → the requirement is NOT VIOLATED, so no Spec finding.
        // (The file-order signal belongs to STM_036 and is produced in K6.)
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![
                vec!["T1", "08:10:00", "08:10:00", "S2", "2"],
                vec!["T1", "08:00:00", "08:00:00", "S1", "1"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_032"),
            "dosya sırası ters ama değerler artıyor → STM_032 çıkmamalı: {notices:?}"
        );
    }

    #[test]
    fn non_increasing_shape_dist_produces_stm_056() {
        let cols = vec![
            "trip_id",
            "arrival_time",
            "departure_time",
            "stop_id",
            "stop_sequence",
            "shape_dist_traveled",
        ];
        // equal value
        let file = make_file(
            cols.clone(),
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "1", "100.0"],
                vec!["T1", "08:10:00", "08:10:00", "S2", "2", "100.0"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_056"),
            "eşit değer STM_056 üretmeli: {notices:?}"
        );

        // decreasing value
        let file = make_file(
            cols.clone(),
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "1", "250.0"],
                vec!["T1", "08:10:00", "08:10:00", "S2", "2", "100.0"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_056"),
            "azalan değer STM_056 üretmeli"
        );
    }

    fn stm056_columns() -> Vec<&'static str> {
        vec![
            "trip_id",
            "arrival_time",
            "departure_time",
            "stop_id",
            "stop_sequence",
            "shape_dist_traveled",
        ]
    }

    #[test]
    fn stm056_above_threshold_aggregates_with_row_examples() {
        let ids: Vec<String> = (0..51).rev().map(|i| format!("T{i:02}")).collect();
        let mut rows = Vec::with_capacity(255);
        for id in &ids {
            rows.push(vec![id.as_str(), "08:00:00", "08:00:00", "S0", "0", "90"]);
            rows.push(vec![id.as_str(), "08:05:00", "08:05:00", "S1", "1", "100"]);
            rows.push(vec![id.as_str(), "08:10:00", "08:10:00", "S2", "2", "100"]);
            rows.push(vec![id.as_str(), "08:15:00", "08:15:00", "S3", "3", "120"]);
            rows.push(vec![id.as_str(), "08:20:00", "08:20:00", "S4", "4", "130"]);
        }
        let file = make_file(stm056_columns(), rows);
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm056: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_056").collect();
        assert_eq!(
            stm056.len(),
            1,
            "51 ihlal tek feed özeti olmalı: {stm056:?}"
        );
        let summary = stm056[0];
        assert_eq!(summary.entity_type, EntityType::Feed);
        assert_eq!(summary.observed_value.as_deref(), Some("51"));
        assert_eq!(
            summary.message,
            "In 51 stop_times rows, shape_dist_traveled of the next stop_sequence in the same trip \
             is less than or equal to the previous stop. The value must increase along \
             stop_sequence. First 3 examples: T00 (line 254: 100, expected > 100); \
             T01 (line 249: 100, expected > 100); T02 (line 244: 100, expected > 100)."
        );
        // The Turkish text is exactly what the engine wrote before the message moved to English
        // (issue #201): this branch has no fixture, so the notice-text gate cannot see it.
        let mut turkish = summary.clone();
        gtfs_core::i18n::Translator::new(gtfs_core::i18n::Lang::Tr)
            .unwrap()
            .unwrap()
            .translate(&mut turkish);
        assert_eq!(
            turkish.message,
            "51 stop_times satırında aynı trip içinde sonraki stop_sequence'ın shape_dist_traveled \
             değeri önceki duraktan küçük veya eşit. Bu değer stop_sequence boyunca artmalıdır. \
             İlk örnekler: T00 (satır 254: 100, beklenen > 100); T01 (satır 249: 100, beklenen > 100); \
             T02 (satır 244: 100, beklenen > 100)."
        );
        let d = summary.details.as_ref().expect("STM_056 özeti ayrıntısı");
        assert_eq!(d.get("affected_rows").map(String::as_str), Some("51"));
        assert_eq!(
            d.get("example_trips").map(String::as_str),
            Some("T00, T01, T02, T03, T04")
        );
        // One example per trip, capped at 50: T00..T49, T50 is left out.
        assert_eq!(d.get("example_0_trip").map(String::as_str), Some("T00"));
        assert_eq!(d.get("example_49_trip").map(String::as_str), Some("T49"));
        assert!(d.get("example_50_trip").is_none(), "en fazla 50 örnek");
        // Each example keeps the pinpoint row context the planner card needs.
        for (key, value) in [
            ("example_0_line", "254"),
            ("example_0_observed", "100"),
            ("example_0_expected", "> 100"),
            ("example_0_prev2_stop_id", "S0"),
            ("example_0_prev_stop_id", "S1"),
            ("example_0_stop_id", "S2"),
            ("example_0_next_stop_id", "S3"),
            ("example_0_next2_stop_id", "S4"),
            ("example_0_stop_sequence", "2"),
            ("example_0_prev_shape_dist_traveled", "100"),
            ("example_0_shape_dist_traveled", "100"),
            ("example_0_arrival", "08:10:00"),
            ("example_0_prev2_departure", "08:00:00"),
        ] {
            assert_eq!(d.get(key).map(String::as_str), Some(value), "{key}");
        }
        assert!(d.get("example_0_affected_rows").is_none());
        assert!(d.get("example_0_example_trips").is_none());
    }

    #[test]
    fn zip_streamed_rows_do_not_keep_doubling_slack() {
        // ZIP sizes are not trusted, so streamed stop_times rows grow by doubling; the index
        // must not keep the empty half (mdb-2014: 134.5M slots for 69.5M rows, 1.49 GB).
        use std::io::Write;
        let n = 3_000;
        let mut text = String::from("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        for i in 0..n {
            text.push_str(&format!("T{},08:00:00,08:00:00,S{},{}\n", i / 10, i % 10, i % 10 + 1));
        }
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file("stop_times.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(text.as_bytes()).unwrap();
        let zip_bytes = writer.finish().unwrap().into_inner();
        let file = RawFile {
            name: "stop_times.txt".to_string(),
            headers: ["trip_id", "arrival_time", "departure_time", "stop_id", "stop_sequence"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            rows: Vec::new(),
            raw_text: None,
            bytes: text.len() as u32,
            zip_entry_name: Some("stop_times.txt".to_string()),
            skipped: Default::default(),
        };
        let (index, _) = validate_stop_times(&file, Some((&zip_bytes).into()), false);
        assert_eq!(index.rows.len(), n);
        assert!(
            index.rows.capacity() - index.rows.len() <= index.rows.len() / 8,
            "capacity {} for {} rows",
            index.rows.capacity(),
            index.rows.len()
        );
    }

    #[test]
    fn stm056_summary_counts_the_trips_it_does_not_build() {
        // 120 constant trips: notices are built for the first 50 only, the other 70 are counted.
        // The summary must still report every row and every constant trip, and its examples are
        // the first rows of the first 50 trips.
        let mut rows: Vec<Vec<String>> = Vec::new();
        for i in 0..120 {
            let trip = format!("C{i:03}");
            for seq in 1..=4u32 {
                rows.push(vec![
                    trip.clone(),
                    "08:00:00".into(),
                    "08:00:00".into(),
                    format!("S{seq}"),
                    seq.to_string(),
                    "7".into(),
                ]);
            }
        }
        let rows: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect();
        let file = make_file(stm056_columns(), rows);
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm056: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_056").collect();
        assert_eq!(stm056.len(), 1);
        let d = stm056[0].details.as_ref().expect("summary details");
        assert_eq!(d.get("affected_rows").map(String::as_str), Some("360"));
        assert_eq!(stm056[0].observed_value.as_deref(), Some("360"));
        assert_eq!(d.get("constant_trips").map(String::as_str), Some("120"));
        assert_eq!(d.get("example_trips").map(String::as_str), Some("C000, C001, C002, C003, C004"));
        assert_eq!(d.get("example_0_trip").map(String::as_str), Some("C000"));
        assert_eq!(d.get("example_49_trip").map(String::as_str), Some("C049"));
        assert!(d.get("example_50_trip").is_none());
    }

    #[test]
    fn stm056_marks_a_trip_whose_every_stop_has_the_same_distance() {
        // ptp export: 2,010 trips wrote one value (25.644928) into every stop. The finding says
        // the whole trip is constant; a trip with only one bad step is not marked.
        let mut rows: Vec<Vec<String>> = Vec::new();
        for i in 0..30 {
            let trip = format!("C{i:02}");
            for seq in 1..=4u32 {
                rows.push(vec![
                    trip.clone(),
                    "08:00:00".into(),
                    "08:00:00".into(),
                    format!("S{seq}"),
                    seq.to_string(),
                    "25.644928".into(),
                ]);
            }
        }
        for i in 0..30 {
            let trip = format!("P{i:02}");
            for (seq, dist) in [(1u32, "0"), (2, "10"), (3, "10"), (4, "30")] {
                rows.push(vec![
                    trip.clone(),
                    "08:00:00".into(),
                    "08:00:00".into(),
                    format!("S{seq}"),
                    seq.to_string(),
                    dist.into(),
                ]);
            }
        }
        let rows: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect();
        let file = make_file(stm056_columns(), rows);
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm056: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_056").collect();
        assert_eq!(stm056.len(), 1, "120 ihlal tek feed özeti");
        let d = stm056[0].details.as_ref().expect("özet ayrıntısı");
        assert_eq!(d.get("affected_rows").map(String::as_str), Some("120"));
        assert_eq!(d.get("constant_trips").map(String::as_str), Some("30"));
        // Examples are in trip order: C00.. first (constant), then P00.. (one bad step).
        assert_eq!(d.get("example_0_trip").map(String::as_str), Some("C00"));
        assert_eq!(
            d.get("example_0_trip_constant_value").map(String::as_str),
            Some("25.644928")
        );
        assert_eq!(
            d.get("example_0_trip_stop_count").map(String::as_str),
            Some("4")
        );
        assert_eq!(d.get("example_30_trip").map(String::as_str), Some("P00"));
        assert!(d.get("example_30_trip_constant_value").is_none());
    }

    #[test]
    fn stm056_examples_take_one_row_per_trip_before_a_second() {
        // Two trips, 30 failing rows each (60 > threshold): the first round takes one row from
        // each trip, later rounds fill up to the 50-example cap.
        let mut rows: Vec<Vec<String>> = Vec::new();
        for trip in ["TA", "TB"] {
            for seq in 0..31u32 {
                rows.push(vec![
                    trip.to_string(),
                    "08:00:00".to_string(),
                    "08:00:00".to_string(),
                    format!("S{seq}"),
                    seq.to_string(),
                    "100".to_string(),
                ]);
            }
        }
        let rows: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect();
        let file = make_file(stm056_columns(), rows);
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm056: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_056").collect();
        assert_eq!(stm056.len(), 1);
        let d = stm056[0].details.as_ref().expect("özet ayrıntısı");
        assert_eq!(d.get("affected_rows").map(String::as_str), Some("60"));
        let trip = |i: usize| d.get(&format!("example_{i}_trip")).cloned();
        assert_eq!(trip(0).as_deref(), Some("TA"));
        assert_eq!(trip(1).as_deref(), Some("TB"));
        assert_eq!(trip(2).as_deref(), Some("TA"));
        assert_eq!(trip(3).as_deref(), Some("TB"));
        assert_eq!(
            d.get("example_0_stop_sequence").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            d.get("example_2_stop_sequence").map(String::as_str),
            Some("2")
        );
        assert!(trip(49).is_some());
        assert!(trip(50).is_none(), "en fazla 50 örnek");
    }

    #[test]
    fn stm056_at_or_below_threshold_keeps_pinpoint_notices() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "shape_dist_traveled",
            ],
            vec![
                vec!["T2", "08:00:00", "08:00:00", "S1", "1", "100"],
                vec!["T2", "08:10:00", "08:10:00", "S2", "2", "100"],
                vec!["T1", "09:00:00", "09:00:00", "S1", "1", "250"],
                vec!["T1", "09:10:00", "09:10:00", "S2", "2", "100"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let stm056: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_056").collect();
        assert_eq!(
            stm056.len(),
            2,
            "düşük hacimde iki pinpoint notice korunmalı"
        );
        assert!(stm056.iter().all(|n| n.entity_type == EntityType::Trip));
        // Each critical STM_056 finding is a pinpoint notice and carries its own row context.
        assert!(
            stm056.iter().all(|n| n
                .details
                .as_ref()
                .and_then(|d| d.get("affected_rows"))
                .map(|v| v == "1")
                .unwrap_or(false)),
            "pinpoint notice affected_rows=1 taşımalı"
        );
        assert!(stm056.iter().all(|n| n
            .details
            .as_ref()
            .is_some_and(|d| d.contains_key("example_trips"))));
    }

    #[test]
    fn increasing_or_missing_shape_dist_no_stm_056() {
        let cols = vec![
            "trip_id",
            "arrival_time",
            "departure_time",
            "stop_id",
            "stop_sequence",
            "shape_dist_traveled",
        ];
        // artan → temiz
        let file = make_file(
            cols.clone(),
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "1", "100.0"],
                vec!["T1", "08:10:00", "08:10:00", "S2", "2", "250.0"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_056"),
            "artan değer temiz olmalı"
        );

        // one missing → no comparison (STM_017 scope)
        let file = make_file(
            cols,
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "1", "100.0"],
                vec!["T1", "08:10:00", "08:10:00", "S2", "2", ""],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_056"),
            "eksik değerde STM_056 olmamalı"
        );
    }

    /// STM_003/004 malformed on every row: one feed-wide finding per field with the row and trip
    /// counts and the first trips as examples; one good time keeps the per-trip findings.
    #[test]
    fn a_field_malformed_on_every_row_is_one_file_finding() {
        let rows = |arrival: &'static str| {
            vec![
                vec!["T1", "07:00", "07:00", "S1", "1"],
                vec!["T1", "07:10", "07:10", "S2", "2"],
                vec!["T2", "08:00", "08:00", "S1", "1"],
                vec!["T2", arrival, "08:10", "S2", "2"],
                vec!["T3", "09:00", "09:00", "S1", "1"],
            ]
        };
        let headers = vec!["trip_id", "arrival_time", "departure_time", "stop_id", "stop_sequence"];
        let (_, notices) = validate_stop_times(&make_file(headers.clone(), rows("08:10")), None, false);
        for (rule, field) in [("STM_003", "arrival_time"), ("STM_004", "departure_time")] {
            let found: Vec<&Notice> = notices.iter().filter(|n| n.rule_id == rule).collect();
            assert_eq!(found.len(), 1, "{rule}");
            let n = found[0];
            assert_eq!((n.entity_type, n.entity_id.as_deref(), n.scope_key.as_deref()), (EntityType::Feed, None, None));
            assert_eq!((n.line, n.field.as_deref()), (Some(2), Some(field)));
            let d = n.details.as_ref().unwrap();
            let get = |k: &str| d.get(k).map(String::as_str);
            assert_eq!((get("affected_rows"), get("instance_count"), get("trip_count")), (Some("5"), Some("5"), Some("3")));
            assert_eq!((get("example_0_trip"), get("example_0_line"), get("example_0_observed")), (Some("T1"), Some("2"), Some("07:00")));
            assert_eq!((get("example_0_next_arrival"), get("example_2_trip")), (Some("07:10"), Some("T3")));
            assert_eq!(get("example_3_trip"), None);
            assert!(n.message.contains("on any of the 5 rows"), "{}", n.message);
        }
        // One readable arrival: STM_003 stays per trip, STM_004 (all bad) is one file finding.
        let (_, notices) = validate_stop_times(&make_file(headers, rows("08:10:00")), None, false);
        let count = |rule: &str| notices.iter().filter(|n| n.rule_id == rule).count();
        assert_eq!((count("STM_003"), count("STM_004")), (3, 1));
    }

    /// STM_003/004: one notice per trip at its first malformed row, with the row count for the
    /// score; the neighbour columns still show the raw text of the next malformed row.
    #[test]
    fn malformed_times_are_reported_once_per_trip() {
        let file = make_file(
            vec!["trip_id", "arrival_time", "departure_time", "stop_id", "stop_sequence"],
            vec![
                vec!["T1", "07:00", "07:00", "S1", "1"],
                vec!["T1", "07:10", "07:10:00", "S2", "2"],
                vec!["T1", "07:20", "07:20:00", "S3", "3"],
                vec!["T2", "08:00:00", "08:00:00", "S1", "1"],
                vec!["T2", "8h10", "08:10:00", "S2", "2"],
                vec!["T3", "09:00:00", "09:00:00", "S1", "1"],
                vec!["T1", "07:30", "07:30:00", "S4", "4"],
                vec!["T1", "07:40", "07:40:00", "S5", "5"],
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let rows = |rule: &str| -> Vec<(Option<&str>, Option<u64>, Option<&str>)> {
            notices
                .iter()
                .filter(|n| n.rule_id == rule)
                .map(|n| {
                    let count = n.details.as_ref().and_then(|d| d.get("instance_count"));
                    (n.entity_id.as_deref(), n.line, count.map(String::as_str))
                })
                .collect()
        };
        // T1's last rows come after other trips: a run of their own, closed at the end of the file.
        assert_eq!(
            rows("STM_003"),
            vec![(Some("T1"), Some(2), Some("3")), (Some("T2"), Some(6), None), (Some("T1"), Some(8), Some("2"))]
        );
        assert_eq!(rows("STM_004"), vec![(Some("T1"), Some(2), None)]);
        let first = notices.iter().find(|n| n.rule_id == "STM_003").unwrap();
        let d = first.details.as_ref().unwrap();
        assert_eq!(d.get("arrival").map(String::as_str), Some("07:00"));
        assert_eq!(d.get("next_arrival").map(String::as_str), Some("07:10"));
    }

    #[test]
    fn out_of_order_stop_sequence_produces_stm_036() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "5"],
                vec!["T1", "08:10:00", "08:10:00", "S2", "2"], // 2 < 5 → file order is broken
            ],
        );
        let (idx, notices) = validate_stop_times(&file, None, false);
        let stm036: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_036").collect();
        assert_eq!(
            stm036.len(),
            1,
            "STM_036 trip başına TEK kez üretilmeli: {:?}",
            notices
        );
        assert_eq!(
            idx.unsorted_seq_trips.len(),
            1,
            "STM_036 unsorted_seq_trips'e bir kayıt eklemeli"
        );
    }

    #[test]
    fn finalize_index_fields_preserved() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
                "continuous_pickup",
            ],
            vec![
                vec!["T1", "08:00:00", "08:00:00", "S1", "1", "0"], // continuous_pickup=0 → T1 continuous
                vec!["T1", "08:10:00", "08:10:00", "S2", "2", ""],
                vec!["T2", "09:00:00", "09:00:00", "S1", "1", ""],
            ],
        );
        let (idx, _) = validate_stop_times(&file, None, false);
        assert_eq!(idx.total_rows, 3);
        assert_eq!(idx.trip_ranges.len(), 2);
        assert!(idx.trip_id_set.contains("T1") && idx.trip_id_set.contains("T2"));
        assert!(idx.stop_id_set.contains("S1") && idx.stop_id_set.contains("S2"));
        assert_eq!(idx.trip_first_line.get("T1").copied(), Some(2)); // first data row = row 2
        assert_eq!(idx.trip_first_line.get("T2").copied(), Some(4));
        assert_eq!(idx.stop_first_line.get("S1").copied(), Some(2)); // S1 first appears on row 2
        assert!(
            idx.continuous_trips.contains("T1"),
            "T1 continuous_pickup=0 → continuous_trips'te olmalı"
        );
        assert!(!idx.continuous_trips.contains("T2"));
        assert_eq!(idx.trip_stop_set.get("T1").map(|s| s.len()), Some(2)); // S1,S2
                                                                           // trips ordered by stop_sequence.
        let t1 = idx.sorted_stops("T1").expect("T1 trips'te olmalı");
        assert_eq!(t1[0].stop_sequence(), Some(1));
        assert_eq!(t1[1].stop_sequence(), Some(2));
    }

    #[test]
    fn w1_inplace_grouping_orders_by_seq_with_file_order_tiebreak() {
        // #15 W1: trips interleaved in the file, sequences disordered, seq=1 twice in T1.
        // In-place permutation: (a) group by trip, (b) within-trip sequence ASC,
        // (c) file order for equal sequences (determinism), (d) trip_ranges correct.
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![
                vec!["T2", "09:02:00", "09:02:00", "S_B", "2"], // row 2 (T2 = idx 0)
                vec!["T1", "08:30:00", "08:30:00", "S_a", "3"], // row 3 (T1 = idx 1)
                vec!["T2", "09:01:00", "09:01:00", "S_A", "1"], // row 4
                vec!["T1", "08:00:00", "08:00:00", "S_c", "1"], // row 5 (seq=1 #1)
                vec!["T1", "08:00:00", "08:00:00", "S_d", "1"], // row 6 (seq=1 #2 dup)
                vec!["T1", "08:10:00", "08:10:00", "S_b", "2"], // row 7
            ],
        );
        let (idx, _) = validate_stop_times(&file, None, false);
        assert_eq!(idx.total_rows, 6);
        assert_eq!(idx.trip_ranges.len(), 2);

        let t1: Vec<_> = idx
            .sorted_stops("T1")
            .unwrap()
            .iter()
            .map(|s| (idx.stop_id_of(s).to_string(), s.stop_sequence()))
            .collect();
        assert_eq!(
            t1,
            vec![
                ("S_c".into(), Some(1)),
                ("S_d".into(), Some(1)),
                ("S_b".into(), Some(2)),
                ("S_a".into(), Some(3)),
            ],
            "T1: sequence ASC + eşit seq'te dosya sırası (S_c < S_d)"
        );

        let t2: Vec<_> = idx
            .sorted_stops("T2")
            .unwrap()
            .iter()
            .map(|s| (idx.stop_id_of(s).to_string(), s.stop_sequence()))
            .collect();
        assert_eq!(
            t2,
            vec![("S_A".into(), Some(1)), ("S_B".into(), Some(2))],
            "T2 ayrı grup, sequence ASC"
        );
    }

    #[test]
    fn scope_key_is_trip_id() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![vec!["TRIP_X", "08:00:00", "08:00:00", "S1", ""]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let n = notices
            .iter()
            .find(|n| n.rule_id == "STM_005")
            .expect("STM_005 olmalı");
        assert_eq!(
            n.scope_key.as_deref(),
            Some("TRIP_X"),
            "scope_key trip_id olmalı"
        );
    }

    #[test]
    fn only_arrival_time_produces_stm_034() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![vec!["T1", "08:00:00", "", "S1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_034"),
            "Yalnızca arrival_time dolu → STM_034 olmalı. Notices: {:?}",
            notices
        );
    }

    #[test]
    fn only_departure_time_produces_stm_034() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![vec!["T1", "", "08:00:00", "S1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_034"),
            "Yalnızca departure_time dolu → STM_034 olmalı. Notices: {:?}",
            notices
        );
    }

    #[test]
    fn both_times_empty_no_stm_034() {
        let file = make_file(
            vec![
                "trip_id",
                "arrival_time",
                "departure_time",
                "stop_id",
                "stop_sequence",
            ],
            vec![vec!["T1", "", "", "S1", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_034"),
            "İkisi de boş → STM_034 üretilmemeli. Notices: {:?}",
            notices
        );
    }

    // ── STM Flex ────────────────────────────────────────────────────────────────

    #[test]
    fn stm_037_arrival_time_forbidden_in_flex_window() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "start_pickup_drop_off_window",
                "arrival_time",
                "departure_time",
            ],
            vec![vec!["T1", "", "1", "08:00:00", "08:00:00", ""]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_037"),
            "STM_037 bekleniyor: {:?}",
            notices
        );
    }

    #[test]
    fn stm_038_start_window_after_end_window() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_booking_rule_id",
            ],
            vec![vec!["T1", "", "1", "10:00:00", "09:00:00", "BR1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_038"),
            "STM_038 bekleniyor: {:?}",
            notices
        );
    }

    #[test]
    fn stm_038_equal_windows_are_reported() {
        // Zero-length window: MobilityData requires "strictly later" and the rule is Interop.
        // Until 2026-08-18 the code checked only `>`; in `mdb-2741` MD produced 38 findings while we produced 0.
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_booking_rule_id",
            ],
            vec![vec!["T1", "", "1", "13:09:00", "13:09:00", "BR1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_038"),
            "Eşit pencerelerde STM_038 bekleniyor: {:?}",
            notices
        );
    }

    #[test]
    fn stm_038_ordered_windows_are_clean() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_booking_rule_id",
            ],
            vec![vec!["T1", "", "1", "09:00:00", "17:00:00", "BR1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_038"),
            "start < end temiz olmalı: {:?}",
            notices
        );
    }

    /// STM_034 says "exactly one is defined"—about PRESENCE. A malformed value is NOT "absent".
    ///
    /// 🔴 Regression: a parse error in `arrival_time`/`departure_time` returns `None`, and while
    /// the rule treats that as an empty field it invents asymmetry for a populated row. STM_003/STM_004
    /// already report the real defect on the same row; no second, WRONG finding should be emitted.
    /// STM_015/016 made this mistake 101,621 times in mdb-2727.
    #[test]
    fn stm_034_does_not_fire_when_one_time_is_present_but_malformed() {
        // 🔴 CASE SELECTION MATTERS: if both fields are malformed the rule is already silent, so such a
        // fixture cannot TEST the gate (I made this mistake in the first version and the break-test caught it).
        // The real false-positive shape: ONE malformed, the OTHER valid—the old code saw this as
        // "(None, Some)" and invented asymmetry.
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "arrival_time",
                "departure_time",
            ],
            vec![vec!["T1", "S1", "1", "8:30", "08:31:00"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_034"),
            "iki alan da DOLU (yalnız biçimi bozuk) — STM_034 asimetri uydurmamalı: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_003"),
            "gerçek kusuru bildiren kural SUSMAMALI"
        );
    }

    /// STM_034 must still fire for genuinely one-sided emptiness—the gate must not be too broad.
    #[test]
    fn stm_034_still_fires_when_one_side_is_genuinely_empty() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "arrival_time",
                "departure_time",
            ],
            vec![vec!["T1", "S1", "1", "08:30:00", ""]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_034"),
            "arrival dolu, departure GERÇEKTEN boş — STM_034 ateşlemeli: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
    }

    /// STM_047 says "timepoint=1 but neither time is defined"; a malformed value is not undefined.
    #[test]
    fn stm_047_does_not_fire_when_times_are_present_but_malformed() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "arrival_time",
                "departure_time",
                "timepoint",
            ],
            vec![vec!["T1", "S1", "1", "8:30", "8:31", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_047"),
            "iki alan da DOLU (biçimi bozuk) — STM_047 'tanımlı değil' dememeli: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
    }

    /// Two genuinely empty fields + timepoint=1 → STM_047 must fire.
    #[test]
    fn stm_047_still_fires_when_both_times_are_genuinely_empty() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "arrival_time",
                "departure_time",
                "timepoint",
            ],
            vec![vec!["T1", "S1", "1", "", "", "1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_047"),
            "iki alan da GERÇEKTEN boş — STM_047 ateşlemeli: {:?}",
            notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn stm_058_malformed_window_is_reported_not_swallowed() {
        // `.ok().flatten()` used to swallow the error: no finding was emitted, the value disappeared,
        // and STM_038 also stayed silent because it had nothing to compare.
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
            ],
            vec![vec!["T1", "", "1", "9am", "10:00:00"]],
        );
        let (index, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_058"
                && n.field.as_deref() == Some("start_pickup_drop_off_window")),
            "STM_058 bekleniyor ve alanı start_pickup_drop_off_window olmalı: {:?}",
            notices
        );
        assert!(
            index
                .flex_map
                .values()
                .all(|f| f.start_pickup_drop_off_window.is_none()),
            "parse edilemeyen değer kayda GİRMEMELİ"
        );
    }

    #[test]
    fn stm_058_silent_for_valid_windows() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
            ],
            vec![vec!["T1", "", "1", "09:00:00", "25:30:00"]], // above 24:00 is valid in GTFS
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_058"),
            "geçerli pencere STM_058 üretmemeli: {:?}",
            notices
        );
    }

    #[test]
    fn stm_039_location_id_without_window() {
        let file = make_file(
            vec!["trip_id", "stop_sequence", "location_id"],
            vec![vec!["T1", "1", "LOC1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_039"),
            "STM_039 bekleniyor: {:?}",
            notices
        );
    }

    #[test]
    fn stm_040_flex_window_without_booking_rule() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
            ],
            vec![vec!["T1", "1", "08:00:00", "10:00:00"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_040"),
            "STM_040 bekleniyor: {:?}",
            notices
        );
    }

    #[test]
    fn stm_041_stop_id_and_location_id_conflict() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "location_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_booking_rule_id",
            ],
            vec![vec!["T1", "S1", "1", "LOC1", "08:00:00", "10:00:00", "BR1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            notices.iter().any(|n| n.rule_id == "STM_041"),
            "STM_041 bekleniyor: {:?}",
            notices
        );
    }

    #[test]
    fn valid_flex_stop_time_no_notices() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_sequence",
                "location_id",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
                "pickup_booking_rule_id",
            ],
            vec![vec!["T1", "1", "LOC1", "08:00:00", "10:00:00", "BR1"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        let flex_notices: Vec<_> = notices
            .iter()
            .filter(|n| {
                matches!(
                    n.rule_id.as_str(),
                    "STM_037" | "STM_038" | "STM_039" | "STM_040" | "STM_041"
                )
            })
            .collect();
        assert!(
            flex_notices.is_empty(),
            "Geçerli Flex stop_time için Flex notice olmamalı: {:?}",
            flex_notices
        );
    }
    #[test]
    fn stm_059_flags_on_demand_type_without_booking_rule() {
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "pickup_type",
                "drop_off_type",
                "pickup_booking_rule_id",
            ],
            vec![
                vec!["T1", "S1", "1", "2", "0", ""], // pickup_type=2, no rule → count
                vec!["T2", "S1", "1", "0", "2", ""], // drop_off_type=2, no rule → count
                vec!["T3", "S1", "1", "2", "0", "BR1"], // rule exists → silent
                vec!["T4", "S1", "1", "0", "0", ""], // not enum 2 → silent
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, true);
        let hits: Vec<_> = notices.iter().filter(|n| n.rule_id == "STM_059").collect();
        assert_eq!(hits.len(), 2, "yalnız iki satır: {hits:?}");
    }

    #[test]
    fn stm_059_silent_without_booking_rules_file() {
        // Writing an ID without booking_rules.txt would break the FK (BKR_017) → recommendation cannot apply.
        // The measurement produced 97,355 rows without this gate and 27 with it.
        let file = make_file(
            vec!["trip_id", "stop_id", "stop_sequence", "pickup_type"],
            vec![vec!["T1", "S1", "1", "2"]],
        );
        let (_, notices) = validate_stop_times(&file, None, false);
        assert!(
            !notices.iter().any(|n| n.rule_id == "STM_059"),
            "{notices:?}"
        );
    }

    #[test]
    fn stm_059_and_stm_040_measure_different_rows() {
        // STM_040 checks the Flex WINDOW, STM_059 the on-demand ENUM VALUE.
        // A windowless dial-a-ride row was silent in STM_040—that was the gap.
        let file = make_file(
            vec![
                "trip_id",
                "stop_id",
                "stop_sequence",
                "pickup_type",
                "start_pickup_drop_off_window",
                "end_pickup_drop_off_window",
            ],
            vec![
                vec!["T1", "S1", "1", "2", "", ""],               // STM_059 only
                vec!["T2", "", "1", "0", "08:00:00", "10:00:00"], // STM_040 only
            ],
        );
        let (_, notices) = validate_stop_times(&file, None, true);
        let s59: Vec<_> = notices
            .iter()
            .filter(|n| n.rule_id == "STM_059")
            .map(|n| n.entity_id.as_deref())
            .collect();
        let s40: Vec<_> = notices
            .iter()
            .filter(|n| n.rule_id == "STM_040")
            .map(|n| n.entity_id.as_deref())
            .collect();
        assert_eq!(s59, vec![Some("T1")], "STM_059 yalnız T1");
        assert_eq!(s40, vec![Some("T2")], "STM_040 yalnız T2");
    }
}
