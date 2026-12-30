use std::borrow::Cow;
use std::collections::HashSet;

use gtfs_core::{EntityType, Severity};

use super::common::{get_col, get_col_raw, make_k2_notice, parse_f64_col, parse_u32_col};
use super::stop_times::{next_csv_record, plain_decimal, PlainLine, ZipCsvReader};
use crate::k1_parse::RawFile;

/// shape_id interning table — same pattern as `TripInternTable`.
///
/// In shapes.txt every point used to carry its own `shape_id`: 40.9M `String` values in Entur,
/// but only 28,604 distinct values (average ~48 characters, too large for SmolStr's 23-byte
/// inline limit → a separate heap allocation for each, ≈2.4 GB). Each point now stores a
/// 4-byte index and the text is kept once in this table.
///
/// Index 0 means an empty/missing shape_id (as in the trips pattern).
#[derive(Debug, Clone)]
pub struct ShapeInternTable {
    ids: Vec<smol_str::SmolStr>,
}

impl Default for ShapeInternTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ShapeInternTable {
    pub fn new() -> Self {
        Self {
            ids: vec![smol_str::SmolStr::default()],
        }
    }
    /// The point's shape_id text; "" for an unknown index or empty value.
    #[inline]
    pub fn id<'a>(&'a self, sp: &ShapePoint) -> &'a str {
        self.ids
            .get(sp.shape_idx as usize)
            .map(smol_str::SmolStr::as_str)
            .unwrap_or("")
    }
    /// Text from an index (when the point is not available).
    #[inline]
    pub fn id_at(&self, idx: u32) -> &str {
        self.ids
            .get(idx as usize)
            .map(smol_str::SmolStr::as_str)
            .unwrap_or("")
    }
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.len() <= 1
    }

    /// Interns text and returns its index. Empty text → 0.
    /// The parse path uses its own hash map (no linear search over 40.9M rows);
    /// this method is for small tables and test setup.
    pub fn intern(&mut self, id: &str) -> u32 {
        if id.is_empty() {
            return 0;
        }
        if let Some(pos) = self.ids.iter().position(|x| x == id) {
            return pos as u32;
        }
        self.ids.push(smol_str::SmolStr::from(id));
        (self.ids.len() - 1) as u32
    }
}

/// One parsed shapes.txt row, on its way into [`ShapeRows`].
#[derive(Debug, Clone)]
pub struct ShapePointRecord {
    point: ShapePoint,
    /// NaN = field missing/unparseable
    dist: f64,
}

impl ShapePointRecord {
    pub fn new(
        shape_idx: u32,
        shape_pt_lat: Option<f64>,
        shape_pt_lon: Option<f64>,
        shape_pt_sequence: Option<u32>,
        shape_dist_traveled: Option<f64>,
        line: u32,
    ) -> Self {
        Self {
            point: ShapePoint {
                shape_idx,
                lat: shape_pt_lat.unwrap_or(f64::NAN),
                lon: shape_pt_lon.unwrap_or(f64::NAN),
                seq: shape_pt_sequence.unwrap_or(u32::MAX),
                line,
            },
            dist: shape_dist_traveled.unwrap_or(f64::NAN),
        }
    }
}

/// One stored shapes.txt point, without `shape_dist_traveled` (see [`ShapeRows`]).
///
/// Memory: mdb-2014 holds about 100M of these, so every byte costs ×100M. `Option` wrappers carry
/// no niche and wasted 8 bytes per field; fields are sentinels behind an `Option` API, and
/// `shape_id` is a `ShapeInternTable` index. `packed(4)` removes the 4 bytes of tail padding;
/// the f64 fields are private and only ever copied out, never referenced.
#[derive(Debug, Clone, Copy)]
#[repr(C, packed(4))]
pub struct ShapePoint {
    /// `ShapeInternTable` index; 0 = empty/missing shape_id
    shape_idx: u32,
    /// NaN = field missing/unparseable
    lat: f64,
    /// NaN = field missing/unparseable
    lon: f64,
    /// u32::MAX = field missing/unparseable
    seq: u32,
    pub line: u32,
}

impl ShapePoint {
    #[inline]
    pub fn shape_idx(&self) -> u32 {
        self.shape_idx
    }

    #[inline]
    pub fn shape_pt_lat(&self) -> Option<f64> {
        let lat = self.lat;
        (!lat.is_nan()).then_some(lat)
    }
    #[inline]
    pub fn shape_pt_lon(&self) -> Option<f64> {
        let lon = self.lon;
        (!lon.is_nan()).then_some(lon)
    }
    #[inline]
    pub fn shape_pt_sequence(&self) -> Option<u32> {
        let seq = self.seq;
        (seq != u32::MAX).then_some(seq)
    }
    /// The Notice API expects u64.
    #[inline]
    pub fn line_u64(&self) -> u64 {
        u64::from(self.line)
    }
}

// Size guard: compilation fails if this exceeds 28 B.
// 88 B (with Option) → 56 B (sentinel) → 40 B (shape_id interning) → 28 B (distance column, packing).
const _: () = assert!(std::mem::size_of::<ShapePoint>() <= 28);

/// shapes.txt points in file order; reads like a slice of [`ShapePoint`].
///
/// `shape_dist_traveled` is a separate column that exists only when the feed has at least one
/// value: mdb-2014 leaves it empty on every point and DELFI has no such column, yet each point paid
/// 8 bytes for it. It stays f64 (`CompactStopTime` uses f32): SHP_005 checks monotonicity with an
/// EXACT comparison (#94), and f32 rounding could collapse adjacent values on dense points.
#[derive(Debug, Clone, Default)]
pub struct ShapeRows {
    points: Vec<ShapePoint>,
    /// Empty, or one value per point (NaN = missing).
    dists: Vec<f64>,
}

impl ShapeRows {
    pub fn reserve(&mut self, additional: usize) {
        self.points.reserve(additional);
    }
    pub fn reserve_exact(&mut self, additional: usize) {
        self.points.reserve_exact(additional);
    }
    pub fn capacity(&self) -> usize {
        self.points.capacity()
    }
    pub fn shrink_to_fit(&mut self) {
        self.points.shrink_to_fit();
        self.dists.shrink_to_fit();
    }
    pub fn push(&mut self, r: ShapePointRecord) {
        if !r.dist.is_nan() && self.dists.is_empty() {
            // First value in the feed: size the column like the points, earlier rows are missing.
            self.dists.reserve_exact(self.points.capacity().max(self.points.len() + 1));
            self.dists.resize(self.points.len(), f64::NAN);
            self.dists.push(r.dist);
        } else if !self.dists.is_empty() {
            self.dists.push(r.dist);
        }
        self.points.push(r.point);
    }
    /// Whether any point in the feed has a `shape_dist_traveled`.
    pub fn has_dist(&self) -> bool {
        !self.dists.is_empty()
    }
    /// `shape_dist_traveled` of the point at position `i`.
    #[inline]
    pub fn dist(&self, i: usize) -> Option<f64> {
        self.dists.get(i).copied().filter(|d| !d.is_nan())
    }
    /// Points with their `shape_dist_traveled`.
    pub fn iter_with_dist(&self) -> impl Iterator<Item = (&ShapePoint, Option<f64>)> {
        self.points.iter().enumerate().map(|(i, p)| (p, self.dist(i)))
    }
    pub fn remove_shape(&mut self, shape_idx: u32) {
        let mut points = self.points.iter();
        self.dists.retain(|_| points.next().is_some_and(|p| p.shape_idx != shape_idx));
        self.points.retain(|p| p.shape_idx != shape_idx);
    }
    pub fn truncate(&mut self, len: usize) {
        self.points.truncate(len);
        self.dists.truncate(len);
    }
}

