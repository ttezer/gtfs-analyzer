#![forbid(unsafe_code)]

use crc32fast::Hasher as Crc32;
use flate2::read::DeflateDecoder as MinizDecoder;
use gtfszip::{FileSource, RandomAccessSource, ZipArchive as GtfsArchive};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use zip::{CompressionMethod, ZipArchive};

const INPUT_BUFFER_SIZE: usize = 64 * 1024;
const MAX_OUTPUT_CHUNK: usize = 8 * 1024;

struct EntryRange {
    index: usize,
    name: String,
    method_code: u16,
    start: u64,
    compressed_size: u64,
    uncompressed_size: u64,
    crc32: u32,
}

struct DecodedDigest {
    bytes: u64,
    crc32: u32,
    sha256: String,
    diagnostics: Vec<String>,
}

struct ChunkSizes {
    state: u64,
}

struct FragmentedReader<R> {
    inner: R,
    chunks: ChunkSizes,
}

struct FragmentedFileSource {
    file: FileSource,
    chunks: Mutex<ChunkSizes>,
}

impl FragmentedFileSource {
    fn open(path: &Path, seed: u64) -> io::Result<Self> {
        Ok(Self {
            file: FileSource::open(path)?,
            chunks: Mutex::new(ChunkSizes::new(seed)),
        })
    }
}

impl RandomAccessSource for FragmentedFileSource {
    fn len(&self) -> u64 {
        self.file.len()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let limit = buffer.len().min(
            self.chunks
                .lock()
                .map_err(|_| io::Error::other("fragment source lock poisoned"))?
                .next(),
        );
        self.file.read_at(offset, &mut buffer[..limit])
    }
}

impl<R: Read> Read for FragmentedReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let count = buffer.len().min(self.chunks.next());
        self.inner.read(&mut buffer[..count])
    }
}

impl ChunkSizes {
    fn new(seed: u64) -> Self {
        Self { state: seed.max(1) }
    }

    fn next(&mut self) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state as usize % MAX_OUTPUT_CHUNK) + 1
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let corpus = PathBuf::from(
        args.next()
            .ok_or("usage: verify_corpus CORPUS_DIR RECORD.jsonl")?,
    );
    let record_path = PathBuf::from(
        args.next()
            .ok_or("usage: verify_corpus CORPUS_DIR RECORD.jsonl")?,
    );
    if args.next().is_some() {
        return Err("usage: verify_corpus CORPUS_DIR RECORD.jsonl".into());
    }

    let mut archives = if corpus.is_file() {
        vec![corpus.clone()]
    } else {
        fs::read_dir(&corpus)?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|value| value.to_str()) == Some("zip"))
            .collect::<Vec<_>>()
    };
    archives.sort();

    if let Some(parent) = record_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut record = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&record_path)?;

    let mut archive_count = 0usize;
    let mut skipped_archives = 0usize;
    let mut deflate_entries = 0usize;
    let mut stored_entries = 0usize;
    let mut mismatches = 0usize;
    let mut central_crc_mismatches = 0usize;

    for archive_path in archives {
        let entries = match collect_supported_entries(&archive_path) {
            Ok(entries) => entries,
            Err(error) => {
                skipped_archives += 1;
                writeln!(
                    record,
                    "{}",
                    json!({
                        "kind": "archive_skipped",
                        "archive_file": file_name(&archive_path),
                        "reason": error.to_string(),
                    })
                )?;
                continue;
            }
        };
        archive_count += 1;
        let gtfs_archive = GtfsArchive::open(FragmentedFileSource::open(
            &archive_path,
            seed_for(file_name(&archive_path), "archive-source"),
        )?)?;

        for entry in entries {
            match entry.method_code {
                0 => stored_entries += 1,
                8 => deflate_entries += 1,
                _ => unreachable!("collector filters unsupported methods"),
            }
            let seed = seed_for(file_name(&archive_path), &entry.name);
            let reference = decode_miniz(&archive_path, &entry, seed)?;
            let candidate = decode_gtfszip(&gtfs_archive, &entry, seed)?;
            let bytes_match = reference.bytes == candidate.bytes;
            let crc_match = reference.crc32 == candidate.crc32;
            let sha256_match = reference.sha256 == candidate.sha256;
            let central_crc_match =
                reference.crc32 == entry.crc32 && candidate.crc32 == entry.crc32;
            if !(bytes_match && crc_match && sha256_match) {
                mismatches += 1;
            }
            if !central_crc_match {
                central_crc_mismatches += 1;
            }

            writeln!(
                record,
                "{}",
                json!({
                    "kind": if entry.method_code == 0 { "stored_entry" } else { "deflate_entry" },
                    "method_code": entry.method_code,
                    "archive_file": file_name(&archive_path),
                    "entry": entry.name,
                    "compressed_bytes": entry.compressed_size,
                    "expected_uncompressed_bytes": entry.uncompressed_size,
                    "decoded_bytes": reference.bytes,
                    "reference_crc32": format!("{:08x}", reference.crc32),
                    "candidate_crc32": format!("{:08x}", candidate.crc32),
                    "central_crc32": format!("{:08x}", entry.crc32),
                    "reference_sha256": reference.sha256,
                    "candidate_sha256": candidate.sha256,
                    "bytes_match": bytes_match,
                    "crc_match": crc_match,
                    "sha256_match": sha256_match,
                    "central_crc_match": central_crc_match,
                    "candidate_diagnostics": candidate.diagnostics,
                    "random_input_chunks": "1..8192 bytes, deterministic per archive source",
                    "random_output_chunks": "1..8192 bytes, deterministic per entry",
                })
            )?;

            if !bytes_match || reference.bytes != entry.uncompressed_size {
                eprintln!(
                    "mismatch or size error: {}#{} (miniz={}, gtfszip={}, expected={})",
                    file_name(&archive_path),
                    entry.name,
                    reference.bytes,
                    candidate.bytes,
                    entry.uncompressed_size
                );
            }
        }
    }

    let summary = json!({
        "kind": "summary",
        "corpus_directory": corpus.file_name().and_then(|name| name.to_str()).unwrap_or("corpus"),
        "archives_checked": archive_count,
        "archives_skipped": skipped_archives,
        "deflate_entries_checked": deflate_entries,
        "stored_entries_checked": stored_entries,
        "entries_checked": deflate_entries + stored_entries,
        "decoder_mismatches": mismatches,
        "central_crc_mismatches": central_crc_mismatches,
        "input_chunk_bytes": format!("1..={MAX_OUTPUT_CHUNK}"),
        "output_chunk_bytes": format!("1..={MAX_OUTPUT_CHUNK}"),
    });
    writeln!(record, "{summary}")?;
    println!("{summary}");

    if mismatches > 0 {
        return Err(format!("{mismatches} DEFLATE output mismatch(es)").into());
    }
    Ok(())
}

