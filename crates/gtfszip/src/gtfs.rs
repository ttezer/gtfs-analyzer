use crate::{EntryInfo, EntryReader, ErrorKind, RandomAccessSource, Result, ZipArchive};
use std::collections::HashMap;

const REQUIRED_TABLES: &[&str] = &[
    "agency.txt",
    "stops.txt",
    "routes.txt",
    "trips.txt",
    "stop_times.txt",
];
const COMPARE_CHUNK_SIZE: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathSafety {
    Safe,
    Unsafe,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GtfsNameDiagnostic {
    NonAsciiNameWithoutUtf8Flag,
    InvalidUtf8Name,
}

#[derive(Clone, Debug)]
pub struct GtfsEntry {
    pub index: usize,
    /// Decoded archive path as presented by the ZIP name flags. Non-UTF-8 names use replacement
    /// characters for display; the original bytes remain on the archive's `EntryInfo`.
    pub name: String,
    /// Backslashes are normalized to slashes for policy checks.
    pub normalized_name: String,
    /// Path after removing the detected one-folder feed wrapper, if present.
    pub logical_name: String,
    pub path_safety: PathSafety,
    pub is_nested_archive: bool,
    pub is_subdirectory_text: bool,
    pub is_macos_metadata: bool,
    pub diagnostics: Vec<GtfsNameDiagnostic>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DuplicateIncompleteReason {
    Open(ErrorKind),
    Read(ErrorKind),
    Finish(ErrorKind),
    LimitExceeded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DuplicateComparison {
    Identical,
    Different,
    Incomplete(DuplicateIncompleteReason),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GtfsDuplicateGroup {
    pub name: String,
    /// Central-directory indices in central-directory order.
    pub copies: Vec<usize>,
    pub comparison: DuplicateComparison,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DuplicateComparisonLimits {
    /// Bytes the copies compared with the first copy of their name may declare, summed over
    /// the whole archive.
    pub max_total_decompressed: u64,
    pub max_entry_decompressed: u64,
    /// `max_ratio` applies above this size, to each entry and to the archive-wide sum. It is also
    /// the least compressed data the comparisons may read; above it, twice the entry data.
    pub ratio_floor: u64,
    pub max_ratio: u64,
}

/// Work asked for by the comparisons so far. Central records may share one local entry, so a
/// few bytes per record can ask for a full decompression each; per-entry limits miss that.
#[derive(Default)]
struct ComparisonWork {
    /// Declared sizes of the copies compared with a first copy.
    uncompressed: u64,
    compressed: u64,
    /// Compressed bytes read from both sides; the first copy is read again for every copy.
    compressed_read: u64,
}

impl ComparisonWork {
    /// Adds one comparison and says whether the archive is still within `limits`.
    fn add(
        &mut self,
        first: &EntryInfo,
        copy: &EntryInfo,
        entry_data_len: u64,
        limits: DuplicateComparisonLimits,
    ) -> bool {
        self.uncompressed = self.uncompressed.saturating_add(copy.uncompressed_size);
        self.compressed = self.compressed.saturating_add(copy.compressed_size);
        self.compressed_read = self
            .compressed_read
            .saturating_add(first.compressed_size)
            .saturating_add(copy.compressed_size);
        // Copies that do not overlap and are compressed alike read at most twice the entry data.
        let max_read = entry_data_len.saturating_mul(2).max(limits.ratio_floor);
        self.uncompressed <= limits.max_total_decompressed
            && self.compressed_read <= max_read
            && !(self.uncompressed > limits.ratio_floor
                && ratio_exceeded(self.uncompressed, self.compressed, limits.max_ratio))
    }
}

impl Default for DuplicateComparisonLimits {
    fn default() -> Self {
        Self {
            max_total_decompressed: 16 * 1024 * 1024 * 1024,
            max_entry_decompressed: 12 * 1024 * 1024 * 1024,
            ratio_floor: 16 * 1024 * 1024,
            max_ratio: 100,
        }
    }
}

pub struct GtfsArchive<S: RandomAccessSource> {
    archive: ZipArchive<S>,
    entries: Vec<GtfsEntry>,
    root_prefix: Option<String>,
    duplicate_groups: Vec<GtfsDuplicateGroup>,
}

impl<S: RandomAccessSource> GtfsArchive<S> {
    pub fn open(source: S) -> Result<Self> {
        Self::open_with_duplicate_limits(source, DuplicateComparisonLimits::default())
    }

    pub fn open_with_duplicate_limits(
        source: S,
        limits: DuplicateComparisonLimits,
    ) -> Result<Self> {
        let archive = ZipArchive::open(source)?;
        let mut decoded = Vec::with_capacity(archive.entries().len());
        for info in archive.entries() {
            decoded.push(decode_name(info));
        }
        let root_prefix = detect_wrapped_root(&decoded);
        let entries = decoded
            .into_iter()
            .enumerate()
            .map(|(index, (name, diagnostics))| {
                let normalized_name = name.replace('\\', "/");
                let logical_name = root_prefix
                    .as_deref()
                    .and_then(|prefix| normalized_name.strip_prefix(prefix))
                    .unwrap_or(&normalized_name)
                    .to_string();
                let path_safety = if is_safe_archive_path(&normalized_name) {
                    PathSafety::Safe
                } else {
                    PathSafety::Unsafe
                };
                let is_nested_archive = logical_name.ends_with(".zip");
                let is_subdirectory_text = logical_name.ends_with(".txt")
                    && (name != logical_name
                        || logical_name.contains('/')
                        || logical_name.contains('\\'));
                let is_macos_metadata = normalized_name == "__MACOSX"
                    || normalized_name.starts_with("__MACOSX/")
                    || logical_name == "__MACOSX"
                    || logical_name.starts_with("__MACOSX/");
                GtfsEntry {
                    index,
                    name,
                    normalized_name,
                    logical_name,
                    path_safety,
                    is_nested_archive,
                    is_subdirectory_text,
                    is_macos_metadata,
                    diagnostics,
                }
            })
            .collect::<Vec<_>>();
        let duplicate_groups = build_duplicate_groups(&archive, &entries, limits);
        Ok(Self {
            archive,
            entries,
            root_prefix,
            duplicate_groups,
        })
    }

    pub fn entries(&self) -> &[GtfsEntry] {
        &self.entries
    }

    pub fn root_prefix(&self) -> Option<&str> {
        self.root_prefix.as_deref()
    }

    pub fn duplicate_groups(&self) -> &[GtfsDuplicateGroup] {
        &self.duplicate_groups
    }

    pub fn entry_info(&self, index: usize) -> Option<&EntryInfo> {
        self.archive.entries().get(index)
    }

    /// Find the first central-directory copy with this exact, case-sensitive logical name.
    /// Names ending in lower-case `.zip` are policy findings and are never table candidates.
    pub fn first_named(&self, logical_name: &str) -> Option<&GtfsEntry> {
        self.entries.iter().find(|entry| {
            entry.logical_name == logical_name && !entry.logical_name.ends_with(".zip")
        })
    }

    pub fn first_table(&self, table_name: &str) -> Option<&GtfsEntry> {
        table_name
            .ends_with(".txt")
            .then(|| self.first_named(table_name))
            .flatten()
    }

    pub fn required_tables(&self) -> impl Iterator<Item = &'static str> + '_ {
        REQUIRED_TABLES.iter().copied()
    }

    pub fn open_entry(&self, index: usize) -> Result<EntryReader<S>> {
        self.archive.open_entry(index)
    }
}

fn decode_name(info: &EntryInfo) -> (String, Vec<GtfsNameDiagnostic>) {
    let utf8_flag = info.flags & (1 << 11) != 0;
    match std::str::from_utf8(&info.raw_name) {
        Ok(name) if utf8_flag || info.raw_name.is_ascii() => (name.to_string(), Vec::new()),
        Ok(name) => (
            name.to_string(),
            vec![GtfsNameDiagnostic::NonAsciiNameWithoutUtf8Flag],
        ),
        Err(_) => (
            String::from_utf8_lossy(&info.raw_name).into_owned(),
            vec![GtfsNameDiagnostic::InvalidUtf8Name],
        ),
    }
}

fn detect_wrapped_root(decoded: &[(String, Vec<GtfsNameDiagnostic>)]) -> Option<String> {
    let names = decoded
        .iter()
        .map(|(name, _)| name.replace('\\', "/"))
        .collect::<Vec<_>>();
    let text_files = || {
        names.iter().filter(|name| {
            name.ends_with(".txt") && *name != "__MACOSX" && !name.starts_with("__MACOSX/")
        })
    };
    if text_files().any(|name| !name.contains('/')) {
        return None;
    }
    let mut root: Option<&str> = None;
    for name in text_files() {
        let (directory, remainder) = name.split_once('/')?;
        if remainder.contains('/') {
            return None;
        }
        match root {
            None => root = Some(directory),
            Some(current) if current == directory => {}
            Some(_) => return None,
        }
    }
    let directory = root?;
    REQUIRED_TABLES
        .iter()
        .all(|table| {
            names
                .iter()
                .any(|name| name == &format!("{directory}/{table}"))
        })
        .then(|| format!("{directory}/"))
}

fn is_safe_archive_path(name: &str) -> bool {
    if name.starts_with('/') || name.starts_with("//") {
        return false;
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    !name.split('/').any(|component| component == "..")
}

fn build_duplicate_groups<S: RandomAccessSource>(
    archive: &ZipArchive<S>,
    entries: &[GtfsEntry],
    limits: DuplicateComparisonLimits,
) -> Vec<GtfsDuplicateGroup> {
    let mut positions = HashMap::<&[u8], usize>::new();
    let mut groups = Vec::<GtfsDuplicateGroup>::new();
    for entry in entries {
        let raw_name = archive.entries()[entry.index].raw_name.as_slice();
        if let Some(&group_index) = positions.get(raw_name) {
            groups[group_index].copies.push(entry.index);
        } else {
            positions.insert(raw_name, groups.len());
            groups.push(GtfsDuplicateGroup {
                name: entry.name.clone(),
                copies: vec![entry.index],
                comparison: DuplicateComparison::Identical,
            });
        }
    }
    groups.retain(|group| group.copies.len() > 1);
    let mut work = ComparisonWork::default();
    for group in &mut groups {
        let first = group.copies[0];
        group.comparison = group
            .copies
            .iter()
            .skip(1)
            .map(|&other| compare_entries(archive, first, other, limits, &mut work))
            .find(|result| *result != DuplicateComparison::Identical)
            .unwrap_or(DuplicateComparison::Identical);
    }
    groups
}

fn compare_entries<S: RandomAccessSource>(
    archive: &ZipArchive<S>,
    left_index: usize,
    right_index: usize,
    limits: DuplicateComparisonLimits,
    work: &mut ComparisonWork,
) -> DuplicateComparison {
    let (Some(left_info), Some(right_info)) = (
        archive.entries().get(left_index),
        archive.entries().get(right_index),
    ) else {
        return DuplicateComparison::Incomplete(DuplicateIncompleteReason::Open(
            ErrorKind::InvalidEntry,
        ));
    };
    if left_info.uncompressed_size != right_info.uncompressed_size
        || left_info.crc32 != right_info.crc32
    {
        return DuplicateComparison::Different;
    }
    for info in [left_info, right_info] {
        if info.uncompressed_size > limits.max_entry_decompressed
            || info.uncompressed_size > limits.max_total_decompressed
            || (info.uncompressed_size > limits.ratio_floor
                && ratio_exceeded(
                    info.uncompressed_size,
                    info.compressed_size,
                    limits.max_ratio,
                ))
        {
            return DuplicateComparison::Incomplete(DuplicateIncompleteReason::LimitExceeded);
        }
    }
    if !work.add(left_info, right_info, archive.entry_data_len(), limits) {
        return DuplicateComparison::Incomplete(DuplicateIncompleteReason::LimitExceeded);
    }

    let mut left = match archive.open_entry(left_index) {
        Ok(reader) => reader,
        Err(error) => {
            return DuplicateComparison::Incomplete(DuplicateIncompleteReason::Open(error.kind()))
        }
    };
    let mut right = match archive.open_entry(right_index) {
        Ok(reader) => reader,
        Err(error) => {
            return DuplicateComparison::Incomplete(DuplicateIncompleteReason::Open(error.kind()))
        }
    };
    let mut left_buffer = [0u8; COMPARE_CHUNK_SIZE];
    let mut right_buffer = [0u8; COMPARE_CHUNK_SIZE];
    loop {
        let left_len = match left.read_chunk(&mut left_buffer) {
            Ok(length) => length,
            Err(error) => {
                return DuplicateComparison::Incomplete(DuplicateIncompleteReason::Read(
                    error.kind(),
                ))
            }
        };
        let right_len = match right.read_chunk(&mut right_buffer) {
            Ok(length) => length,
            Err(error) => {
                return DuplicateComparison::Incomplete(DuplicateIncompleteReason::Read(
                    error.kind(),
                ))
            }
        };
        if left_len != right_len || left_buffer[..left_len] != right_buffer[..right_len] {
            return DuplicateComparison::Different;
        }
        if left_len == 0 {
            break;
        }
    }
    if let Err(error) = left.finish() {
        return DuplicateComparison::Incomplete(DuplicateIncompleteReason::Finish(error.kind()));
    }
    if let Err(error) = right.finish() {
        return DuplicateComparison::Incomplete(DuplicateIncompleteReason::Finish(error.kind()));
    }
    DuplicateComparison::Identical
}

fn ratio_exceeded(uncompressed: u64, compressed: u64, max_ratio: u64) -> bool {
    compressed
        .checked_mul(max_ratio)
        .map_or(compressed == 0, |maximum| uncompressed > maximum)
}
