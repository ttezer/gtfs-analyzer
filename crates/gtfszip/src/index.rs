use crate::crc32::Crc32;
use crate::deflate::{DeflateDecoder, DeflateStatus};
use crate::source::RandomAccessSource;
use crate::{Error, Result};
use std::io;
use std::sync::Arc;

const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const ZIP64_EOCD_SIGNATURE: u32 = 0x0606_4b50;
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
const DATA_DESCRIPTOR_SIGNATURE: u32 = 0x0807_4b50;
const EOCD_MIN_SIZE: usize = 22;
const EOCD_MAX_WINDOW: u64 = 65_557;
const MAX_METADATA_RESPONSE: usize = 1024 * 1024;
const ENTRY_INPUT_BUFFER_SIZE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RangeKind {
    EndRecordSearch,
    Zip64EndRecord,
    CentralDirectory,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadRequest {
    pub offset: u64,
    pub max_len: usize,
    pub kind: RangeKind,
}

#[derive(Clone, Debug)]
pub struct EntryInfo {
    pub raw_name: Vec<u8>,
    pub version_made_by: u16,
    pub version_needed: u16,
    pub flags: u16,
    pub method: u16,
    pub modified_time: u16,
    pub modified_date: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub local_header_offset: u64,
    pub external_attributes: u32,
}

#[derive(Clone, Debug)]
pub struct ArchiveIndex {
    entries: Vec<EntryInfo>,
    central_directory_offset: u64,
    central_directory_size: u64,
}

impl ArchiveIndex {
    pub fn entries(&self) -> &[EntryInfo] {
        &self.entries
    }

    pub fn entry(&self, index: usize) -> Option<&EntryInfo> {
        self.entries.get(index)
    }

    pub fn central_directory_offset(&self) -> u64 {
        self.central_directory_offset
    }

    pub fn central_directory_size(&self) -> u64 {
        self.central_directory_size
    }
}

#[derive(Clone, Copy, Debug)]
pub struct IndexLimits {
    pub max_entries: u64,
    pub max_central_directory_bytes: u64,
}

impl Default for IndexLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_central_directory_bytes: 256 * 1024 * 1024,
        }
    }
}

enum Phase {
    Tail {
        start: u64,
        target_len: usize,
        bytes: Vec<u8>,
    },
    Zip64 {
        start: u64,
        end_offset: u64,
        classic: ClassicEndRecord,
        target_len: usize,
        bytes: Vec<u8>,
    },
    Directory {
        start: u64,
        size: u64,
        expected_entries: u64,
        received: u64,
        consumed: u64,
        buffer: Vec<u8>,
        entries: Vec<EntryInfo>,
    },
    Complete(ArchiveIndex),
}

#[derive(Clone, Copy)]
struct ClassicEndRecord {
    disk_number: u16,
    cd_disk: u16,
    entries_on_disk: u16,
    total_entries: u16,
    central_size: u32,
    central_offset: u32,
}

/// Incremental ZIP metadata parser. Each request is at most 1 MiB and may be
/// answered in a shorter range; metadata records can span multiple answers.
pub struct ZipIndexParser {
    file_len: u64,
    limits: IndexLimits,
    phase: Phase,
}

impl ZipIndexParser {
    pub fn new(file_len: u64, limits: IndexLimits) -> Result<Self> {
        if file_len < EOCD_MIN_SIZE as u64 {
            return Err(Error::InvalidArchive("file is too short for an end record"));
        }
        let start = file_len.saturating_sub(EOCD_MAX_WINDOW);
        let target_len = usize::try_from(file_len - start)
            .map_err(|_| Error::LimitExceeded("end record search window"))?;
        Ok(Self {
            file_len,
            limits,
            phase: Phase::Tail {
                start,
                target_len,
                bytes: Vec::with_capacity(target_len),
            },
        })
    }

    pub fn next_request(&self) -> Option<ReadRequest> {
        match &self.phase {
            Phase::Tail {
                start,
                target_len,
                bytes,
            } => request_for(*start, *target_len, bytes.len(), RangeKind::EndRecordSearch),
            Phase::Zip64 {
                start,
                target_len,
                bytes,
                ..
            } => request_for(*start, *target_len, bytes.len(), RangeKind::Zip64EndRecord),
            Phase::Directory {
                start,
                size,
                received,
                ..
            } => {
                let remaining = size.saturating_sub(*received);
                if remaining == 0 {
                    None
                } else {
                    Some(ReadRequest {
                        offset: start.checked_add(*received)?,
                        max_len: usize::try_from(remaining.min(MAX_METADATA_RESPONSE as u64))
                            .unwrap_or(MAX_METADATA_RESPONSE),
                        kind: RangeKind::CentralDirectory,
                    })
                }
            }
            Phase::Complete(_) => None,
        }
    }

