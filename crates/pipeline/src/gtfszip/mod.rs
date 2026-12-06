//! Shared ZIP access helpers used by the pipeline and SDK.
//!
//! Keep ZIP construction and the small amount of entry-name policy in one module so
//! every validation stage uses the same `zip` version and naming rules.

use std::borrow::Cow;
use std::io::Cursor;

mod archive;

pub type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

/// Opens an archive over borrowed input bytes without taking ownership or copying them.
pub fn open(bytes: &[u8]) -> Result<Archive<'_>, zip::result::ZipError> {
    zip::ZipArchive::new(Cursor::new(bytes))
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

/// Borrow the input unchanged when it has unique names. For duplicate-name inputs, preserve
/// the source for ARC_038 comparisons and expose a raw-copied archive containing first copies.
pub struct PreparedZip<'a> {
    original: &'a [u8],
    reader_bytes: Cow<'a, [u8]>,
    duplicates: Vec<DuplicateGroup>,
    archive: Option<Archive<'a>>,
}

#[derive(Debug)]
pub(crate) enum PrepareError {
    Zip(zip::result::ZipError),
    EntryLimit,
    MetadataLimit,
}

impl From<zip::result::ZipError> for PrepareError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Zip(error)
    }
}

impl<'a> PreparedZip<'a> {
    pub(crate) fn open(bytes: &'a [u8]) -> Result<Self, PrepareError> {
        let archive = open(bytes)?;
        if archive.len() > 100_000 {
            return Err(PrepareError::EntryLimit);
        }
        if !archive.has_duplicate_names() {
            return Ok(Self {
                original: bytes,
                reader_bytes: Cow::Borrowed(bytes),
                duplicates: Vec::new(),
                archive: Some(archive),
            });
        }

        let offset = archive.offset();
        drop(archive);
        let records = archive::central_directory_records(bytes, offset)?;
        let groups = archive::duplicate_groups(&records);
        if groups.is_empty() {
            return Err(archive::invalid_archive("duplicate-name metadata could not be read").into());
        }

        let duplicates = archive::compare_duplicate_groups(bytes, &records, groups)?;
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