impl std::ops::Deref for ShapeRows {
    type Target = [ShapePoint];
    #[inline]
    fn deref(&self) -> &[ShapePoint] {
        &self.points
    }
}

impl<'a> IntoIterator for &'a ShapeRows {
    type Item = &'a ShapePoint;
    type IntoIter = std::slice::Iter<'a, ShapePoint>;
    fn into_iter(self) -> Self::IntoIter {
        self.points.iter()
    }
}

impl FromIterator<ShapePointRecord> for ShapeRows {
    fn from_iter<I: IntoIterator<Item = ShapePointRecord>>(iter: I) -> Self {
        let mut rows = Self::default();
        for r in iter {
            rows.push(r);
        }
        rows
    }
}

impl From<Vec<ShapePointRecord>> for ShapeRows {
    fn from(v: Vec<ShapePointRecord>) -> Self {
        v.into_iter().collect()
    }
}

/// SHP_008: the `shape_pt_sequence` values one shape has used so far.
///
/// While the values increase, none can repeat, so only the largest is kept, plus where the shape's
/// rows are. The first value that does not increase builds the full set from the rows already
/// stored. That happens at most once per shape, so the total work stays linear for any row order.
/// Keeping a set for every shape cost one hash insert and one entry per point (~100M on mdb-2014).
#[derive(Default)]
struct SeqSeen {
    max: Option<u32>,
    /// Row positions of this shape as [start, end) runs; usually the single `first` run.
    first: (u32, u32),
    rest: Vec<(u32, u32)>,
    set: Option<HashSet<u32>>,
}

impl SeqSeen {
    /// Whether the shape may already use `seq`. Never false for a used one; a value below the
    /// largest counts as used until the set is built.
    #[inline]
    fn has(&self, seq: u32) -> bool {
        match (&self.set, self.max) {
            (Some(set), _) => set.contains(&seq),
            (None, max) => max.is_some_and(|max| seq <= max),
        }
    }

    /// Records `seq` of the row about to be stored at `pos`; false when the shape already used it.
    fn insert(&mut self, seq: u32, pos: u32, rows: &ShapeRows) -> bool {
        if let Some(set) = &mut self.set {
            return set.insert(seq);
        }
        let Some(max) = self.max else {
            self.max = Some(seq);
            self.first = (pos, pos + 1);
            return true;
        };
        if seq > max {
            self.max = Some(seq);
            let last = self.rest.last_mut().unwrap_or(&mut self.first);
            if last.1 == pos {
                last.1 += 1;
            } else {
                self.rest.push((pos, pos + 1));
            }
            return true;
        }
        // `max` is added by hand: u32::MAX is the stored form of a missing sequence.
        let mut set: HashSet<u32> = std::iter::once(self.first)
            .chain(std::mem::take(&mut self.rest))
            .flat_map(|(a, b)| &rows[a as usize..b as usize])
            .filter_map(ShapePoint::shape_pt_sequence)
            .chain([max])
            .collect();
        let new = set.insert(seq);
        self.set = Some(set);
        new
    }
}

/// What the rows of the file leave behind.
#[derive(Default)]
struct Points {
    records: ShapeRows,
    intern: ShapeInternTable,
    intern_map: rustc_hash::FxHashMap<smol_str::SmolStr, u32>,
    /// Points of a shape follow each other, so nearly every row finds its shape here.
    last_shape: Option<(smol_str::SmolStr, u32)>,
    /// SHP_008 state per shape, by intern index (dense).
    seq_seen: Vec<SeqSeen>,
    total_rows: usize,
}

impl Points {
    /// Index of a shape_id; a new one is added. Text is stored once, points carry the index.
    #[inline]
    fn shape_idx(&mut self, shape_id: &str) -> u32 {
        if shape_id.is_empty() {
            return 0;
        }
        if let Some((_, i)) = self.last_shape.as_ref().filter(|(s, _)| s.as_str() == shape_id) {
            return *i;
        }
        let key = smol_str::SmolStr::from(shape_id);
        let idx = match self.intern_map.get(&key) {
            Some(&i) => i,
            None => {
                self.intern.ids.push(key.clone());
                let i = (self.intern.ids.len() - 1) as u32;
                self.intern_map.insert(key.clone(), i);
                i
            }
        };
        self.last_shape = Some((key, idx));
        idx
    }

    /// Records `seq` of the row about to be stored; false when the shape already used it.
    #[inline]
    fn insert_seq(&mut self, shape_idx: u32, seq: u32) -> bool {
        if self.seq_seen.len() <= shape_idx as usize {
            self.seq_seen.resize_with(shape_idx as usize + 1, SeqSeen::default);
        }
        self.seq_seen[shape_idx as usize].insert(seq, self.records.len() as u32, &self.records)
    }

    /// Stores a row on which no check has anything to report, straight from its bytes, and
    /// returns true. Returns false, with no result changed, to leave the row to the row handler.
    #[inline]
    fn store_plain(
        &mut self,
        buf: &[u8],
        row: &PlainLine,
        cols: &Cols,
        columns: usize,
        line: u64,
        dq016: &mut crate::k1_parse::Dq016Acc,
    ) -> bool {
        self.try_store_plain(buf, row, cols, columns, line, dq016).is_some()
    }

    #[inline]
    fn try_store_plain(
        &mut self,
        buf: &[u8],
        row: &PlainLine,
        cols: &Cols,
        columns: usize,
        line: u64,
        dq016: &mut crate::k1_parse::Dq016Acc,
    ) -> Option<()> {
        let get = |col| row.value(buf, col).trim_ascii();
        // The id keeps its spaces, as in the row handler.
        let shape_id = row.value(buf, cols.shape_id);
        // Digits only, so the row is not a repeated header either (ARC_034).
        let sequence = get(cols.shape_pt_sequence);
        if get(cols.shape_id).is_empty() || sequence.is_empty() || sequence.len() > 9 {
            return None;
        }
        let mut seq = 0u32;
        for &b in sequence {
            if !b.is_ascii_digit() {
                return None;
            }
            seq = seq * 10 + u32::from(b - b'0');
        }
        let lat = signed_decimal(get(cols.shape_pt_lat)).filter(|v| (-90.0..=90.0).contains(v))?;
        let lon = signed_decimal(get(cols.shape_pt_lon)).filter(|v| (-180.0..=180.0).contains(v))?;
        let dist = match get(cols.shape_dist_traveled) {
            b"" => None,
            raw => Some(plain_decimal(raw)?),
        };
        let known = match &self.last_shape {
            Some((id, i)) if id.as_bytes() == shape_id => Some(*i),
            // A plain row is ASCII, so this conversion does not fail.
            _ => self.intern_map.get(std::str::from_utf8(shape_id).ok()?).copied(),
        };
        // SHP_008
        if known.and_then(|i| self.seq_seen.get(i as usize)).is_some_and(|seen| seen.has(seq)) {
            return None;
        }
        // DQ_016
        if row.padded {
            let padded = |&i: &usize| {
                let value = row.value(buf, Some(i));
                value.first() == Some(&b' ') || value.last() == Some(&b' ')
            };
            if !dq016.count_known(line, (0..columns).filter(padded)) {
                return None;
            }
        }
        let shape_idx = match known {
            Some(i) if self.last_shape.as_ref().is_some_and(|(_, last)| *last == i) => i,
            _ => self.shape_idx(std::str::from_utf8(shape_id).ok()?),
        };
        self.insert_seq(shape_idx, seq);
        self.total_rows += 1;
        self.records.push(ShapePointRecord::new(shape_idx, Some(lat), Some(lon), Some(seq), dist, line as u32));
        Some(())
    }
}