    pub fn provide(&mut self, offset: u64, bytes: &[u8]) -> Result<bool> {
        let request = self
            .next_request()
            .ok_or(Error::InvalidArchive("unexpected metadata response"))?;
        if offset != request.offset || bytes.is_empty() || bytes.len() > request.max_len {
            return Err(Error::InvalidArchive(
                "metadata response does not match requested range",
            ));
        }

        let phase = std::mem::replace(
            &mut self.phase,
            Phase::Complete(ArchiveIndex {
                entries: Vec::new(),
                central_directory_offset: 0,
                central_directory_size: 0,
            }),
        );
        self.phase = match phase {
            Phase::Tail {
                start,
                target_len,
                bytes: mut collected,
            } => {
                collected.extend_from_slice(bytes);
                if collected.len() < target_len {
                    Phase::Tail {
                        start,
                        target_len,
                        bytes: collected,
                    }
                } else {
                    self.begin_after_tail(start, collected)?
                }
            }
            Phase::Zip64 {
                start,
                end_offset,
                classic,
                target_len,
                bytes: mut collected,
            } => {
                collected.extend_from_slice(bytes);
                if collected.len() == 12 && target_len == 12 {
                    let record_size = read_u64(&collected, 4)?;
                    if record_size < 44 {
                        return Err(Error::InvalidArchive("ZIP64 end record is too short"));
                    }
                    let total = record_size
                        .checked_add(12)
                        .ok_or(Error::InvalidArchive("ZIP64 end record size overflow"))?;
                    if total > MAX_METADATA_RESPONSE as u64 {
                        return Err(Error::LimitExceeded("ZIP64 end record size"));
                    }
                    if start.checked_add(total) != Some(end_offset) {
                        return Err(Error::InvalidArchive(
                            "ZIP64 end record does not end at its locator",
                        ));
                    }
                    Phase::Zip64 {
                        start,
                        end_offset,
                        classic,
                        target_len: total as usize,
                        bytes: collected,
                    }
                } else if collected.len() < target_len {
                    Phase::Zip64 {
                        start,
                        end_offset,
                        classic,
                        target_len,
                        bytes: collected,
                    }
                } else {
                    let (cd_offset, cd_size, entry_count, cd_end, disk_number, cd_disk) =
                        parse_zip64_end(&collected, start)?;
                    validate_end_record_match(
                        classic,
                        disk_number,
                        cd_disk,
                        entry_count,
                        cd_size,
                        cd_offset,
                    )?;
                    self.begin_directory(cd_offset, cd_size, entry_count, cd_end)?
                }
            }
            Phase::Directory {
                start,
                size,
                expected_entries,
                received,
                mut consumed,
                mut buffer,
                mut entries,
            } => {
                buffer.extend_from_slice(bytes);
                let mut newly_consumed = 0usize;
                while buffer.len().saturating_sub(newly_consumed) >= 46 {
                    let remaining = &buffer[newly_consumed..];
                    if read_u32(remaining, 0)? != CENTRAL_SIGNATURE {
                        return Err(Error::InvalidArchive("invalid central directory signature"));
                    }
                    let name_len = read_u16(remaining, 28)? as usize;
                    let extra_len = read_u16(remaining, 30)? as usize;
                    let comment_len = read_u16(remaining, 32)? as usize;
                    let record_len = 46usize
                        .checked_add(name_len)
                        .and_then(|n| n.checked_add(extra_len))
                        .and_then(|n| n.checked_add(comment_len))
                        .ok_or(Error::InvalidArchive(
                            "central directory record size overflow",
                        ))?;
                    if remaining.len() < record_len {
                        break;
                    }
                    if entries.len() as u64 >= expected_entries {
                        return Err(Error::InvalidArchive(
                            "central directory has more records than end record",
                        ));
                    }
                    let entry = parse_central_entry(&remaining[..record_len])?;
                    if entry.local_header_offset >= start {
                        return Err(Error::InvalidArchive(
                            "local header offset is outside the local file area",
                        ));
                    }
                    entries.push(entry);
                    newly_consumed += record_len;
                }
                if newly_consumed != 0 {
                    buffer.drain(..newly_consumed);
                    consumed = consumed.checked_add(newly_consumed as u64).ok_or(
                        Error::InvalidArchive("central directory byte count overflow"),
                    )?;
                }
                let received =
                    received
                        .checked_add(bytes.len() as u64)
                        .ok_or(Error::InvalidArchive(
                            "central directory byte count overflow",
                        ))?;
                if received < size {
                    Phase::Directory {
                        start,
                        size,
                        expected_entries,
                        received,
                        consumed,
                        buffer,
                        entries,
                    }
                } else {
                    if !buffer.is_empty() || consumed != size {
                        return Err(Error::InvalidArchive(
                            "central directory size does not match parsed records",
                        ));
                    }
                    if entries.len() as u64 != expected_entries {
                        return Err(Error::InvalidArchive(
                            "central directory entry count does not match end record",
                        ));
                    }
                    Phase::Complete(ArchiveIndex {
                        entries,
                        central_directory_offset: start,
                        central_directory_size: size,
                    })
                }
            }
            Phase::Complete(_) => {
                return Err(Error::InvalidArchive("archive parser is already complete"))
            }
        };
        Ok(matches!(self.phase, Phase::Complete(_)))
    }

    pub fn finish(self) -> Result<ArchiveIndex> {
        match self.phase {
            Phase::Complete(index) => Ok(index),
            _ => Err(Error::InvalidArchive(
                "metadata input ended before parsing completed",
            )),
        }
    }

