//! A ZIP reader and DEFLATE decoder for GTFS feeds, with no dependencies.
//!
//! The reader opens an archive through a [`RandomAccessSource`] (a file, a byte slice, or a
//! browser `Blob` behind a custom source), so the whole archive never has to be held in
//! memory. It reads stored and DEFLATE entries, ZIP64 archives and data descriptors, checks
//! CRC32 and sizes, and enforces explicit resource limits. Writing archives and general
//! purpose extraction are out of scope.
#![forbid(unsafe_code)]

mod crc32;
mod deflate;
mod error;
mod gtfs;
mod index;
mod source;

pub use deflate::{DeflateDecoder, DeflateStatus, ProcessResult};
pub use error::{DeflateErrorKind, Error, ErrorKind, Result};
pub use gtfs::{
    DuplicateComparison, DuplicateComparisonLimits, DuplicateIncompleteReason, GtfsArchive,
    GtfsDuplicateGroup, GtfsEntry, GtfsNameDiagnostic, PathSafety,
};
pub use index::{
    index_source, ArchiveIndex, EntryDiagnostic, EntryInfo, EntryReader, EntryVerification,
    EntryVerificationStatus, IndexLimits, RangeKind, ReadRequest, StoredEntryReader, ZipArchive,
    ZipIndexParser,
};
pub use source::{FileSource, MemorySource, RandomAccessSource};
