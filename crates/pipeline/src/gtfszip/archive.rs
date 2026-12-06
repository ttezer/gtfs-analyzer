use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};

use super::{DuplicateCopy, DuplicateGroup, PrepareError};

#[derive(Clone)]
pub(super) struct CentralRecord {
    index: usize,
    raw_name: Vec<u8>,
    name: String,
    size: u64,
    compressed_size: u64,
    crc32: u32,
    central_bytes: Vec<u8>,
    local_range: std::ops::Range<usize>,
    zip64_offset_position: Option<usize>,
}

pub(super) fn invalid_archive(message: &'static str) -> zip::result::ZipError {
    zip::result::ZipError::InvalidArchive(Cow::Borrowed(message))
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(offset..offset.checked_add(8)?)?.try_into().ok()?))
}

pub(super) fn central_directory_records(
    bytes: &[u8],
    archive_offset: u64,
) -> Result<Vec<CentralRecord>, PrepareError> {
    let eocd = find_eocd(bytes).ok_or_else(|| invalid_archive("end of central directory not found"))?;
    let count16 = u16_at(bytes, eocd + 10).ok_or_else(|| invalid_archive("truncated end record"))?;
    let size32 = u32_at(bytes, eocd + 12).ok_or_else(|| invalid_archive("truncated end record"))?;
    let offset32 = u32_at(bytes, eocd + 16).ok_or_else(|| invalid_archive("truncated end record"))?;
    let (count, central_size, central_start) = if count16 == u16::MAX
        || size32 == u32::MAX
        || offset32 == u32::MAX
    {
        let locator = eocd
            .checked_sub(20)
            .filter(|&position| u32_at(bytes, position) == Some(0x0706_4b50))
            .ok_or_else(|| invalid_archive("ZIP64 locator not found"))?;
        let zip64_offset = u64_at(bytes, locator + 8)
            .and_then(|value| value.checked_add(archive_offset))
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| invalid_archive("invalid ZIP64 end offset"))?;
        if u32_at(bytes, zip64_offset) != Some(0x0606_4b50) {
            return Err(invalid_archive("ZIP64 end record not found").into());
        }
        let count = u64_at(bytes, zip64_offset + 32)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| invalid_archive("invalid ZIP64 entry count"))?;
        let size = u64_at(bytes, zip64_offset + 40)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| invalid_archive("invalid ZIP64 directory size"))?;
        let start = u64_at(bytes, zip64_offset + 48)
            .and_then(|value| value.checked_add(archive_offset))
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| invalid_archive("invalid ZIP64 directory offset"))?;
        (count, size, start)
    } else {
        let count = usize::from(count16);
        let size = usize::try_from(size32).map_err(|_| invalid_archive("directory too large"))?;
        let start = u64::from(offset32)
            .checked_add(archive_offset)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| invalid_archive("invalid directory offset"))?;
        (count, size, start)
    };
    if count > 100_000 {
        return Err(PrepareError::EntryLimit);
    }
    let directory_end = central_start
        .checked_add(central_size)
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| invalid_archive("central directory outside archive"))?;
    let mut records = Vec::with_capacity(count);
    let mut cursor = central_start;
    let mut metadata_bytes = 0usize;
    for index in 0..count {
        if u32_at(bytes, cursor) != Some(0x0201_4b50) {
            return Err(invalid_archive("central directory record signature not found").into());
        }
        let name_len = usize::from(u16_at(bytes, cursor + 28).ok_or_else(|| invalid_archive("truncated central record"))?);
        let extra_len = usize::from(u16_at(bytes, cursor + 30).ok_or_else(|| invalid_archive("truncated central record"))?);
        let comment_len = usize::from(u16_at(bytes, cursor + 32).ok_or_else(|| invalid_archive("truncated central record"))?);
        let record_len = 46usize
            .checked_add(name_len)
            .and_then(|value| value.checked_add(extra_len))
            .and_then(|value| value.checked_add(comment_len))
            .ok_or_else(|| invalid_archive("central record length overflow"))?;
        let end = cursor
            .checked_add(record_len)
            .filter(|&end| end <= directory_end)
            .ok_or_else(|| invalid_archive("central record outside directory"))?;
        let raw_name = bytes[cursor + 46..cursor + 46 + name_len].to_vec();
        metadata_bytes = metadata_bytes.saturating_add(name_len);
        if metadata_bytes > 16 * 1024 * 1024 {
            return Err(PrepareError::MetadataLimit);
        }
        let extra_start = cursor + 46 + name_len;
        let size32 = u32_at(bytes, cursor + 24).ok_or_else(|| invalid_archive("truncated central record"))?;
        let compressed32 = u32_at(bytes, cursor + 20).ok_or_else(|| invalid_archive("truncated central record"))?;
        let local32 = u32_at(bytes, cursor + 42).ok_or_else(|| invalid_archive("truncated central record"))?;
        let (size, compressed_size, local_header_offset, zip64_offset_position) = parse_zip64_extra(
            &bytes[extra_start..extra_start + extra_len],
            size32,
            compressed32,
            local32,
        )?;
        let local_start = local_header_offset
            .checked_add(archive_offset)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| invalid_archive("invalid local header offset"))?;
        let local_range = local_record_range(bytes, local_start, compressed_size)?;
        records.push(CentralRecord {
            index,
            raw_name: raw_name.clone(),
            name: String::from_utf8_lossy(&raw_name).into_owned(),
            size,
            compressed_size,
            crc32: u32_at(bytes, cursor + 16).ok_or_else(|| invalid_archive("truncated central record"))?,
            central_bytes: bytes[cursor..end].to_vec(),
            local_range,
            zip64_offset_position,
        });
        cursor = end;
    }
    if cursor > directory_end {
        return Err(invalid_archive("central directory length mismatch").into());
    }
    Ok(records)
}