    fn begin_after_tail(&self, tail_start: u64, tail: Vec<u8>) -> Result<Phase> {
        let (eocd_offset, eocd) = find_eocd(tail_start, &tail, self.file_len)?;
        let classic = ClassicEndRecord {
            disk_number: read_u16(eocd, 4)?,
            cd_disk: read_u16(eocd, 6)?,
            entries_on_disk: read_u16(eocd, 8)?,
            total_entries: read_u16(eocd, 10)?,
            central_size: read_u32(eocd, 12)?,
            central_offset: read_u32(eocd, 16)?,
        };
        let disk_number = classic.disk_number;
        let cd_disk = classic.cd_disk;
        let entries_on_disk = classic.entries_on_disk;
        let total_entries = classic.total_entries;
        let cd_size32 = classic.central_size;
        let cd_offset32 = classic.central_offset;
        if disk_number != 0 || cd_disk != 0 || entries_on_disk != total_entries {
            return Err(Error::Unsupported("multi-disk ZIP archive"));
        }
        let locator_offset = eocd_offset.checked_sub(20);
        let locator_relative = locator_offset
            .and_then(|offset| offset.checked_sub(tail_start))
            .and_then(|n| usize::try_from(n).ok());
        let has_locator = locator_relative
            .and_then(|at| tail.get(at..at.checked_add(4)?))
            .and_then(|bytes| read_u32(bytes, 0).ok())
            == Some(ZIP64_LOCATOR_SIGNATURE);
        let has_sentinel = disk_number == u16::MAX
            || cd_disk == u16::MAX
            || entries_on_disk == u16::MAX
            || total_entries == u16::MAX
            || cd_size32 == u32::MAX
            || cd_offset32 == u32::MAX;
        if has_locator || has_sentinel {
            if !has_locator {
                return Err(Error::InvalidArchive("ZIP64 sentinel lacks a locator"));
            }
            let locator_offset =
                locator_offset.ok_or(Error::InvalidArchive("ZIP64 locator is missing"))?;
            let locator_relative =
                locator_offset
                    .checked_sub(tail_start)
                    .ok_or(Error::InvalidArchive(
                        "ZIP64 locator is outside search window",
                    ))?;
            let locator_at = usize::try_from(locator_relative)
                .map_err(|_| Error::InvalidArchive("ZIP64 locator is outside search window"))?;
            let locator_end = locator_at
                .checked_add(20)
                .ok_or(Error::InvalidArchive("ZIP64 locator bounds overflow"))?;
            let locator = tail
                .get(locator_at..locator_end)
                .ok_or(Error::InvalidArchive("ZIP64 locator is missing"))?;
            if read_u32(locator, 0)? != ZIP64_LOCATOR_SIGNATURE {
                return Err(Error::InvalidArchive("ZIP64 locator is missing"));
            }
            if read_u32(locator, 4)? != 0 || read_u32(locator, 16)? != 1 {
                return Err(Error::Unsupported("multi-disk ZIP64 archive"));
            }
            let zip64_offset = read_u64(locator, 8)?;
            let minimum_end = zip64_offset
                .checked_add(56)
                .ok_or(Error::InvalidArchive("ZIP64 end record offset overflow"))?;
            if minimum_end > locator_offset || minimum_end > self.file_len {
                return Err(Error::InvalidArchive(
                    "ZIP64 end record offset is outside archive bounds",
                ));
            }
            return Ok(Phase::Zip64 {
                start: zip64_offset,
                end_offset: locator_offset,
                classic,
                target_len: 12,
                bytes: Vec::with_capacity(56),
            });
        }
        self.begin_directory(
            cd_offset32 as u64,
            cd_size32 as u64,
            total_entries as u64,
            eocd_offset,
        )
    }

    fn begin_directory(
        &self,
        offset: u64,
        size: u64,
        count: u64,
        end_record_offset: u64,
    ) -> Result<Phase> {
        if count > self.limits.max_entries {
            return Err(Error::LimitExceeded("central directory entry count"));
        }
        if size > self.limits.max_central_directory_bytes {
            return Err(Error::LimitExceeded("central directory byte size"));
        }
        let end = offset
            .checked_add(size)
            .ok_or(Error::InvalidArchive("central directory bounds overflow"))?;
        if end != end_record_offset || end > self.file_len {
            return Err(Error::InvalidArchive(
                "central directory bounds do not match end record",
            ));
        }
        let capacity = usize::try_from(count)
            .map_err(|_| Error::LimitExceeded("central directory entry count"))?;
        if size == 0 {
            if count != 0 {
                return Err(Error::InvalidArchive(
                    "empty central directory has nonzero entry count",
                ));
            }
            return Ok(Phase::Complete(ArchiveIndex {
                entries: Vec::new(),
                central_directory_offset: offset,
                central_directory_size: size,
            }));
        }
        Ok(Phase::Directory {
            start: offset,
            size,
            expected_entries: count,
            received: 0,
            consumed: 0,
            buffer: Vec::new(),
            entries: Vec::with_capacity(capacity.min(4096)),
        })
    }
}

fn request_for(start: u64, target_len: usize, have: usize, kind: RangeKind) -> Option<ReadRequest> {
    if have >= target_len {
        return None;
    }
    Some(ReadRequest {
        offset: start.checked_add(have as u64)?,
        max_len: (target_len - have).min(MAX_METADATA_RESPONSE),
        kind,
    })
}

fn find_eocd(start: u64, tail: &[u8], file_len: u64) -> Result<(u64, &[u8])> {
    if tail.len() < EOCD_MIN_SIZE {
        return Err(Error::InvalidArchive(
            "end record search window is truncated",
        ));
    }
    // An end record whose comment ends exactly at EOF wins. Otherwise the last end record that is
    // anchored to its central directory is accepted, and the bytes after it are ignored: web
    // servers and upload forms append HTML pages, CRLF or NUL bytes to real feeds (45 feeds in
    // the 2026-12 MobilityData corpus), and the zip crate and Java's ZipFile open them.
    let mut trailing_candidate = None;
    for index in (0..=tail.len() - EOCD_MIN_SIZE).rev() {
        if read_u32(tail, index)? != EOCD_SIGNATURE {
            continue;
        }
        let comment_len = read_u16(tail, index + 20)? as usize;
        let end = index
            .checked_add(EOCD_MIN_SIZE)
            .and_then(|n| n.checked_add(comment_len))
            .ok_or(Error::InvalidArchive("end record comment length overflow"))?;
        if end == tail.len()
            && start.checked_add(end as u64) == Some(file_len)
            && plausible_eocd(start, tail, index, file_len)
        {
            return Ok((start + index as u64, &tail[index..index + EOCD_MIN_SIZE]));
        }
        if trailing_candidate.is_none()
            && end < tail.len()
            && anchored_eocd_before_trailing_bytes(start, tail, index, file_len)
        {
            trailing_candidate = Some(index);
        }
    }
    match trailing_candidate {
        Some(index) => Ok((start + index as u64, &tail[index..index + EOCD_MIN_SIZE])),
        None => Err(Error::InvalidArchive("end of central directory not found")),
    }
}

