//! Compatibility adapter between the analyzer pipeline and the standalone GTFS ZIP reader.

use std::borrow::Cow;
use std::fmt;
use std::io::{self, Cursor, Read};

mod archive;

#[derive(Clone, Copy)]
struct BorrowedSource<'a>(&'a [u8]);

impl gtfszip_core::RandomAccessSource for BorrowedSource<'_> {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "offset exceeds usize"))?;
        if buffer.is_empty() || start >= self.0.len() {
            return Ok(0);
        }
        let count = buffer.len().min(self.0.len() - start);
        buffer[..count].copy_from_slice(&self.0[start..start + count]);
        Ok(count)
    }
}

pub struct Archive<'a> {
    inner: gtfszip_core::ZipArchive<BorrowedSource<'a>>,
}

#[derive(Debug)]
pub enum ArchiveOpenError {
    Reader(gtfszip_core::Error),
    Compatibility(zip::result::ZipError),
}

impl fmt::Display for ArchiveOpenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reader(error) => write!(formatter, "{error}"),
            Self::Compatibility(error) => write!(formatter, "{error}"),
        }
    }
}

/// Opens an archive over borrowed input bytes without copying the ZIP into the heap.
pub fn open(bytes: &[u8]) -> Result<Archive<'_>, ArchiveOpenError> {
    match gtfszip_core::ZipArchive::open(BorrowedSource(bytes)) {
        Ok(inner) => Ok(Archive { inner }),
        Err(reader_error) => match zip::ZipArchive::new(Cursor::new(bytes)) {
            Err(compatibility_error) => Err(ArchiveOpenError::Compatibility(compatibility_error)),
            Ok(_) => Err(ArchiveOpenError::Reader(reader_error)),
        },
    }
}

impl<'a> Archive<'a> {
    pub fn len(&self) -> usize {
        self.inner.entries().len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.entries().is_empty()
    }

    pub fn file_names(
        &self,
    ) -> impl Iterator<Item = Result<Cow<'_, str>, gtfszip_core::Error>> + '_ {
        self.inner.entries().iter().map(decode_name).map(|name| name.map(Cow::Owned))
    }

    pub fn index_for_name(&self, wanted: &str) -> Option<usize> {
        self.inner
            .entries()
            .iter()
            .position(|entry| decode_name(entry).is_ok_and(|name| name == wanted))
    }

    pub fn by_name(&mut self, name: &str) -> Result<ArchiveEntry<'a>, gtfszip_core::Error> {
        let index = self
            .index_for_name(name)
            .ok_or(gtfszip_core::Error::InvalidEntry("entry name was not found"))?;
        self.by_index(index)
    }

    pub fn by_index(&mut self, index: usize) -> Result<ArchiveEntry<'a>, gtfszip_core::Error> {
        let info = self
            .inner
            .entries()
            .get(index)
            .ok_or(gtfszip_core::Error::InvalidEntry("entry index is out of range"))?;
        let name = decode_name(info)?;
        let reader = self.inner.open_entry(index)?;
        Ok(ArchiveEntry {
            info: info.clone(),
            name,
            reader,
            verified: false,
        })
    }

    pub fn by_index_raw(&mut self, index: usize) -> Result<ArchiveEntry<'a>, gtfszip_core::Error> {
        self.by_index(index)
    }
}

pub struct ArchiveEntry<'a> {
    info: gtfszip_core::EntryInfo,
    name: String,
    reader: gtfszip_core::EntryReader<BorrowedSource<'a>>,
    verified: bool,
}

impl ArchiveEntry<'_> {
    pub fn name(&self) -> Result<Cow<'_, str>, gtfszip_core::Error> {
        Ok(Cow::Borrowed(&self.name))
    }

    pub fn size(&self) -> u64 {
        self.info.uncompressed_size
    }

    pub fn compressed_size(&self) -> u64 {
        self.info.compressed_size
    }

    pub fn crc32(&self) -> u32 {
        self.info.crc32
    }

    pub fn header_start(&self) -> u64 {
        self.info.local_header_offset
    }

    pub fn unix_mode(&self) -> Option<u32> {
        (self.info.version_made_by >> 8 == 3).then_some(self.info.external_attributes >> 16)
    }
}

impl Read for ArchiveEntry<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let count = self.reader.read(buffer)?;
        if count == 0 && !self.verified {
            self.reader
                .finish()
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            self.verified = true;
        }
        Ok(count)
    }
}