fn find_eocd(bytes: &[u8]) -> Option<usize> {
    let min_start = bytes.len().saturating_sub(22 + u16::MAX as usize);
    (min_start..=bytes.len().saturating_sub(22))
        .rev()
        .find(|&offset| {
            u32_at(bytes, offset) == Some(0x0605_4b50)
                && u16_at(bytes, offset + 20)
                    .is_some_and(|comment_len| offset + 22 + usize::from(comment_len) == bytes.len())
        })
}

fn parse_zip64_extra(
    extra: &[u8],
    size32: u32,
    compressed32: u32,
    local32: u32,
) -> Result<(u64, u64, u64, Option<usize>), zip::result::ZipError> {
    let (mut size, mut compressed, mut local) = (
        u64::from(size32),
        u64::from(compressed32),
        u64::from(local32),
    );
    let needs_zip64 = size32 == u32::MAX || compressed32 == u32::MAX || local32 == u32::MAX;
    let mut cursor = 0usize;
    let mut offset_position = None;
    while cursor + 4 <= extra.len() {
        let tag = u16_at(extra, cursor).ok_or_else(|| invalid_archive("truncated ZIP extra field"))?;
        let len = usize::from(u16_at(extra, cursor + 2).ok_or_else(|| invalid_archive("truncated ZIP extra field"))?);
        let start = cursor + 4;
        let end = start.checked_add(len).filter(|&end| end <= extra.len())
            .ok_or_else(|| invalid_archive("ZIP extra field outside record"))?;
        if tag == 0x0001 && needs_zip64 {
            let mut data = start;
            if size32 == u32::MAX {
                size = u64_at(extra, data).ok_or_else(|| invalid_archive("truncated ZIP64 size"))?;
                data += 8;
            }
            if compressed32 == u32::MAX {
                compressed = u64_at(extra, data).ok_or_else(|| invalid_archive("truncated ZIP64 compressed size"))?;
                data += 8;
            }
            if local32 == u32::MAX {
                local = u64_at(extra, data).ok_or_else(|| invalid_archive("truncated ZIP64 offset"))?;
                offset_position = Some(data);
            }
            return Ok((size, compressed, local, offset_position));
        }
        cursor = end;
    }
    if needs_zip64 {
        return Err(invalid_archive("required ZIP64 extra field not found"));
    }
    Ok((size, compressed, local, None))
}