/// Stricter test for an end record followed by bytes that are not its comment. A classic record
/// must describe a non-empty central directory that ends exactly at the record and starts with a
/// central-directory signature when that start is inside the search window; a ZIP64 record must
/// be preceded by its locator. Signature bytes inside appended data rarely satisfy this, and
/// the central-directory and ZIP64 phases validate the chosen record again.
fn anchored_eocd_before_trailing_bytes(
    start: u64,
    tail: &[u8],
    index: usize,
    file_len: u64,
) -> bool {
    if !plausible_eocd(start, tail, index, file_len) {
        return false;
    }
    let locator_signature = index
        .checked_sub(20)
        .and_then(|at| tail.get(at..at + 4))
        .and_then(|bytes| read_u32(bytes, 0).ok())
        == Some(ZIP64_LOCATOR_SIGNATURE);
    if locator_signature {
        return true;
    }
    let eocd = &tail[index..index + EOCD_MIN_SIZE];
    let (Ok(entries), Ok(size), Ok(offset)) =
        (read_u16(eocd, 10), read_u32(eocd, 12), read_u32(eocd, 16))
    else {
        return false;
    };
    let eocd_offset = start + index as u64;
    if entries == 0 || size == 0 || offset as u64 + size as u64 != eocd_offset {
        return false;
    }
    match (offset as u64)
        .checked_sub(start)
        .and_then(|at| usize::try_from(at).ok())
    {
        Some(at) => {
            tail.get(at..at + 4)
                .and_then(|bytes| read_u32(bytes, 0).ok())
                == Some(CENTRAL_SIGNATURE)
        }
        None => true,
    }
}

fn parse_zip64_end(bytes: &[u8], offset: u64) -> Result<(u64, u64, u64, u64, u32, u32)> {
    if bytes.len() < 56 || read_u32(bytes, 0)? != ZIP64_EOCD_SIGNATURE {
        return Err(Error::InvalidArchive("invalid ZIP64 end record"));
    }
    let record_size = read_u64(bytes, 4)?;
    if record_size < 44 || record_size.checked_add(12) != Some(bytes.len() as u64) {
        return Err(Error::InvalidArchive("ZIP64 end record size mismatch"));
    }
    let disk_number = read_u32(bytes, 16)?;
    let cd_disk = read_u32(bytes, 20)?;
    if disk_number != 0 || cd_disk != 0 {
        return Err(Error::Unsupported("multi-disk ZIP64 archive"));
    }
    let entries_on_disk = read_u64(bytes, 24)?;
    let total_entries = read_u64(bytes, 32)?;
    if entries_on_disk != total_entries {
        return Err(Error::Unsupported("multi-disk ZIP64 archive"));
    }
    let cd_size = read_u64(bytes, 40)?;
    let cd_offset = read_u64(bytes, 48)?;
    Ok((
        cd_offset,
        cd_size,
        total_entries,
        offset,
        disk_number,
        cd_disk,
    ))
}

fn validate_end_record_match(
    classic: ClassicEndRecord,
    disk_number: u32,
    cd_disk: u32,
    entries: u64,
    central_size: u64,
    central_offset: u64,
) -> Result<()> {
    if classic.disk_number != u16::MAX && classic.disk_number as u32 != disk_number
        || classic.cd_disk != u16::MAX && classic.cd_disk as u32 != cd_disk
        || classic.entries_on_disk != u16::MAX && classic.entries_on_disk as u64 != entries
        || classic.total_entries != u16::MAX && classic.total_entries as u64 != entries
        || classic.central_size != u32::MAX && classic.central_size as u64 != central_size
        || classic.central_offset != u32::MAX && classic.central_offset as u64 != central_offset
    {
        return Err(Error::InvalidArchive(
            "ZIP64 end record disagrees with classic end record",
        ));
    }
    Ok(())
}

fn parse_central_entry(record: &[u8]) -> Result<EntryInfo> {
    if record.len() < 46 || read_u32(record, 0)? != CENTRAL_SIGNATURE {
        return Err(Error::InvalidArchive("invalid central directory entry"));
    }
    let flags = read_u16(record, 8)?;
    let name_len = read_u16(record, 28)? as usize;
    let extra_len = read_u16(record, 30)? as usize;
    let comment_len = read_u16(record, 32)? as usize;
    let expected_len = 46usize
        .checked_add(name_len)
        .and_then(|n| n.checked_add(extra_len))
        .and_then(|n| n.checked_add(comment_len))
        .ok_or(Error::InvalidArchive(
            "central directory entry size overflow",
        ))?;
    if expected_len != record.len() {
        return Err(Error::InvalidArchive(
            "central directory entry length mismatch",
        ));
    }
    let name_start = 46;
    let extra_start = name_start + name_len;
    let extra_end = extra_start + extra_len;
    let extras = &record[extra_start..extra_end];
    let mut uncompressed = read_u32(record, 24)? as u64;
    let mut compressed = read_u32(record, 20)? as u64;
    let mut local_offset = read_u32(record, 42)? as u64;
    let mut disk_start = read_u16(record, 34)? as u32;
    let needs_usize = uncompressed == u32::MAX as u64;
    let needs_csize = compressed == u32::MAX as u64;
    let needs_offset = local_offset == u32::MAX as u64;
    let needs_disk = disk_start == u16::MAX as u32;
    if needs_usize || needs_csize || needs_offset || needs_disk {
        let zip64 = find_extra(extras, 0x0001)?.ok_or(Error::InvalidArchive(
            "ZIP64 sentinel lacks ZIP64 extra field",
        ))?;
        let mut cursor = 0usize;
        if needs_usize {
            uncompressed = read_u64(zip64, cursor)?;
            cursor += 8;
        }
        if needs_csize {
            compressed = read_u64(zip64, cursor)?;
            cursor += 8;
        }
        if needs_offset {
            local_offset = read_u64(zip64, cursor)?;
            cursor += 8;
        }
        if needs_disk {
            disk_start = read_u32(zip64, cursor)?;
        }
    }
    if disk_start != 0 {
        return Err(Error::Unsupported("multi-disk ZIP entry"));
    }
    Ok(EntryInfo {
        raw_name: record[name_start..name_start + name_len].to_vec(),
        version_made_by: read_u16(record, 4)?,
        version_needed: read_u16(record, 6)?,
        flags,
        method: read_u16(record, 10)?,
        modified_time: read_u16(record, 12)?,
        modified_date: read_u16(record, 14)?,
        crc32: read_u32(record, 16)?,
        compressed_size: compressed,
        uncompressed_size: uncompressed,
        local_header_offset: local_offset,
        external_attributes: read_u32(record, 38)?,
    })
}