/// `plain_decimal` with an optional minus sign.
#[inline]
fn signed_decimal(raw: &[u8]) -> Option<f64> {
    match raw.strip_prefix(b"-") {
        Some(rest) => plain_decimal(rest).map(|v| -v),
        None => plain_decimal(raw),
    }
}

struct Cols {
    shape_id: Option<usize>,
    shape_pt_lat: Option<usize>,
    shape_pt_lon: Option<usize>,
    shape_pt_sequence: Option<usize>,
    shape_dist_traveled: Option<usize>,
}

impl Cols {
    fn from_headers(headers: &[String]) -> Self {
        let pos = |name: &str| headers.iter().position(|h| h == name);
        Self {
            shape_id: pos("shape_id"),
            shape_pt_lat: pos("shape_pt_lat"),
            shape_pt_lon: pos("shape_pt_lon"),
            shape_pt_sequence: pos("shape_pt_sequence"),
            shape_dist_traveled: pos("shape_dist_traveled"),
        }
    }
}

pub fn validate_shapes(
    file: &RawFile,
    zip_bytes: Option<crate::gtfszip::ZipInput<'_>>,
) -> (
    ShapeRows,
    ShapeInternTable,
    Vec<gtfs_core::Notice>,
) {
    validate_shapes_with_limits(file, zip_bytes, None, None)
}