fn local_record_range(
    bytes: &[u8],
    local_start: usize,
    compressed_size: u64,
) -> Result<std::ops::Range<usize>, zip::result::ZipError> {
    if u32_at(bytes, local_start) != Some(0x0403_4b50) {
        return Err(invalid_archive("local file header signature not found"));
    }
    let name_len = usize::from(u16_at(bytes, local_start + 26).ok_or_else(|| invalid_archive("truncated local header"))?);
    let extra_len = usize::from(u16_at(bytes, local_start + 28).ok_or_else(|| invalid_archive("truncated local header"))?);
    let data_start = local_start
        .checked_add(30)
        .and_then(|value| value.checked_add(name_len))
        .and_then(|value| value.checked_add(extra_len))
        .ok_or_else(|| invalid_archive("local header length overflow"))?;
    let data_end = data_start
        .checked_add(usize::try_from(compressed_size).map_err(|_| invalid_archive("compressed entry too large"))?)
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| invalid_archive("compressed entry outside archive"))?;
    let flags = u16_at(bytes, local_start + 6).ok_or_else(|| invalid_archive("truncated local header"))?;
    let mut end = data_end;
    if flags & 0x0008 != 0 {
        let descriptor_signature = u32_at(bytes, end) == Some(0x0807_4b50);
        let local_size_zip64 = u32_at(bytes, local_start + 22) == Some(u32::MAX)
            || u32_at(bytes, local_start + 18) == Some(u32::MAX);
        let size_width = if local_size_zip64 { 8 } else { 4 };
        end = end
            .checked_add(if descriptor_signature { 4 } else { 0 })
            .and_then(|value| value.checked_add(4 + 2 * size_width))
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| invalid_archive("data descriptor outside archive"))?;
    }
    Ok(local_start..end)
}

pub(super) fn duplicate_groups(records: &[CentralRecord]) -> Vec<DuplicateGroup> {
    let mut positions: HashMap<&[u8], usize> = HashMap::new();
    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for record in records {
        let Some(&position) = positions.get(record.raw_name.as_slice()) else {
            positions.insert(record.raw_name.as_slice(), groups.len());
            groups.push(DuplicateGroup {
                name: record.name.clone(),
                copies: vec![DuplicateCopy {
                    index: record.index,
                    size: record.size,
                    crc32: record.crc32,
                }],
                identical: true,
            });
            continue;
        };
        groups[position].copies.push(DuplicateCopy {
            index: record.index,
            size: record.size,
            crc32: record.crc32,
        });
    }
    groups.retain(|group| group.copies.len() > 1);
    groups
}

pub(super) fn compare_duplicate_groups(
    bytes: &[u8],
    records: &[CentralRecord],
    mut groups: Vec<DuplicateGroup>,
) -> Result<Vec<DuplicateGroup>, zip::result::ZipError> {
    let by_index: HashMap<usize, &CentralRecord> = records.iter().map(|record| (record.index, record)).collect();
    for group in &mut groups {
        let first = by_index[&group.copies[0].index];
        for copy in group.copies.iter().skip(1) {
            let other = by_index[&copy.index];
            if first.size != other.size || first.crc32 != other.crc32 {
                group.identical = false;
                continue;
            }
            if !compare_entry_contents(bytes, first, other) {
                group.identical = false;
            }
        }
    }
    Ok(groups)
}

fn compare_entry_contents(bytes: &[u8], left: &CentralRecord, right: &CentralRecord) -> bool {
    let (Ok(mut left_archive), Ok(mut right_archive)) =
        (zip::ZipArchive::new(VirtualZip::new(bytes, left)), zip::ZipArchive::new(VirtualZip::new(bytes, right)))
    else {
        return false;
    };
    let (Ok(left_file), Ok(right_file)) = (left_archive.by_index(0), right_archive.by_index(0)) else {
        return false;
    };
    let limits = crate::decompress_guard::DEFAULT_DECOMPRESSION_LIMITS;
    let mut left_total = 0u64;
    let mut right_total = 0u64;
    let mut left_reader = crate::decompress_guard::GuardedReader::new(
        left_file,
        limits,
        &mut left_total,
        left.compressed_size,
    );
    let mut right_reader = crate::decompress_guard::GuardedReader::new(
        right_file,
        limits,
        &mut right_total,
        right.compressed_size,
    );
    let mut left_buffer = [0u8; 32 * 1024];
    let mut right_buffer = [0u8; 32 * 1024];
    loop {
        let left_len = match left_reader.read(&mut left_buffer) {
            Ok(len) => len,
            Err(_) => return false,
        };
        let right_len = match right_reader.read(&mut right_buffer) {
            Ok(len) => len,
            Err(_) => return false,
        };
        if left_len != right_len || left_buffer[..left_len] != right_buffer[..right_len] {
            return false;
        }
        if left_len == 0 {
            return true;
        }
    }
}