fn find_extra(bytes: &[u8], wanted: u16) -> Result<Option<&[u8]>> {
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        if bytes.len() - cursor < 4 {
            return Err(Error::InvalidArchive("truncated extra field header"));
        }
        let tag = read_u16(bytes, cursor)?;
        let size = read_u16(bytes, cursor + 2)? as usize;
        cursor += 4;
        let end = cursor
            .checked_add(size)
            .ok_or(Error::InvalidArchive("extra field size overflow"))?;
        let field = bytes
            .get(cursor..end)
            .ok_or(Error::InvalidArchive("truncated extra field"))?;
        if tag == wanted {
            return Ok(Some(field));
        }
        cursor = end;
    }
    Ok(None)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or(Error::InvalidArchive("truncated ZIP metadata"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or(Error::InvalidArchive("truncated ZIP metadata"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or(Error::InvalidArchive("truncated ZIP metadata"))?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn plausible_eocd(start: u64, tail: &[u8], index: usize, file_len: u64) -> bool {
    let eocd_offset = match start.checked_add(index as u64) {
        Some(offset) => offset,
        None => return false,
    };
    let eocd = match tail.get(index..index + EOCD_MIN_SIZE) {
        Some(record) => record,
        None => return false,
    };
    let disk = match read_u16(eocd, 4) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let cd_disk = match read_u16(eocd, 6) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if (disk != 0 && disk != u16::MAX) || (cd_disk != 0 && cd_disk != u16::MAX) {
        return false;
    }
    let classic = ClassicEndRecord {
        disk_number: disk,
        cd_disk,
        entries_on_disk: match read_u16(eocd, 8) {
            Ok(value) => value,
            Err(_) => return false,
        },
        total_entries: match read_u16(eocd, 10) {
            Ok(value) => value,
            Err(_) => return false,
        },
        central_size: match read_u32(eocd, 12) {
            Ok(value) => value,
            Err(_) => return false,
        },
        central_offset: match read_u32(eocd, 16) {
            Ok(value) => value,
            Err(_) => return false,
        },
    };
    let locator_start = eocd_offset.checked_sub(20);
    let locator_signature = locator_start
        .and_then(|offset| offset.checked_sub(start))
        .and_then(|offset| usize::try_from(offset).ok())
        .and_then(|offset| tail.get(offset..offset.checked_add(4)?))
        .and_then(|bytes| read_u32(bytes, 0).ok())
        == Some(ZIP64_LOCATOR_SIGNATURE);
    let has_sentinel = classic.disk_number == u16::MAX
        || classic.cd_disk == u16::MAX
        || classic.entries_on_disk == u16::MAX
        || classic.total_entries == u16::MAX
        || classic.central_size == u32::MAX
        || classic.central_offset == u32::MAX;
    if locator_signature {
        return true;
    }
    if has_sentinel || classic.entries_on_disk != classic.total_entries {
        return false;
    }
    (classic.central_offset as u64)
        .checked_add(classic.central_size as u64)
        .is_some_and(|end| end <= file_len)
}

pub fn index_source<S: RandomAccessSource>(
    source: &S,
    limits: IndexLimits,
) -> Result<ArchiveIndex> {
    let mut parser = ZipIndexParser::new(source.len(), limits)?;
    while let Some(request) = parser.next_request() {
        let mut buffer = vec![0u8; request.max_len];
        let count = source.read_at(request.offset, &mut buffer)?;
        if count > buffer.len() {
            return Err(Error::InvalidArchive(
                "source returned more metadata than requested",
            ));
        }
        if count == 0 {
            return Err(Error::InvalidArchive(
                "source ended before requested metadata range",
            ));
        }
        parser.provide(request.offset, &buffer[..count])?;
    }
    parser.finish()
}

pub struct ZipArchive<S: RandomAccessSource> {
    source: Arc<S>,
    index: ArchiveIndex,
}

impl<S: RandomAccessSource> ZipArchive<S> {
    pub fn open(source: S) -> Result<Self> {
        Self::open_with_limits(Arc::new(source), IndexLimits::default())
    }

    pub fn open_with_limits(source: Arc<S>, limits: IndexLimits) -> Result<Self> {
        let index = index_source(source.as_ref(), limits)?;
        Ok(Self { source, index })
    }

    pub fn entries(&self) -> &[EntryInfo] {
        self.index.entries()
    }

    /// Bytes before the central directory: the most that entries which do not overlap can hold.
    pub(crate) fn entry_data_len(&self) -> u64 {
        self.index.central_directory_offset
    }

    pub fn open_stored(&self, index: usize) -> Result<StoredEntryReader<S>> {
        let entry = self
            .index
            .entry(index)
            .ok_or(Error::InvalidEntry("entry index is out of range"))?;
        if entry.method != 0 {
            return Err(Error::Unsupported("entry is not stored"));
        }
        self.open_entry(index)
    }

    pub fn open_entry(&self, index: usize) -> Result<EntryReader<S>> {
        let entry = self
            .index
            .entry(index)
            .ok_or(Error::InvalidEntry("entry index is out of range"))?
            .clone();
        if entry.flags & (1 | (1 << 6)) != 0 {
            return Err(Error::Unsupported("encrypted ZIP entry"));
        }
        let method = match entry.method {
            0 => EntryMethod::Stored,
            8 => EntryMethod::Deflated,
            _ => return Err(Error::Unsupported("unsupported ZIP compression method")),
        };
        let (data_offset, local_zip64_hint, diagnostics) =
            prepare_local_entry(self.source.as_ref(), &self.index, &entry)?;
        let data_end = data_offset
            .checked_add(entry.compressed_size)
            .ok_or(Error::InvalidEntry("entry data bounds overflow"))?;
        if data_end > self.source.len() || data_end > self.index.central_directory_offset {
            return Err(Error::InvalidEntry("entry data extends beyond source"));
        }
        if method == EntryMethod::Stored && entry.compressed_size != entry.uncompressed_size {
            return Err(Error::InvalidEntry("stored entry sizes differ"));
        }

        Ok(EntryReader {
            source: Arc::clone(&self.source),
            central_directory_offset: self.index.central_directory_offset,
            entry,
            method,
            data_offset,
            data_end,
            next_compressed_offset: data_offset,
            compressed_remaining: self.index.entries[index].compressed_size,
            input: vec![0; ENTRY_INPUT_BUFFER_SIZE],
            input_start: 0,
            input_end: 0,
            decoder: (method == EntryMethod::Deflated).then(DeflateDecoder::new),
            output_total: 0,
            crc32: Crc32::new(),
            done: false,
            failed: false,
            verified: false,
            local_zip64_hint,
            diagnostics,
        })
    }
}

pub type StoredEntryReader<S> = EntryReader<S>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryDiagnostic {
    LocalCentralMismatch,
    DataDescriptorWidthMismatch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntryVerification {
    pub uncompressed_bytes: u64,
    pub crc32: u32,
    pub diagnostics: Vec<EntryDiagnostic>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryVerificationStatus {
    Unverified,
    Verified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EntryMethod {
    Stored,
    Deflated,
}

pub struct EntryReader<S: RandomAccessSource> {
    source: Arc<S>,
    central_directory_offset: u64,
    entry: EntryInfo,
    method: EntryMethod,
    data_offset: u64,
    data_end: u64,
    next_compressed_offset: u64,
    compressed_remaining: u64,
    input: Vec<u8>,
    input_start: usize,
    input_end: usize,
    decoder: Option<DeflateDecoder>,
    output_total: u64,
    crc32: Crc32,
    done: bool,
    failed: bool,
    verified: bool,
    local_zip64_hint: bool,
    diagnostics: Vec<EntryDiagnostic>,
}

impl<S: RandomAccessSource> EntryReader<S> {
    pub fn diagnostics(&self) -> &[EntryDiagnostic] {
        &self.diagnostics
    }

    pub fn bytes_read(&self) -> u64 {
        self.output_total
    }

    pub fn compressed_bytes_read(&self) -> u64 {
        match self.method {
            EntryMethod::Stored => self.output_total,
            EntryMethod::Deflated => self.entry.compressed_size - self.compressed_remaining,
        }
    }

    pub fn verification_status(&self) -> EntryVerificationStatus {
        if self.verified {
            EntryVerificationStatus::Verified
        } else {
            EntryVerificationStatus::Unverified
        }
    }

    /// Consume any unread payload, then validate its size, CRC and data descriptor.
    pub fn finish(&mut self) -> Result<EntryVerification> {
        if self.verified {
            return Ok(EntryVerification {
                uncompressed_bytes: self.output_total,
                crc32: self.crc32.finalize(),
                diagnostics: self.diagnostics.clone(),
            });
        }
        let mut scratch = [0u8; ENTRY_INPUT_BUFFER_SIZE];
        while self.read_chunk(&mut scratch)? != 0 {}
        if !self.done {
            return Err(Error::InvalidEntry("entry did not reach its end"));
        }
        if self.output_total != self.entry.uncompressed_size {
            return Err(Error::InvalidEntry(
                "uncompressed size differs from central directory",
            ));
        }
        let crc32 = self.crc32.finalize();
        if crc32 != self.entry.crc32 {
            return Err(Error::InvalidEntry("entry CRC32 mismatch"));
        }
        if self.entry.flags & (1 << 3) != 0 {
            self.validate_data_descriptor()?;
        }
        self.verified = true;
        Ok(EntryVerification {
            uncompressed_bytes: self.output_total,
            crc32,
            diagnostics: self.diagnostics.clone(),
        })
    }

    pub fn read_chunk(&mut self, buffer: &mut [u8]) -> Result<usize> {
        if self.failed {
            return Err(Error::InvalidEntry("entry reader is in a failed state"));
        }
        if buffer.is_empty() || self.done {
            return Ok(0);
        }
        let result = match self.method {
            EntryMethod::Stored => self.read_stored(buffer),
            EntryMethod::Deflated => self.read_deflated(buffer),
        };
        if result.is_err() {
            self.failed = true;
        }
        result
    }

    fn read_stored(&mut self, buffer: &mut [u8]) -> Result<usize> {
        let remaining = self
            .entry
            .uncompressed_size
            .saturating_sub(self.output_total);
        if remaining == 0 {
            self.done = true;
            return Ok(0);
        }
        let wanted = buffer
            .len()
            .min(remaining.min(MAX_METADATA_RESPONSE as u64) as usize);
        let offset = self
            .data_offset
            .checked_add(self.output_total)
            .ok_or(Error::InvalidEntry("stored entry offset overflow"))?;
        let count = self.source.read_at(offset, &mut buffer[..wanted])?;
        if count > wanted {
            self.failed = true;
            return Err(Error::InvalidEntry(
                "random-access source returned an invalid byte count",
            ));
        }
        if count == 0 {
            self.failed = true;
            return Err(Error::InvalidEntry(
                "stored entry ended before its declared size",
            ));
        }
        self.output_total = self
            .output_total
            .checked_add(count as u64)
            .ok_or(Error::LimitExceeded("entry output byte counter"))?;
        self.crc32.update(&buffer[..count]);
        if self.output_total == self.entry.uncompressed_size {
            self.done = true;
        }
        Ok(count)
    }

    fn read_deflated(&mut self, buffer: &mut [u8]) -> Result<usize> {
        let remaining = self
            .entry
            .uncompressed_size
            .saturating_sub(self.output_total);
        let allowed = buffer
            .len()
            .min(remaining.min(MAX_METADATA_RESPONSE as u64) as usize);
        let mut overflow = [0u8; 1];
        let (target, capacity) = if allowed == 0 {
            (&mut overflow[..], 1)
        } else {
            (&mut buffer[..allowed], allowed)
        };

        loop {
            if self.input_start == self.input_end && self.compressed_remaining > 0 {
                self.refill_input()?;
            }
            let input_is_final = self.compressed_remaining == 0;
            let result = self
                .decoder
                .as_mut()
                .expect("deflated entries have a decoder")
                .process(
                    &self.input[self.input_start..self.input_end],
                    &mut target[..capacity],
                    input_is_final,
                )
                .map_err(|error| match error {
                    Error::InvalidDeflate(kind) => Error::InvalidEntryDeflate(kind),
                    other => other,
                })?;
            self.input_start = self
                .input_start
                .checked_add(result.input_consumed)
                .ok_or(Error::LimitExceeded("compressed input cursor"))?;
            if result.output_written > allowed {
                self.failed = true;
                return Err(Error::InvalidEntry(
                    "uncompressed data exceeds central directory size",
                ));
            }
            if result.output_written > 0 {
                self.output_total = self
                    .output_total
                    .checked_add(result.output_written as u64)
                    .ok_or(Error::LimitExceeded("entry output byte counter"))?;
                self.crc32.update(&target[..result.output_written]);
            }

            match result.status {
                DeflateStatus::NeedInput => {
                    if self.input_start != self.input_end || self.compressed_remaining == 0 {
                        self.failed = true;
                        return Err(Error::InvalidEntry(
                            "DEFLATE decoder requested unavailable input",
                        ));
                    }
                }
                DeflateStatus::NeedOutput => {
                    if allowed == 0 {
                        self.failed = true;
                        return Err(Error::InvalidEntry(
                            "uncompressed data exceeds central directory size",
                        ));
                    }
                    return Ok(result.output_written);
                }
                DeflateStatus::BlockBoundary => {
                    if result.output_written > 0 {
                        return Ok(result.output_written);
                    }
                }
                DeflateStatus::Done => {
                    let byte_end =
                        result.bit_position / 8 + u64::from(result.bit_position % 8 != 0);
                    if self.input_start != self.input_end
                        || self.compressed_remaining != 0
                        || byte_end != self.entry.compressed_size
                    {
                        self.failed = true;
                        return Err(Error::InvalidEntry(
                            "DEFLATE stream does not match compressed size",
                        ));
                    }
                    self.done = true;
                    return Ok(result.output_written);
                }
            }
            if result.output_written > 0 {
                return Ok(result.output_written);
            }
        }
    }

    fn refill_input(&mut self) -> Result<()> {
        let wanted = self
            .input
            .len()
            .min(self.compressed_remaining.min(usize::MAX as u64) as usize);
        let count = self
            .source
            .read_at(self.next_compressed_offset, &mut self.input[..wanted])?;
        if count > wanted {
            self.failed = true;
            return Err(Error::InvalidEntry(
                "random-access source returned an invalid byte count",
            ));
        }
        if count == 0 {
            self.failed = true;
            return Err(Error::InvalidEntry("compressed entry data ended early"));
        }
        self.next_compressed_offset = self
            .next_compressed_offset
            .checked_add(count as u64)
            .ok_or(Error::InvalidEntry("compressed entry offset overflow"))?;
        self.compressed_remaining -= count as u64;
        self.input_start = 0;
        self.input_end = count;
        Ok(())
    }

    fn validate_data_descriptor(&mut self) -> Result<()> {
        let available = self.central_directory_offset.saturating_sub(self.data_end);
        let count = available.min(24) as usize;
        if count < 12 {
            return Err(Error::InvalidEntry("truncated data descriptor"));
        }
        let mut bytes = vec![0u8; count];
        read_exact_at(self.source.as_ref(), self.data_end, &mut bytes)
            .map_err(|_| Error::InvalidEntry("truncated data descriptor"))?;

        let widths = if self.local_zip64_hint {
            [true, false]
        } else {
            [false, true]
        };
        for zip64 in widths {
            for signed in [true, false] {
                if descriptor_matches(&bytes, signed, zip64, &self.entry) {
                    if zip64 != self.local_zip64_hint {
                        self.diagnostics
                            .push(EntryDiagnostic::DataDescriptorWidthMismatch);
                    }
                    return Ok(());
                }
            }
        }
        Err(Error::InvalidEntry(
            "data descriptor does not match central directory",
        ))
    }
}

impl<S: RandomAccessSource> io::Read for EntryReader<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.read_chunk(buffer)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

fn prepare_local_entry<S: RandomAccessSource>(
    source: &S,
    index: &ArchiveIndex,
    entry: &EntryInfo,
) -> Result<(u64, bool, Vec<EntryDiagnostic>)> {
    let local_end = entry
        .local_header_offset
        .checked_add(30)
        .ok_or(Error::InvalidEntry("local header bounds overflow"))?;
    if local_end > index.central_directory_offset || local_end > source.len() {
        return Err(Error::InvalidEntry(
            "local header overlaps the central directory",
        ));
    }
    let mut local = [0u8; 30];
    read_exact_at(source, entry.local_header_offset, &mut local)
        .map_err(|_| Error::InvalidEntry("truncated local header"))?;
    if read_u32(&local, 0)? != LOCAL_SIGNATURE {
        return Err(Error::InvalidEntry("invalid local header signature"));
    }
    let local_flags = read_u16(&local, 6)?;
    let local_method = read_u16(&local, 8)?;
    let local_crc = read_u32(&local, 14)?;
    let local_compressed32 = read_u32(&local, 18)?;
    let local_uncompressed32 = read_u32(&local, 22)?;
    let name_len = read_u16(&local, 26)? as usize;
    let extra_len = read_u16(&local, 28)? as usize;
    let metadata_len = name_len
        .checked_add(extra_len)
        .ok_or(Error::InvalidEntry("local header metadata length overflow"))?;
    let metadata_end = local_end
        .checked_add(metadata_len as u64)
        .ok_or(Error::InvalidEntry("local header bounds overflow"))?;
    if metadata_end > index.central_directory_offset || metadata_end > source.len() {
        return Err(Error::InvalidEntry(
            "local header metadata overlaps the central directory",
        ));
    }
    let mut metadata = vec![0u8; metadata_len];
    read_exact_at(source, local_end, &mut metadata)
        .map_err(|_| Error::InvalidEntry("truncated local header metadata"))?;
    let local_name = &metadata[..name_len];
    let local_extra = &metadata[name_len..];
    let local_zip64 = find_extra(local_extra, 0x0001)?.is_some();

    let mut diagnostics = Vec::new();
    let mut mismatch = local_flags != entry.flags
        || local_method != entry.method
        || local_name != entry.raw_name.as_slice();

    if entry.flags & (1 << 3) == 0 {
        let (local_uncompressed, local_compressed) =
            parse_local_sizes(local_extra, local_uncompressed32, local_compressed32)?;
        mismatch |= local_crc != entry.crc32
            || local_compressed != entry.compressed_size
            || local_uncompressed != entry.uncompressed_size;
    } else {
        mismatch |= (local_crc != 0 && local_crc != entry.crc32)
            || (local_compressed32 != 0
                && local_compressed32 != u32::MAX
                && local_compressed32 as u64 != entry.compressed_size)
            || (local_uncompressed32 != 0
                && local_uncompressed32 != u32::MAX
                && local_uncompressed32 as u64 != entry.uncompressed_size);
    }
    if mismatch {
        diagnostics.push(EntryDiagnostic::LocalCentralMismatch);
    }

    Ok((metadata_end, local_zip64, diagnostics))
}

fn parse_local_sizes(extras: &[u8], uncompressed32: u32, compressed32: u32) -> Result<(u64, u64)> {
    let mut uncompressed = uncompressed32 as u64;
    let mut compressed = compressed32 as u64;
    if uncompressed32 == u32::MAX || compressed32 == u32::MAX {
        let zip64 = find_extra(extras, 0x0001)?.ok_or(Error::InvalidEntry(
            "local ZIP64 size sentinel lacks ZIP64 extra field",
        ))?;
        let mut cursor = 0;
        if uncompressed32 == u32::MAX {
            uncompressed = read_u64(zip64, cursor)?;
            cursor += 8;
        }
        if compressed32 == u32::MAX {
            compressed = read_u64(zip64, cursor)?;
        }
    }
    Ok((uncompressed, compressed))
}

fn descriptor_matches(bytes: &[u8], signed: bool, zip64: bool, entry: &EntryInfo) -> bool {
    let prefix = if signed { 4 } else { 0 };
    let size_bytes = if zip64 { 8 } else { 4 };
    let needed = prefix + 4 + size_bytes * 2;
    if bytes.len() < needed
        || (signed && read_u32(bytes, 0).ok() != Some(DATA_DESCRIPTOR_SIGNATURE))
    {
        return false;
    }
    let crc_offset = prefix;
    let compressed_offset = crc_offset + 4;
    let uncompressed_offset = compressed_offset + size_bytes;
    let crc = match read_u32(bytes, crc_offset) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let compressed = if zip64 {
        read_u64(bytes, compressed_offset).ok()
    } else {
        read_u32(bytes, compressed_offset).ok().map(u64::from)
    };
    let uncompressed = if zip64 {
        read_u64(bytes, uncompressed_offset).ok()
    } else {
        read_u32(bytes, uncompressed_offset).ok().map(u64::from)
    };
    crc == entry.crc32
        && compressed == Some(entry.compressed_size)
        && uncompressed == Some(entry.uncompressed_size)
}

fn read_exact_at<S: RandomAccessSource>(
    source: &S,
    mut offset: u64,
    mut buffer: &mut [u8],
) -> Result<()> {
    while !buffer.is_empty() {
        let count = source.read_at(offset, buffer)?;
        if count > buffer.len() {
            return Err(Error::InvalidEntry(
                "random-access source returned an invalid byte count",
            ));
        }
        if count == 0 {
            return Err(Error::InvalidEntry("truncated local header"));
        }
        offset = offset
            .checked_add(count as u64)
            .ok_or(Error::InvalidEntry("local header offset overflow"))?;
        buffer = &mut buffer[count..];
    }
    Ok(())
}