pub fn validate_shapes_with_limits(
    file: &RawFile,
    mut zip_bytes: Option<crate::gtfszip::ZipInput<'_>>,
    max_data_rows: Option<usize>,
    mut stream_budget: Option<&mut super::stop_times::StreamBudget>,
) -> (
    ShapeRows,
    ShapeInternTable,
    Vec<gtfs_core::Notice>,
) {
        // #15 W3: shapes.txt is streamed in K1 (RawFile.rows is empty, body in raw_text). Here
        // it is parsed as a stream; K1's per-row generic notices (ARC_012/018/021, DQ_016)
        // were moved into this pass (stop_times pattern — same line/severity/rule behavior).
        // The old rows path is retained as a test/legacy fallback.
    let mut notices = Vec::new();
    // #15: pre-size the records Vec — the temporary 2× peak from doubling reallocations
    // reached ~500 MB in shape-heavy feeds (exposed after K1 began streaming).
    //
    // The old estimate assumed a FIXED "row ~30 bytes". In Entur (mdb-1078) the real average
    // was 67.9 bytes — due to long NeTEx shape_ids — and the estimate inflated by 2.26×:
    // 92.7M slots were allocated, 40.9M used, and ~2.7 GB remained untouched.
    // Increasing the divisor is NOT a solution: feeds with short shape_ids would then be
    // underestimated, triggering Vec doubling and keeping old+new buffers alive during copying.
    // Instead, measure the REAL average from the first SAMPLE_ROWS rows and derive capacity
    // once from it; adapt to the feed. CAPACITY only — element values/order are unaffected.
    const SAMPLE_ROWS: usize = 4096;
    let stream_bytes: Option<usize> = zip_bytes
        // ZIP central-directory sizes are untrusted; disable metadata-based
        // preallocation for the streamed path.
        .map(|_| 0)
        .or_else(|| file.raw_text.as_ref().map(|t| t.len()));
    let mut sampled_bytes: usize = 0;
    let mut capacity_set = false;
    // Stream path: reserve once after sampling completes. rows fallback: the count is already exact.
    let mut records = ShapeRows::default();
    if stream_bytes.is_none() {
        records.reserve_exact(file.rows.len());
    }
    // On wasm, size the stream path from the entry's real line count (see PRECOUNT_ZIP_ROWS):
    // the sampling estimate below has no byte total to work from on the ZIP path.
    if let (true, Some(zb)) = (super::stop_times::PRECOUNT_ZIP_ROWS, zip_bytes) {
        let limit = stream_budget
            .as_ref()
            .map(|budget| budget.limit())
            .unwrap_or(super::stop_times::stream_byte_limit(max_data_rows));
        let name = file.zip_entry_name.as_deref().unwrap_or(&file.name);
        match (super::stop_times::count_zip_entry_lines(zb, name, limit), stream_budget.as_mut()) {
            (Ok(lines), _) => {
                let est = max_data_rows.map_or(lines, |m| lines.min(m.saturating_add(1)));
                records.reserve_exact(est);
                capacity_set = true;
            }
            // Damaged: do not read its points (see `validate_stop_times_with_limits_and_trip_stop_set`).
            (Err(Some(damage)), Some(budget)) => {
                budget.mark_unread(&file.name, Some(&damage));
                zip_bytes = None;
            }
            _ => {}
        }
    }
    let mut counter = 0u32;
    // ARC_033: readers observe the violation; this loop adds the line number (see trips.rs).
    let mut rfc_acc = crate::k1_parse::Rfc4180Acc::default();
    let mut scan = super::stop_times::CsvScanState::default();
    let mut zip_unclosed = false;

    let cols = Cols::from_headers(&file.headers);
    let mut arc021_fired = false;
    let mut arc030_fired = false;
    let mut points = Points { records, ..Default::default() };
    let mut stream_truncated = false;
    let mut dq016 = crate::k1_parse::Dq016Acc::default();
    let mut arc037 = crate::k1_parse::Arc037Acc::default();
    let mut arc032 = crate::k1_parse::Arc032Acc::default();

    {
        // Row processor — called by both the stream (raw_text) and rows fallback paths.
        let mut process = |st: &mut Points, dq016: &mut crate::k1_parse::Dq016Acc, row: &[Cow<'_, str>], line: u64| {
            // ── Moved generic file/row-level notices (from K1) ──
            // ARC_012: inconsistent column count
            if let Some((msg, tip, observed, is_info, cause)) =
                crate::k1_parse::arc012_check(&file.name, line, row, &file.headers)
            {
                let mut n = make_k2_notice(
                    &mut counter,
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
                notices.push(n);
            }

            // ARC_034: repeated header → notice + DO NOT RECORD (#181, K1 streams this file).
            if crate::k1_parse::arc034_is_header_repeat(row, &file.headers) {
                notices.push(make_k2_notice(
                    &mut counter, "ARC_034", EntityType::File, Some(file.name.clone()),
                    None, &file.name, Some(line), None, None, None,
                    format!("'{}' line {line} repeats the header row — it is read as data.", file.name),
                    "Remove the repeated header row in the middle of the file; it usually comes from two files being concatenated.",
                ));
                return;
            }

            // ARC_018: completely empty row → notice + DO NOT RECORD
            if row.iter().all(|v| v.trim().is_empty()) {
                notices.push(make_k2_notice(
                    &mut counter,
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
            st.total_rows += 1;

            // Capacity sampling (stream path only): derive the average from the first SAMPLE_ROWS
            // rows' actual lengths and reserve the remaining capacity ONCE. This avoids both
            // fixed-assumption inflation and doubling's temporary 2× peak.
            // Leave 5% headroom so a slightly low estimate does not trigger realloc.
            if !capacity_set {
                if let Some(total) = stream_bytes {
                    // field lengths + separators/line ending ≈ raw row bytes
                    sampled_bytes += row.iter().map(|v| v.len()).sum::<usize>() + row.len();
                    if st.total_rows >= SAMPLE_ROWS {
                        let avg = (sampled_bytes / st.total_rows).max(1);
                        let est = (total / avg).saturating_mul(105) / 100;
                        st.records.reserve(est.saturating_sub(st.records.len()));
                        capacity_set = true;
                    }
                }
            }

            // ARC_021: non-printable/problematic character — once per file
            if !arc021_fired {
                if let Some(cp) = crate::k1_parse::arc021_bad_char(row.iter().map(|v| v.as_ref())) {
                    arc021_fired = true;
                    let mut arc021 = make_k2_notice(
                        &mut counter,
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
                    notices.push(arc021);
                }
            }

            // ARC_030: tab/newline in a field value — once per file
            if !arc030_fired {
                if let Some(cp) =
                    crate::k1_parse::arc030_bad_whitespace(row.iter().map(|v| v.as_ref()))
                {
                    arc030_fired = true;
                    let mut arc030 = make_k2_notice(
                        &mut counter,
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
                    notices.push(arc030);
                }
            }

            // DQ_016: leading/trailing whitespace in values
            // DQ_016: file-level accumulation; ONE summary after the emit loop (burst prevention).
            dq016.observe(line, row.iter().map(|v| v.as_ref()), &file.headers);
            arc037.observe(line, row.iter().map(|v| v.as_ref()), &file.headers);
            arc032.observe(line, row.iter().map(|v| v.as_ref()), &file.headers);

            // ── Shape-specific rules ──
            let shape_id = get_col_raw(row, cols.shape_id);
            let shape_idx = st.shape_idx(shape_id);
            // entity_id is needed only when producing a notice; it used to be cloned on EVERY row.
            let entity_id = || (!shape_id.is_empty()).then(|| shape_id.to_string());

            // SHP_001: shape_id required (if the column is absent, ARC_025 takes over → skip);
            // a whitespace-only value is empty too (MobilityData: missing_required_field).
            if shape_id.trim().is_empty() && file.headers.iter().any(|h| h == "shape_id") {
                notices.push(make_k2_notice(
                    &mut counter,
                    "SHP_001",
                    EntityType::Shape,
                    None,
                    None,
                    &file.name,
                    Some(line),
                    Some("shape_id"),
                    Some(String::new()),
                    None,
                    "shape_id is required.".to_string(),
                    "Fill in the shape_id field.",
                ));
            }

            // SHP_004: shape_pt_sequence required
            let seq_raw = get_col(row, cols.shape_pt_sequence);
            let shape_pt_sequence = match parse_u32_col(seq_raw) {
                Ok(v) => {
                    if v.is_none() && file.headers.iter().any(|h| h == "shape_pt_sequence") {
                        notices.push(make_k2_notice(
                            &mut counter,
                            "SHP_004",
                            EntityType::Shape,
                            entity_id(),
                            None,
                            &file.name,
                            Some(line),
                            Some("shape_pt_sequence"),
                            Some(String::new()),
                            None,
                            "shape_pt_sequence is required.".to_string(),
                            "Enter shape_pt_sequence as a non-negative integer.",
                        ));
                    }
                    v
                }
                Err(_) => {
                    notices.push(make_k2_notice(
                        &mut counter,
                        "SHP_004",
                        EntityType::Shape,
                        entity_id(),
                        None,
                        &file.name,
                        Some(line),
                        Some("shape_pt_sequence"),
                        Some(seq_raw.to_string()),
                        None,
                        super::common::K2Message::parse_failure(format!("shape_pt_sequence '{seq_raw}' is invalid.")),
                        "Enter shape_pt_sequence as a non-negative integer.",
                    ));
                    None
                }
            };

            // SHP_008: repeated shape_pt_sequence. Rows without a shape_id are not one shape; SHP_001
            // reports them.
            if let Some(seq) = shape_pt_sequence.filter(|_| !shape_id.is_empty()) {
                // Every row that gets here is stored below.
                if !st.insert_seq(shape_idx, seq) {
                    notices.push(make_k2_notice(
                        &mut counter,
                        "SHP_008",
                        EntityType::Shape,
                        entity_id(),
                        None,
                        &file.name,
                        Some(line),
                        Some("shape_pt_sequence"),
                        Some(seq.to_string()),
                        None,
                        format!("shape_pt_sequence {seq} is repeated for shape_id '{shape_id}'."),
                        "Assign a unique shape_pt_sequence to each shape point.",
                    ));
                }
            }

            // SHP_002: shape_pt_lat required, in range [-90, 90]
            let lat_raw = get_col(row, cols.shape_pt_lat);
            let shape_pt_lat = match parse_f64_col(lat_raw) {
                Ok(None) => {
                    if file.headers.iter().any(|h| h == "shape_pt_lat") {
                        notices.push(make_k2_notice(
                            &mut counter,
                            "SHP_002",
                            EntityType::Shape,
                            entity_id(),
                            None,
                            &file.name,
                            Some(line),
                            Some("shape_pt_lat"),
                            Some(String::new()),
                            Some("[-90, 90]".to_string()),
                            "shape_pt_lat is required.".to_string(),
                            "Fill in shape_pt_lat with a decimal latitude.",
                        ));
                    }
                    None
                }
                Ok(Some(lat)) => {
                    if !(-90.0..=90.0).contains(&lat) {
                        notices.push(make_k2_notice(
                            &mut counter,
                            "SHP_002",
                            EntityType::Shape,
                            entity_id(),
                            None,
                            &file.name,
                            Some(line),
                            Some("shape_pt_lat"),
                            Some(lat.to_string()),
                            Some("[-90, 90]".to_string()),
                            format!("shape_pt_lat {lat} is outside the range [-90, 90]."),
                            "Enter a value between -90 and 90 for shape_pt_lat.",
                        ));
                    }
                    Some(lat)
                }
                Err(_) => {
                    notices.push(make_k2_notice(
                        &mut counter,
                        "SHP_002",
                        EntityType::Shape,
                        entity_id(),
                        None,
                        &file.name,
                        Some(line),
                        Some("shape_pt_lat"),
                        Some(lat_raw.to_string()),
                        Some("[-90, 90]".to_string()),
                        super::common::K2Message::parse_failure(format!("shape_pt_lat '{lat_raw}' is invalid.")),
                        "Fill in shape_pt_lat with a decimal latitude.",
                    ));
                    None
                }
            };

            // SHP_003: shape_pt_lon required, in range [-180, 180]
            let lon_raw = get_col(row, cols.shape_pt_lon);
            let shape_pt_lon = match parse_f64_col(lon_raw) {
                Ok(None) => {
                    if file.headers.iter().any(|h| h == "shape_pt_lon") {
                        notices.push(make_k2_notice(
                            &mut counter,
                            "SHP_003",
                            EntityType::Shape,
                            entity_id(),
                            None,
                            &file.name,
                            Some(line),
                            Some("shape_pt_lon"),
                            Some(String::new()),
                            Some("[-180, 180]".to_string()),
                            "shape_pt_lon is required.".to_string(),
                            "Fill in shape_pt_lon with a decimal longitude.",
                        ));
                    }
                    None
                }
                Ok(Some(lon)) => {
                    if !(-180.0..=180.0).contains(&lon) {
                        notices.push(make_k2_notice(
                            &mut counter,
                            "SHP_003",
                            EntityType::Shape,
                            entity_id(),
                            None,
                            &file.name,
                            Some(line),
                            Some("shape_pt_lon"),
                            Some(lon.to_string()),
                            Some("[-180, 180]".to_string()),
                            format!("shape_pt_lon {lon} is outside the range [-180, 180]."),
                            "Enter a value between -180 and 180 for shape_pt_lon.",
                        ));
                    }
                    Some(lon)
                }
                Err(_) => {
                    notices.push(make_k2_notice(
                        &mut counter,
                        "SHP_003",
                        EntityType::Shape,
                        entity_id(),
                        None,
                        &file.name,
                        Some(line),
                        Some("shape_pt_lon"),
                        Some(lon_raw.to_string()),
                        Some("[-180, 180]".to_string()),
                        super::common::K2Message::parse_failure(format!("shape_pt_lon '{lon_raw}' is invalid.")),
                        "Fill in shape_pt_lon with a decimal longitude.",
                    ));
                    None
                }
            };

            // shape_dist_traveled: optional, non-negative (SHP_021)
            let sdt_raw = get_col(row, cols.shape_dist_traveled);
            let shape_dist_traveled = match parse_f64_col(sdt_raw) {
                Ok(v) => {
                    if let Some(d) = v {
                        if d < 0.0 {
                            notices.push(make_k2_notice(
                                &mut counter, "SHP_021", EntityType::Shape, entity_id(),
                                None, &file.name, Some(line), Some("shape_dist_traveled"),
                                Some(d.to_string()), Some(">= 0".to_string()),
                                "shape_dist_traveled cannot be negative.".to_string(),
                                "Set shape_dist_traveled to zero or a positive value.",
                            ));
                        }
                    }
                    v
                }
                Err(()) => {
                    // A NON-NUMERIC value used to be silently dropped: an out-of-range number produced
                    // SHP_021, while "abc" produced no finding. Two branches of the same fact → one rule
                    // (the PTH_027 precedent).
                    notices.push(make_k2_notice(
                        &mut counter,
                        "SHP_021",
                        EntityType::Shape,
                        entity_id(),
                        None,
                        &file.name,
                        Some(line),
                        Some("shape_dist_traveled"),
                        Some(sdt_raw.to_string()),
                        Some(">= 0".to_string()),
                        super::common::K2Message::parse_failure(format!("shape_dist_traveled '{}' cannot be read as a number.", sdt_raw)),
                        "Set shape_dist_traveled to zero or a positive value.",
                    ));
                    None
                }
            };

            // SHP_005 (shape_dist_traveled monotonicity) moved to K5: it is checked on points
            // ordered by shape_pt_sequence, NOT file row order. For valid feeds where file order
            // differs from sequence, the old file-order check produced false "decrease" findings.

            st.records.push(ShapePointRecord::new(
                shape_idx,
                shape_pt_lat,
                shape_pt_lon,
                shape_pt_sequence,
                shape_dist_traveled,
                line as u32,
            ));
        };

        // ── Driver: zip_bytes → ZIP stream; raw_text → string stream; rows → fallback ──
        // ZIP path follows the #15/#38 pattern: the body is NOT loaded into memory in K1 and
        // is read row by row here. shapes.txt alone can be multiple GB in some feeds
        // (mdb-1078: 2.65 GB); retaining it as raw_text in K1 doubled peak memory.
        if let Some(zb) = zip_bytes {
            match crate::gtfszip::open(zb) {
                Err(_) => {}
                Ok(mut archive) => {
                    if let Ok(entry) =
                        archive.by_name(file.zip_entry_name.as_deref().unwrap_or(&file.name))
                    {
                        let stream_limit = stream_budget
                            .as_ref()
                            .map(|budget| budget.limit())
                            .unwrap_or(super::stop_times::stream_byte_limit(max_data_rows));
                        let compressed_size = entry.compressed_size();
                        let mut guard_total = 0u64;
                        let guarded =
                            super::stop_times::guard_entry(entry, compressed_size, &mut guard_total);
                        // Native: inflate on a background thread while this one parses (mdb-2939:
                        // inflate was 29% of K2::shapes). Same reads, same bytes; see prefetch.rs.
                        let mut drive = |src: &mut dyn std::io::Read| {
                        let mut rdr = ZipCsvReader::with_limits(src, stream_limit, max_data_rows);
                        let mut fields: Vec<Vec<u8>> = Vec::with_capacity(8);
                        let mut header_skipped = false;
                        let columns = file.headers.len();
                        let (mut taken, mut refused) = (0usize, 0usize);
                        loop {
                            // Plain rows first, unless most turn out not to be.
                            if header_skipped && (refused < 64 || refused < taken / 8) {
                                if let Some(row) = rdr.plain_line::<true>(columns) {
                                    let line = rdr.lines_read + 1;
                                    if points.store_plain(&rdr.buf, &row, &cols, columns, line, &mut dq016) {
                                        rdr.take_plain_line(&row);
                                        taken += 1;
                                        continue;
                                    }
                                }
                                refused += 1;
                            }
                            if !rdr.next_record(&mut fields) {
                                break;
                            }
                            if fields.len() == 1 && fields[0].is_empty() {
                                continue;
                            }
                            if !header_skipped {
                                header_skipped = true;
                                continue;
                            }
                            let line = rdr.line();
                            let row: Vec<Cow<'_, str>> = fields
                                .iter()
                                .map(|f| match std::str::from_utf8(f) {
                                    Ok(x) => Cow::Borrowed(x),
                                    Err(_) => Cow::Owned(String::from_utf8_lossy(f).into_owned()),
                                })
                                .collect();
                            zip_unclosed |= rdr.unclosed;
                            if let Some((k, ex, col)) = rdr.rfc.take() {
                                rfc_acc.observe(line, k, &ex, col);
                                rfc_acc.attach_row(line, &row, &file.headers, &file.name);
                            }
                            process(&mut points, &mut dq016, &row, line);
                        }
                        if let Some(budget) = stream_budget.as_mut() {
                            if rdr.incomplete() {
                                budget.mark_unread(&file.name, rdr.damage());
                            }
                            if let Some(record) = rdr.first_invalid_utf8() {
                                budget.mark_invalid_utf8(&file.name, record);
                            }
                            budget.consume(rdr.bytes_read());
                        }
                        stream_truncated |= rdr.truncated();
                        };
                        #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
                        crate::prefetch::with_prefetch(guarded, Some(stream_limit), |src| drive(src));
                        #[cfg(not(all(feature = "parallel", not(target_family = "wasm"))))]
                        {
                            let mut guarded = guarded;
                            drive(&mut guarded);
                        }
                    }
                }
            }
        } else if let Some(text) = &file.raw_text {
            let mut pos = 0usize;
            let mut buf: Vec<Cow<'_, str>> = Vec::with_capacity(8);
            let mut header_skipped = false;
            while next_csv_record(text, &mut pos, &mut buf, &mut scan) {
                if buf.len() == 1 && buf[0].is_empty() {
                    continue;
                }
                if !header_skipped {
                    header_skipped = true;
                    continue;
                }
                if let Some((k, ex, col)) = scan.rfc.take() {
                    rfc_acc.observe(scan.line, k, &ex, col);
                    rfc_acc.attach_row(scan.line, &buf, &file.headers, &file.name);
                }
                process(&mut points, &mut dq016, &buf, scan.line);
            }
        } else {
            // Fallback (test/legacy): use pre-parsed rows.
            for (row_idx, row) in file.rows.iter().enumerate() {
                let cow_row: Vec<Cow<'_, str>> =
                    row.iter().map(|s| Cow::Borrowed(s.as_str())).collect();
                process(&mut points, &mut dq016, &cow_row, file.line_of(row_idx));
            }
        }
    }

    let Points { mut records, intern, mut total_rows, .. } = points;
    if stream_truncated {
        if let Some(max) = max_data_rows {
            total_rows = total_rows.max(max.saturating_add(1));
        }
    }

    // ARC_013: unclosed quote in the stream body (issue #84) — one notice per FILE.
    if scan.unclosed || zip_unclosed {
        notices.push(super::common::arc013_unclosed_stream(
            &file.name,
            &mut counter,
        ));
    }

    // ARC_033: ONE summary per FILE.
    if let Some(n) = super::common::arc033_summary(&rfc_acc, &file.name, &file.headers, &mut counter) {
        notices.push(n);
    }

    // ⚠️ ARC_022 (row-count limit) is NOT HERE: issue #75 consolidated it into the single
    // pass in `k2/mod.rs`. Duplicate validation had silently left coverage incomplete —
    // `trips.txt` and `calendar_dates.txt` had no duplicate checks.

    // ARC_009: header exists but there is no data row (moved from K1 in stream_mode). shapes
    // is OPTIONAL → Info.
    // 🔴 This branch was DEAD CODE until 2026-08-31: because `shapes.txt` was in the
    // `is_zip_stream` list, K1 always left `raw_text` as None; K1's own empty-file check
    // also required `!stream_mode` and never inspected shapes. As a result, a header-only
    // `shapes.txt` produced no finding. The condition was aligned with `stop_times.rs`.
    let unread = stream_budget.as_ref().is_some_and(|b| b.is_incomplete(&file.name));
    if (file.raw_text.is_some() || zip_bytes.is_some()) && total_rows == 0 && !unread {
        let mut n = make_k2_notice(
            &mut counter,
            "ARC_009",
            EntityType::File,
            Some(file.name.clone()),
            None,
            &file.name,
            None,
            None,
            None,
            None,
            format!(
                "'{}' has a header row but no data rows.",
                file.name
            ),
            "Add at least one data row to the file (or remove the file if it is not needed).",
        );
        n.severity = Severity::Bilgi;
        notices.push(n);
    }

    // DQ_016: ONE summary per FILE (not per row — burst prevention).
    if let Some((observed, msg, cols)) = dq016.summary(&file.name) {
        let mut n = make_k2_notice(
            &mut counter,
            "DQ_016",
            EntityType::File,
            Some(file.name.clone()),
            None,
            &file.name,
            dq016.first_line,
            Some(cols.as_str()),
            Some(observed),
            None,
            msg,
            crate::k1_parse::DQ016_REMEDIATION,
        );
        n.details = dq016.evidence_details().map(Into::into);
        notices.push(n);
    }

    // ARC_032: HTML marker — ONE summary per FILE (same as K1). It did not run for streamed
    // files until 2026-10-13 (trip_headsign/stop_headsign were not checked).
    if let Some((observed, msg, cols)) = arc032.summary(&file.name) {
        let mut summary = make_k2_notice(
            &mut counter,
            "ARC_032",
            EntityType::File,
            Some(file.name.clone()),
            None,
            &file.name,
            arc032.first_line,
            Some(cols.as_str()),
            Some(observed),
            None,
            msg,
            crate::k1_parse::ARC032_REMEDIATION,
        );
        summary.details = Some(arc032.details());
        notices.push(summary);
    }

    // ARC_037: non-ASCII character in an ID field — ONE summary per FILE (same as K1).
    if let Some((observed, msg, cols)) = arc037.summary(&file.name) {
        let mut summary = make_k2_notice(
            &mut counter,
            "ARC_037",
            EntityType::File,
            Some(file.name.clone()),
            None,
            &file.name,
            arc037.first_line,
            Some(cols.as_str()),
            Some(observed),
            None,
            msg,
            crate::k1_parse::ARC037_REMEDIATION,
        );
        summary.details = Some(arc037.details());
        notices.push(summary);
    }

    // The point list grows by doubling when its size cannot be estimated (ZIP sizes are not
    // trusted), so up to half of it can be empty and stays allocated until the end of the
    // run: mdb-2014 held 67.1M slots for 40.2M points (1.07 GB). Return the slack now. The
    // shrink may briefly need old + new buffers, but this is far below the K6 peak.
    if records.capacity() - records.len() > records.len() / 8 {
        records.shrink_to_fit();
    }

    (records, intern, notices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k1_parse::RawFile;

    fn make_file(headers: Vec<&str>, rows: Vec<Vec<&str>>) -> RawFile {
        RawFile {
            name: "shapes.txt".to_string(),
            headers: headers.into_iter().map(str::to_string).collect(),
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(smol_str::SmolStr::from).collect())
                .collect(),
            bytes: 0,
            raw_text: None,
            zip_entry_name: None,
            skipped: Default::default(),
        }
    }

    #[test]
    fn seq_seen_agrees_with_a_plain_set_for_any_row_order() {
        // Interleaved shapes, increasing runs, drops, repeats and u32::MAX (stored as "missing").
        let mut x: u32 = 12345;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for round in 0..300 {
            let mut rows = ShapeRows::default();
            let mut seen: Vec<SeqSeen> = (0..4).map(|_| SeqSeen::default()).collect();
            let mut plain: Vec<HashSet<u32>> = vec![HashSet::new(); 4];
            let mut last = [0u32; 4];
            for pos in 0..60u32 {
                let sh = if round % 2 == 0 { (pos / 15) as usize } else { (next() % 4) as usize };
                let seq = match next() % 12 {
                    0 => last[sh],
                    1 => next() % 20,
                    2 if round % 5 == 0 => u32::MAX,
                    _ => last[sh].saturating_add(1 + next() % 3),
                };
                last[sh] = seq;
                assert_eq!(seen[sh].insert(seq, pos, &rows), plain[sh].insert(seq), "round {round} row {pos}");
                rows.push(ShapePointRecord::new(sh as u32, None, None, Some(seq), None, pos));
            }
        }
    }

    #[test]
    fn the_distance_column_exists_only_when_a_value_does() {
        let pt = |seq: u32, dist: Option<f64>| ShapePointRecord::new(1, Some(41.0), Some(29.0), Some(seq), dist, seq + 1);
        let rows: ShapeRows = vec![pt(1, None), pt(2, None)].into();
        assert_eq!((rows.len(), rows.dists.len()), (2, 0));
        assert_eq!((rows.dist(0), rows.dist(9)), (None, None));
        // The first value arrives late and a later row is empty again: positions must not shift.
        let mut rows: ShapeRows = vec![pt(1, None), pt(2, None), pt(3, Some(7.5)), pt(4, None), pt(5, Some(0.0))].into();
        let d: Vec<Option<f64>> = rows.iter_with_dist().map(|(_, d)| d).collect();
        assert_eq!(d, [None, None, Some(7.5), None, Some(0.0)]);
        rows.truncate(3);
        assert_eq!((rows.len(), rows.dist(2), rows.dist(3)), (3, Some(7.5), None));
        assert_eq!(rows[2].shape_pt_sequence(), Some(3));
        assert_eq!(rows[2].shape_pt_lat(), Some(41.0));
    }

    #[test]
    fn valid_shape_point_produces_no_notices() {
        let file = make_file(
            vec![
                "shape_id",
                "shape_pt_lat",
                "shape_pt_lon",
                "shape_pt_sequence",
            ],
            vec![vec!["SHP1", "41.0", "29.0", "1"]],
        );
        let (records, _interns, notices) = validate_shapes(&file, None);
        assert_eq!(records.len(), 1);
        assert!(
            notices.is_empty(),
            "Geçerli shape noktası notice üretmemeli: {:?}",
            notices
        );
    }

    #[test]
    fn lat_out_of_range_produces_shp_002() {
        let file = make_file(
            vec![
                "shape_id",
                "shape_pt_lat",
                "shape_pt_lon",
                "shape_pt_sequence",
            ],
            vec![vec!["SHP1", "999.0", "29.0", "1"]],
        );
        let (_, _interns, notices) = validate_shapes(&file, None);
        assert!(notices.iter().any(|n| n.rule_id == "SHP_002"));
    }

    #[test]
    fn lon_out_of_range_produces_shp_003() {
        let file = make_file(
            vec![
                "shape_id",
                "shape_pt_lat",
                "shape_pt_lon",
                "shape_pt_sequence",
            ],
            vec![vec!["SHP1", "41.0", "999.0", "1"]],
        );
        let (_, _interns, notices) = validate_shapes(&file, None);
        assert!(notices.iter().any(|n| n.rule_id == "SHP_003"));
    }

    #[test]
    fn missing_sequence_produces_shp_004() {
        let file = make_file(
            vec![
                "shape_id",
                "shape_pt_lat",
                "shape_pt_lon",
                "shape_pt_sequence",
            ],
            vec![vec!["SHP1", "41.0", "29.0", ""]],
        );
        let (_, _interns, notices) = validate_shapes(&file, None);
        assert!(notices.iter().any(|n| n.rule_id == "SHP_004"));
    }

    #[test]
    fn rows_without_a_shape_id_are_not_one_shape() {
        let file = make_file(
            vec!["shape_id", "shape_pt_lat", "shape_pt_lon", "shape_pt_sequence"],
            vec![
                vec!["", "41.0", "29.0", "1"],
                vec!["", "41.1", "29.1", "1"],
                vec!["S1", "41.0", "29.0", "1"],
                vec!["S1", "41.1", "29.1", "1"],
            ],
        );
        let (_, _, notices) = validate_shapes(&file, None);
        let lines = |rule: &str| -> Vec<Option<u64>> {
            notices.iter().filter(|n| n.rule_id == rule).map(|n| n.line).collect()
        };
        assert_eq!(lines("SHP_001"), [Some(2), Some(3)]);
        assert_eq!(lines("SHP_008"), [Some(5)]);
    }

    #[test]
    fn streaming_raw_text_matches_rows_path() {
        // #15 W3: in production, shapes is streamed through raw_text. For the same data,
        // the raw_text and rows fallback paths must produce exactly the same records/lines/notices.
        let headers = vec![
            "shape_id",
            "shape_pt_lat",
            "shape_pt_lon",
            "shape_pt_sequence",
        ];
        let rows = vec![
            vec!["S1", "41.0", "29.0", "1"],
            vec!["S1", "999.0", "29.0", "2"], // SHP_002 (latitude out of range)
            vec!["S1", "41.0", "29.0", "2"],  // SHP_008 (duplicate sequence)
        ];

        // rows fallback path
        let (rec_a, _interns, not_a) =
            validate_shapes(&make_file(headers.clone(), rows.clone()), None);

        // raw_text streaming path (the form produced by K1 stream_mode)
        let mut text = headers.join(",");
        text.push('\n');
        for r in &rows {
            text.push_str(&r.join(","));
            text.push('\n');
        }
        let file_stream = RawFile {
            name: "shapes.txt".to_string(),
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: Vec::new(),
            bytes: 0,
            raw_text: Some(text),
            zip_entry_name: None,
            skipped: Default::default(),
        };
        let (rec_b, _interns, not_b) = validate_shapes(&file_stream, None);

        assert_eq!(rec_a.len(), rec_b.len(), "record count must match on both paths");
        let lines_a: Vec<u64> = rec_a.iter().map(|r| r.line_u64()).collect();
        let lines_b: Vec<u64> = rec_b.iter().map(|r| r.line_u64()).collect();
        assert_eq!(lines_a, lines_b, "line numbers must match on both paths (2,3,4)");
        let mut rules_a: Vec<&str> = not_a.iter().map(|n| n.rule_id.as_str()).collect();
        let mut rules_b: Vec<&str> = not_b.iter().map(|n| n.rule_id.as_str()).collect();
        rules_a.sort();
        rules_b.sort();
        assert_eq!(rules_a, rules_b, "both paths must produce the same notice set");
        assert!(rules_b.contains(&"SHP_002") && rules_b.contains(&"SHP_008"));
    }

    /// Capacity estimation must follow the feed's REAL row length.
    /// Regression: the fixed "row ~30 bytes" assumption over-allocated 2.26× in Entur
    /// (long NeTEx shape_ids, real average 67.9 B) and held ~2.7 GB unused.
    fn stream_file(text: String) -> RawFile {
        RawFile {
            name: "shapes.txt".to_string(),
            headers: vec![
                "shape_id",
                "shape_pt_lat",
                "shape_pt_lon",
                "shape_pt_sequence",
            ]
            .into_iter()
            .map(str::to_string)
            .collect(),
            rows: Vec::new(),
            bytes: text.len() as u32,
            raw_text: Some(text),
            zip_entry_name: None,
            skipped: Default::default(),
        }
    }

    #[test]
    fn zip_streamed_points_do_not_keep_doubling_slack() {
        // Sizes in a ZIP are not trusted, so a streamed shapes.txt grows the point list by
        // doubling; the slack must be returned before the records leave K2 (mdb-2014: 67.1M
        // slots for 40.2M points, 1.07 GB).
        use std::io::Write;
        let n = 3_000;
        let mut text = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n");
        for i in 0..n {
            text.push_str(&format!("S{},59.91,10.75,{}\n", i / 100, i % 100));
        }
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file("shapes.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(text.as_bytes()).unwrap();
        let zip_bytes = writer.finish().unwrap().into_inner();
        let mut file = stream_file(String::new());
        file.raw_text = None;
        file.zip_entry_name = Some("shapes.txt".to_string());
        let (records, _interns, _) = validate_shapes(&file, Some((&zip_bytes).into()));
        assert_eq!(records.len(), n);
        assert!(
            records.capacity() - records.len() <= records.len() / 8,
            "capacity {} for {} points",
            records.capacity(),
            records.len()
        );
    }

    /// Plain rows of a ZIP skip the row handler; the text path gives every row to it.
    #[test]
    fn plain_rows_leave_what_the_row_handler_would() {
        use std::io::Write;
        let mut x: u32 = 2_463_534_242;
        let mut next = |n: usize| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as usize % n
        };
        let odd_ids = ["", " ", "A ", " A", "\"A\"", "Ş1", "A<b>", "shape_id"];
        let odd_numbers = [
            "", " ", "-0", "-0.0", "+4", "--1", "4-1", "1e1", ".5", "5.", "90", "90.0001", "-90.01", "180", "181", "-181",
            "12.1234567890123456", "007", "x", "NaN", " 7", "7 ", "\"7\"",
        ];
        let odd_sequences = ["", " ", "-1", "+3", "1.0", "4294967295", "4294967296", "999999999", "1234567890", " 8", "x", "\"9\""];
        let ends = ["\n", "\n", "\n", "\r\n", "\r", "\n\n", ",\n"];
        let mut rules = std::collections::BTreeSet::new();
        for round in 0..120 {
            // Every tenth file has plain rows only.
            let clean = round % 10 == 9;
            let odd = if clean { usize::MAX } else { [40, 400, 12][round % 3] };
            let padded = round % 4 == 1;
            let mut text = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence,shape_dist_traveled\n");
            for i in 0..150 {
                let shape = if round % 5 == 0 { next(4) } else { i / 40 };
                let mut row = [
                    format!("S{shape}"),
                    format!("{}.{:05}", 40 + next(3), next(100_000)),
                    format!("-{}.{:06}", next(170), next(1_000_000)),
                    (if !clean && next(60) == 0 { next(40) } else { i }).to_string(),
                    if round % 2 == 0 { String::new() } else { format!("{i}.5") },
                ];
                if next(odd) == 0 {
                    row[0] = odd_ids[next(odd_ids.len())].to_string();
                }
                for field in [1, 2, 4] {
                    if next(odd) == 0 {
                        row[field] = odd_numbers[next(odd_numbers.len())].to_string();
                    }
                }
                if next(odd) == 0 {
                    row[3] = odd_sequences[next(odd_sequences.len())].to_string();
                }
                let separator = if padded { ", " } else { "," };
                text.push_str(&row.join(separator));
                text.push_str(if next(odd) == 0 { ends[next(ends.len())] } else { "\n" });
            }
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            writer.start_file("shapes.txt", zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(text.as_bytes()).unwrap();
            let zip_bytes = writer.finish().unwrap().into_inner();
            let mut file = stream_file(text);
            file.headers.push("shape_dist_traveled".to_string());
            let expected = validate_shapes(&file, None);
            file.raw_text = None;
            file.zip_entry_name = Some("shapes.txt".to_string());
            let found = validate_shapes(&file, Some((&zip_bytes).into()));
            assert_eq!(format!("{:?}", found.0), format!("{:?}", expected.0), "round {round}");
            assert_eq!(found.1.ids, expected.1.ids, "round {round}");
            assert_eq!(format!("{:?}", found.2), format!("{:?}", expected.2), "round {round}");
            rules.extend(found.2.into_iter().map(|n| n.rule_id));
        }
        for rule in ["SHP_001", "SHP_002", "SHP_003", "SHP_004", "SHP_008", "SHP_021", "DQ_016", "ARC_012", "ARC_032", "ARC_037"] {
            assert!(rules.contains(rule), "{rule} not reached: {rules:?}");
        }
    }

    #[test]
    fn zip_entry_line_count_is_exact_and_respects_the_byte_limit() {
        use std::io::Write;
        let zip_of = |text: &str| {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            writer
                .start_file("shapes.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(text.as_bytes()).unwrap();
            writer.finish().unwrap().into_inner()
        };
        let mut text = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n");
        for i in 0..2_500_000u32 {
            text.push_str(&format!("S{},59.91,10.75,{}\n", i / 100, i % 100));
        }
        let count = super::super::stop_times::count_zip_entry_lines;
        let zb = zip_of(&text);
        // Header + 2.5M rows, read across many 1 MiB buffers.
        assert_eq!(count((&zb).into(), "shapes.txt", usize::MAX), Ok(2_500_001));
        // A last line without a trailing newline still counts.
        assert_eq!(count((&zip_of("a\nb\nc")).into(), "shapes.txt", usize::MAX), Ok(3));
        // The count stops where the stream would (the limit is checked per buffer).
        let limited = count((&zb).into(), "shapes.txt", 1).unwrap();
        assert!(limited < 2_500_001 && limited > 0, "limited count {limited}");
        assert_eq!(count((&zb).into(), "missing.txt", usize::MAX), Err(None));
        // A wrong checksum is found at the end; the browser then reads no rows at all.
        let mut damaged = zip_of("a\nb\nc");
        let central = damaged.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
        damaged[central + 16] ^= 1;
        assert!(matches!(count((&damaged).into(), "shapes.txt", usize::MAX), Err(Some(_))));
    }

    #[test]
    fn capacity_tracks_real_row_length_for_long_shape_ids() {
        let n = 20_000;
        let mut text = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n");
        for i in 0..n {
            // ~70 bytes/row — more than twice the old fixed assumption (30 B)
            text.push_str(&format!(
                "RUT:JourneyPattern:{i:08}:long-netex-id,59.91,10.75,{i}\n"
            ));
        }
        let (records, _interns, _) = validate_shapes(&stream_file(text), None);
        assert_eq!(records.len(), n, "all rows must be read");
        assert!(
            records.capacity() < records.len() * 3 / 2,
            "capacity {} / rows {} — fixed-assumption inflation has returned",
            records.capacity(),
            records.len()
        );
    }

    #[test]
    fn capacity_does_not_starve_for_short_shape_ids() {
        // Opposite extreme: the estimate must not be LOW for short IDs, or Vec doubling
        // keeps old and new buffers alive during copying (increasing the peak).
        let n = 20_000;
        let mut text = String::from("shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\n");
        for i in 0..n {
            text.push_str(&format!("S{i},41.0,29.0,{i}\n"));
        }
        let (records, _interns, _) = validate_shapes(&stream_file(text), None);
        assert_eq!(records.len(), n);
        assert!(
            records.capacity() >= records.len(),
            "capacity {} fell below {} rows",
            records.capacity(),
            records.len()
        );
    }

    /// A whitespace-only shape_id is empty (MobilityData: missing_required_field).
    #[test]
    fn shp001_reports_a_whitespace_only_shape_id() {
        let file = make_file(
            vec!["shape_id", "shape_pt_lat", "shape_pt_lon", "shape_pt_sequence"],
            vec![vec![" ", "41.0", "29.0", "1"], vec!["SH1", "41.0", "29.0", "1"], vec!["SH1", "41.01", "29.01", "2"]],
        );
        let (_, _, notices) = validate_shapes(&file, None);
        let hits: Vec<_> = notices.iter().filter(|n| n.rule_id == "SHP_001").collect();
        assert_eq!(hits.len(), 1, "{:?}", notices.iter().map(|n| &n.rule_id).collect::<Vec<_>>());
        assert_eq!(hits[0].line, Some(2));
    }
}