pub(super) fn build_first_copy_archive(
    bytes: &[u8],
    records: &[CentralRecord],
) -> Result<Vec<u8>, zip::result::ZipError> {
    let mut seen: HashSet<&[u8]> = HashSet::with_capacity(records.len());
    let first_copies: Vec<&CentralRecord> = records
        .iter()
        .filter(|record| seen.insert(record.raw_name.as_slice()))
        .collect();
    let local_bytes = first_copies.iter().try_fold(0usize, |sum, record| {
        sum.checked_add(record.local_range.len())
            .ok_or_else(|| invalid_archive("clean archive length overflow"))
    })?;
    let central_bytes = first_copies.iter().try_fold(0usize, |sum, record| {
        sum.checked_add(record.central_bytes.len())
            .ok_or_else(|| invalid_archive("clean central directory overflow"))
    })?;
    let comment = eocd_comment(bytes);
    let reserve = local_bytes
        .checked_add(central_bytes)
        .and_then(|value| value.checked_add(comment.len() + 98))
        .ok_or_else(|| invalid_archive("clean archive length overflow"))?;
    let mut clean = Vec::with_capacity(reserve);
    let mut offsets = Vec::with_capacity(first_copies.len());
    for record in &first_copies {
        offsets.push(u64::try_from(clean.len()).map_err(|_| invalid_archive("clean archive offset overflow"))?);
        clean.extend_from_slice(&bytes[record.local_range.clone()]);
    }
    let central_start = clean.len();
    for (record, &new_offset) in first_copies.iter().zip(&offsets) {
        let mut central = record.central_bytes.clone();
        set_local_offset(&mut central, record.zip64_offset_position, new_offset)?;
        clean.extend_from_slice(&central);
    }
    let central_size = clean.len() - central_start;
    write_end_records(&mut clean, first_copies.len(), central_size, central_start, comment)?;
    Ok(clean)
}

fn set_local_offset(
    central: &mut [u8],
    zip64_offset_position: Option<usize>,
    offset: u64,
) -> Result<(), zip::result::ZipError> {
    let offset32 = u32_at(central, 42).ok_or_else(|| invalid_archive("truncated central record"))?;
    if offset32 == u32::MAX {
        let position = zip64_offset_position
            .map(|position| 46 + usize::from(u16_at(central, 28).unwrap_or_default()) + position)
            .ok_or_else(|| invalid_archive("ZIP64 local offset field not found"))?;
        central
            .get_mut(position..position + 8)
            .ok_or_else(|| invalid_archive("truncated ZIP64 local offset"))?
            .copy_from_slice(&offset.to_le_bytes());
    } else {
        let offset32 = u32::try_from(offset).map_err(|_| invalid_archive("clean archive requires ZIP64 offset"))?;
        central[42..46].copy_from_slice(&offset32.to_le_bytes());
    }
    Ok(())
}

fn eocd_comment(bytes: &[u8]) -> &[u8] {
    find_eocd(bytes)
        .and_then(|eocd| {
            let len = usize::from(u16_at(bytes, eocd + 20)?);
            bytes.get(eocd + 22..eocd + 22 + len)
        })
        .unwrap_or_default()
}