fn decode_name(info: &gtfszip_core::EntryInfo) -> Result<String, gtfszip_core::Error> {
    if info.flags & (1 << 11) != 0 {
        return std::str::from_utf8(&info.raw_name)
            .map(str::to_owned)
            .map_err(|_| gtfszip_core::Error::InvalidArchive("entry name is not valid UTF-8"));
    }
    if info.raw_name.is_ascii() {
        return Ok(String::from_utf8(info.raw_name.clone()).expect("ASCII is valid UTF-8"));
    }
    Ok(String::from_utf8_lossy(&info.raw_name).into_owned())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DuplicateCopy {
    pub index: usize,
    pub size: u64,
    pub crc32: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DuplicateGroup {
    pub name: String,
    pub copies: Vec<DuplicateCopy>,
    pub identical: bool,
}

/// Borrow unique archives unchanged; duplicate archives use a raw first-copy-only archive.
pub struct PreparedZip<'a> {
    original: &'a [u8],
    reader_bytes: Cow<'a, [u8]>,
    duplicates: Vec<DuplicateGroup>,
    archive: Option<Archive<'a>>,
}

#[derive(Debug)]
pub(crate) enum PrepareError {
    Zip(ArchiveOpenError),
    EntryLimit,
    MetadataLimit,
}

impl From<gtfszip_core::Error> for PrepareError {
    fn from(error: gtfszip_core::Error) -> Self {
        Self::Zip(ArchiveOpenError::Reader(error))
    }
}

impl From<ArchiveOpenError> for PrepareError {
    fn from(error: ArchiveOpenError) -> Self {
        Self::Zip(error)
    }
}

impl<'a> PreparedZip<'a> {
    pub(crate) fn open(bytes: &'a [u8]) -> Result<Self, PrepareError> {
        let archive = open(bytes)?;
        let policy = gtfszip_core::GtfsArchive::open(BorrowedSource(bytes))?;
        if archive.len() > 100_000 {
            return Err(PrepareError::EntryLimit);
        }
        let duplicates = policy
            .duplicate_groups()
            .iter()
            .map(|group| DuplicateGroup {
                name: group.name.clone(),
                copies: group
                    .copies
                    .iter()
                    .map(|&index| {
                        let info = policy.entry_info(index).expect("duplicate index is valid");
                        DuplicateCopy {
                            index,
                            size: info.uncompressed_size,
                            crc32: info.crc32,
                        }
                    })
                    .collect(),
                identical: group.comparison == gtfszip_core::DuplicateComparison::Identical,
            })
            .collect::<Vec<_>>();
        if duplicates.is_empty() {
            return Ok(Self {
                original: bytes,
                reader_bytes: Cow::Borrowed(bytes),
                duplicates,
                archive: Some(archive),
            });
        }

        let records = archive::central_directory_records(bytes, 0)?;
        let reader_bytes = archive::build_first_copy_archive(bytes, &records)?;
        Ok(Self {
            original: bytes,
            reader_bytes: Cow::Owned(reader_bytes),
            duplicates,
            archive: None,
        })
    }

    pub fn reader_bytes(&self) -> &[u8] {
        &self.reader_bytes
    }

    pub(crate) fn duplicates(&self) -> &[DuplicateGroup] {
        &self.duplicates
    }

    pub(crate) fn original_bytes(&self) -> &[u8] {
        self.original
    }

    pub fn take_original_archive(&mut self) -> Option<Archive<'a>> {
        self.archive.take()
    }
}

/// Whether an entry is a macOS resource-fork sidecar rather than GTFS content.
pub(crate) fn is_macos_metadata_entry(normalized_name: &str) -> bool {
    normalized_name == "__MACOSX" || normalized_name.starts_with("__MACOSX/")
}

/// Returns the wrapper directory when the feed is contained in one top-level folder.
pub(crate) fn detect_wrapped_root(entry_names: &[String]) -> Option<String> {
    let normalized: Vec<String> = entry_names
        .iter()
        .map(|name| name.replace('\\', "/"))
        .collect();
    let txt = || {
        normalized
            .iter()
            .filter(|name| name.ends_with(".txt") && !is_macos_metadata_entry(name))
    };

    if txt().any(|name| !name.contains('/')) {
        return None;
    }

    let mut prefix: Option<&str> = None;
    for name in txt() {
        let (directory, rest) = name.split_once('/')?;
        if rest.contains('/') {
            return None;
        }
        match prefix {
            None => prefix = Some(directory),
            Some(current) if current == directory => {}
            Some(_) => return None,
        }
    }

    let directory = prefix?;
    crate::k1_parse::REQUIRED_FILES
        .iter()
        .all(|file| {
            normalized
                .iter()
                .any(|name| name == &format!("{directory}/{file}"))
        })
        .then(|| format!("{directory}/"))
}

/// Keeps the real ZIP path for K2 when K1 removed a wrapped-feed prefix.
pub(crate) fn zip_entry_name(raw_name: &str, entry_name: &str) -> Option<String> {
    (raw_name != entry_name).then(|| entry_name.to_string())
}