fn collect_supported_entries(path: &Path) -> Result<Vec<EntryRange>, Box<dyn std::error::Error>> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let method_code = match entry.compression() {
            CompressionMethod::Stored => 0,
            CompressionMethod::Deflated => 8,
            _ => continue,
        };
        entries.push(EntryRange {
            index,
            name: entry.name()?.into_owned(),
            method_code,
            start: entry.data_start().ok_or("entry has no data offset")?,
            compressed_size: entry.compressed_size(),
            uncompressed_size: entry.size(),
            crc32: entry.crc32(),
        });
    }
    Ok(entries)
}

fn decode_miniz(
    path: &Path,
    entry: &EntryRange,
    seed: u64,
) -> Result<DecodedDigest, Box<dyn std::error::Error>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(entry.start))?;
    let limited = (&mut file).take(entry.compressed_size);
    let fragmented = FragmentedReader {
        inner: limited,
        chunks: ChunkSizes::new(seed ^ 0x9e3779b97f4a7c15),
    };
    let mut decoder = if entry.method_code == 8 {
        Box::new(MinizDecoder::new_with_buf(
            fragmented,
            vec![0u8; INPUT_BUFFER_SIZE],
        )) as Box<dyn Read>
    } else {
        Box::new(fragmented) as Box<dyn Read>
    };
    let mut output = vec![0u8; MAX_OUTPUT_CHUNK];
    let mut chunks = ChunkSizes::new(seed);
    let mut hasher = Sha256::new();
    let mut crc = Crc32::new();
    let mut bytes = 0u64;

    loop {
        let capacity = chunks.next();
        let count = decoder.read(&mut output[..capacity])?;
        if count == 0 {
            break;
        }
        bytes = bytes
            .checked_add(count as u64)
            .ok_or("decoded byte counter overflow")?;
        hasher.update(&output[..count]);
        crc.update(&output[..count]);
    }

    if bytes != entry.uncompressed_size {
        return Err(format!(
            "miniz output size mismatch for {}: got {bytes}, expected {}",
            entry.name, entry.uncompressed_size
        )
        .into());
    }
    Ok(DecodedDigest {
        bytes,
        crc32: crc.finalize(),
        sha256: format!("{:x}", hasher.finalize()),
        diagnostics: Vec::new(),
    })
}

fn decode_gtfszip(
    archive: &GtfsArchive<FragmentedFileSource>,
    entry: &EntryRange,
    seed: u64,
) -> Result<DecodedDigest, Box<dyn std::error::Error>> {
    let mut reader = archive.open_entry(entry.index)?;
    let mut output = vec![0u8; MAX_OUTPUT_CHUNK];
    let mut chunks = ChunkSizes::new(seed);
    let mut hasher = Sha256::new();
    let mut crc = Crc32::new();
    let mut bytes = 0u64;

    loop {
        let capacity = chunks.next();
        let count = reader.read_chunk(&mut output[..capacity])?;
        if count == 0 {
            break;
        }
        bytes = bytes
            .checked_add(count as u64)
            .ok_or("decoded byte counter overflow")?;
        hasher.update(&output[..count]);
        crc.update(&output[..count]);
    }
    let verification = reader.finish()?;

    if bytes != entry.uncompressed_size || verification.uncompressed_bytes != bytes {
        return Err(format!(
            "gtfszip output size mismatch for {}: got {bytes}, expected {}",
            entry.name, entry.uncompressed_size
        )
        .into());
    }
    if verification.crc32 != crc.finalize() {
        return Err(format!("gtfszip CRC mismatch for {}", entry.name).into());
    }
    Ok(DecodedDigest {
        bytes,
        crc32: verification.crc32,
        sha256: format!("{:x}", hasher.finalize()),
        diagnostics: verification
            .diagnostics
            .iter()
            .map(|diagnostic| format!("{diagnostic:?}"))
            .collect(),
    })
}

fn seed_for(archive: &str, entry: &str) -> u64 {
    let mut seed = 0xcbf29ce484222325u64;
    for byte in archive
        .bytes()
        .chain([0].iter().copied())
        .chain(entry.bytes())
    {
        seed ^= byte as u64;
        seed = seed.wrapping_mul(0x100000001b3);
    }
    seed
}

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("unknown")
}