fn write_end_records(
    output: &mut Vec<u8>,
    entries: usize,
    central_size: usize,
    central_offset: usize,
    comment: &[u8],
) -> Result<(), zip::result::ZipError> {
    let count16 = u16::try_from(entries).unwrap_or(u16::MAX);
    let size32 = u32::try_from(central_size).unwrap_or(u32::MAX);
    let offset32 = u32::try_from(central_offset).unwrap_or(u32::MAX);
    if entries >= usize::from(u16::MAX)
        || central_size >= u32::MAX as usize
        || central_offset >= u32::MAX as usize
    {
        let zip64_offset = u64::try_from(output.len()).map_err(|_| invalid_archive("ZIP64 output offset overflow"))?;
        output.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
        output.extend_from_slice(&44u64.to_le_bytes());
        output.extend_from_slice(&45u16.to_le_bytes());
        output.extend_from_slice(&45u16.to_le_bytes());
        output.extend_from_slice(&0u32.to_le_bytes());
        output.extend_from_slice(&0u32.to_le_bytes());
        output.extend_from_slice(&(entries as u64).to_le_bytes());
        output.extend_from_slice(&(entries as u64).to_le_bytes());
        output.extend_from_slice(&(central_size as u64).to_le_bytes());
        output.extend_from_slice(&(central_offset as u64).to_le_bytes());
        output.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
        output.extend_from_slice(&0u32.to_le_bytes());
        output.extend_from_slice(&zip64_offset.to_le_bytes());
        output.extend_from_slice(&1u32.to_le_bytes());
    }
    output.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    output.extend_from_slice(&0u16.to_le_bytes());
    output.extend_from_slice(&0u16.to_le_bytes());
    output.extend_from_slice(&count16.to_le_bytes());
    output.extend_from_slice(&count16.to_le_bytes());
    output.extend_from_slice(&size32.to_le_bytes());
    output.extend_from_slice(&offset32.to_le_bytes());
    let comment_len = u16::try_from(comment.len()).map_err(|_| invalid_archive("ZIP comment too long"))?;
    output.extend_from_slice(&comment_len.to_le_bytes());
    output.extend_from_slice(comment);
    Ok(())
}

struct VirtualZip<'a> {
    source: &'a [u8],
    local: std::ops::Range<usize>,
    central: Vec<u8>,
    end: [u8; 22],
    position: u64,
}

impl<'a> VirtualZip<'a> {
    fn new(source: &'a [u8], record: &CentralRecord) -> Self {
        let mut central = record.central_bytes.clone();
        let local_offset = central.len() as u64;
        let _ = set_local_offset(&mut central, record.zip64_offset_position, local_offset);
        let mut end = [0u8; 22];
        end[0..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
        end[8..10].copy_from_slice(&1u16.to_le_bytes());
        end[10..12].copy_from_slice(&1u16.to_le_bytes());
        end[12..16].copy_from_slice(&(central.len() as u32).to_le_bytes());
        Self {
            source,
            local: record.local_range.clone(),
            central,
            end,
            position: 0,
        }
    }

    fn total_len(&self) -> u64 {
        self.central.len() as u64 + self.local.len() as u64 + self.end.len() as u64
    }
}

impl Read for VirtualZip<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut written = 0usize;
        while written < buffer.len() && self.position < self.total_len() {
            let central_len = self.central.len() as u64;
            let local_len = self.local.len() as u64;
            let (segment_start, source) = if self.position < central_len {
                (0, &self.central[..])
            } else if self.position < central_len + local_len {
                (central_len, &self.source[self.local.clone()])
            } else {
                (central_len + local_len, &self.end[..])
            };
            let in_segment = usize::try_from(self.position - segment_start)
                .map_err(|_| std::io::Error::other("virtual ZIP offset overflow"))?;
            let count = (buffer.len() - written).min(source.len() - in_segment);
            buffer[written..written + count].copy_from_slice(&source[in_segment..in_segment + count]);
            written += count;
            self.position += count as u64;
        }
        Ok(written)
    }
}

impl Seek for VirtualZip<'_> {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        let target = match position {
            SeekFrom::Start(value) => i128::from(value),
            SeekFrom::Current(delta) => i128::from(self.position) + i128::from(delta),
            SeekFrom::End(delta) => i128::from(self.total_len()) + i128::from(delta),
        };
        if target < 0 || target > i128::from(u64::MAX) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid virtual ZIP seek"));
        }
        self.position = target as u64;
        Ok(self.position)
    }
}


#[cfg(test)]
#[path = "tests.rs"]
mod tests;
