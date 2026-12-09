#![forbid(unsafe_code)]

#[path = "../../../src/crc32.rs"]
mod production_crc32;

use crc32fast::Hasher as Crc32;
use flate2::read::DeflateDecoder;
use production_crc32::Crc32 as SoftwareCrc32;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use zip::{CompressionMethod, ZipArchive};

const INPUT_BUFFER_SIZE: usize = 64 * 1024;
const DEFAULT_OUTPUT_BUFFER_SIZE: usize = 64 * 1024;
type CaseSpec = (String, PathBuf, String);
type ParsedArgs = (Vec<CaseSpec>, usize, PathBuf, bool, usize);

#[derive(Clone)]
struct RawEntry {
    name: String,
    start: u64,
    compressed_size: u64,
    uncompressed_size: u64,
    crc32: u32,
    method: CompressionMethod,
}

struct Case {
    label: String,
    archive_path: PathBuf,
    entries: Vec<RawEntry>,
    compressed_sha256: String,
}

struct Sample {
    elapsed_ns: u128,
    output_bytes: u64,
}

#[derive(Clone, Copy)]
enum CrcMode {
    None,
    Fast,
    Software,
}

#[derive(Clone, Copy)]
enum DecoderBackend {
    Miniz,
    Gtfszip,
}

impl DecoderBackend {
    fn label(self) -> &'static str {
        match self {
            Self::Miniz => "flate2::read::DeflateDecoder (miniz_oxide)",
            Self::Gtfszip => "gtfszip::DeflateDecoder",
        }
    }
}

impl CrcMode {
    fn metric(self) -> &'static str {
        match self {
            Self::None => "decode_only",
            Self::Fast => "decode_plus_crc32fast",
            Self::Software => "decode_plus_crc32_software_slice16",
        }
    }
}

enum CrcState {
    None,
    Fast(Crc32),
    Software(SoftwareCrc32),
}

impl CrcState {
    fn new(mode: CrcMode) -> Self {
        match mode {
            CrcMode::None => Self::None,
            CrcMode::Fast => Self::Fast(Crc32::new()),
            CrcMode::Software => Self::Software(SoftwareCrc32::new()),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::None => {}
            Self::Fast(crc) => crc.update(bytes),
            Self::Software(crc) => crc.update(bytes),
        }
    }

    fn finalize(self) -> Option<u32> {
        match self {
            Self::None => None,
            Self::Fast(crc) => Some(crc.finalize()),
            Self::Software(crc) => Some(crc.finalize()),
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (case_specs, repetitions, record_path, compare_gtfszip, output_buffer_size) = parse_args()?;
    if repetitions < 5 {
        return Err("at least five repetitions are required".into());
    }

    let rustc_version = command_output("rustc", &["--version"])?;
    let cpu_model = cpu_model();
    let crate_versions = dependency_versions()?;
    let run_id = format!("{}-{}", unix_time_ns(), std::process::id());
    verify_crc_implementations()?;

    let mut cases = Vec::with_capacity(case_specs.len());
    for (label, archive_path, selector) in case_specs {
        let entries = locate_entries(&archive_path, &selector)?;
        if label == "small_feed_all_entries"
            && (entries.len() <= 10
                || entries
                    .iter()
                    .map(|entry| entry.uncompressed_size)
                    .sum::<u64>()
                    >= 1_000_000)
        {
            return Err(
                "small_feed_all_entries must have >10 entries and <1 MB uncompressed".into(),
            );
        }
        let compressed_sha256 = hash_compressed_ranges(&archive_path, &entries)?;
        cases.push(Case {
            label,
            archive_path,
            entries,
            compressed_sha256,
        });
    }

    let mut records = Vec::new();
    if compare_gtfszip {
        for case in &cases {
            let mut miniz_samples = Vec::with_capacity(repetitions);
            let mut gtfszip_samples = Vec::with_capacity(repetitions);
            for repetition in 0..repetitions {
                let order = if repetition % 2 == 0 {
                    [DecoderBackend::Miniz, DecoderBackend::Gtfszip]
                } else {
                    [DecoderBackend::Gtfszip, DecoderBackend::Miniz]
                };
                for backend in order {
                    let sample = measure(case, CrcMode::None, backend, output_buffer_size)?;
                    match backend {
                        DecoderBackend::Miniz => miniz_samples.push(sample),
                        DecoderBackend::Gtfszip => gtfszip_samples.push(sample),
                    }
                }
            }
            records.push(make_record(
                case,
                "decode_only",
                DecoderBackend::Miniz.label(),
                &miniz_samples,
                repetitions,
                &run_id,
                &rustc_version,
                &cpu_model,
                &crate_versions,
                output_buffer_size,
            ));
            records.push(make_record(
                case,
                "decode_only",
                DecoderBackend::Gtfszip.label(),
                &gtfszip_samples,
                repetitions,
                &run_id,
                &rustc_version,
                &cpu_model,
                &crate_versions,
                output_buffer_size,
            ));
            records.push(make_decoder_ratio_record(
                case,
                &miniz_samples,
                &gtfszip_samples,
                repetitions,
                &run_id,
                &rustc_version,
                &cpu_model,
                &crate_versions,
                output_buffer_size,
            ));
        }
    } else {
        for case in &cases {
            let mut decode_only = Vec::with_capacity(repetitions);
            let mut fast_crc = Vec::with_capacity(repetitions);
            let mut software_crc = Vec::with_capacity(repetitions);

            for repetition in 0..repetitions {
                let order = match repetition % 3 {
                    0 => [CrcMode::None, CrcMode::Fast, CrcMode::Software],
                    1 => [CrcMode::Fast, CrcMode::Software, CrcMode::None],
                    _ => [CrcMode::Software, CrcMode::None, CrcMode::Fast],
                };
                for mode in order {
                    let sample = measure(case, mode, DecoderBackend::Miniz, output_buffer_size)?;
                    match mode {
                        CrcMode::None => decode_only.push(sample),
                        CrcMode::Fast => fast_crc.push(sample),
                        CrcMode::Software => software_crc.push(sample),
                    }
                }
            }

            records.push(make_record(
                case,
                "decode_only",
                DecoderBackend::Miniz.label(),
                &decode_only,
                repetitions,
                &run_id,
                &rustc_version,
                &cpu_model,
                &crate_versions,
                output_buffer_size,
            ));
            records.push(make_record(
                case,
                CrcMode::Fast.metric(),
                DecoderBackend::Miniz.label(),
                &fast_crc,
                repetitions,
                &run_id,
                &rustc_version,
                &cpu_model,
                &crate_versions,
                output_buffer_size,
            ));

            records.push(make_crc_delta_record(
                case,
                &decode_only,
                &fast_crc,
                "crc32fast_incremental_paired_delta",
                repetitions,
                &run_id,
                &rustc_version,
                &cpu_model,
                &crate_versions,
                output_buffer_size,
            ));
            records.push(make_record(
                case,
                CrcMode::Software.metric(),
                DecoderBackend::Miniz.label(),
                &software_crc,
                repetitions,
                &run_id,
                &rustc_version,
                &cpu_model,
                &crate_versions,
                output_buffer_size,
            ));
            records.push(make_crc_delta_record(
                case,
                &decode_only,
                &software_crc,
                "software_crc32_incremental_paired_delta",
                repetitions,
                &run_id,
                &rustc_version,
                &cpu_model,
                &crate_versions,
                output_buffer_size,
            ));
        }
    }

    append_records(&record_path, &records)?;
    for record in records {
        println!("{}", serde_json::to_string(&record)?);
    }
    eprintln!("appended records to {}", record_path.display());
    Ok(())
}

fn parse_args() -> Result<ParsedArgs, Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let mut cases = Vec::new();
    let mut repetitions = 5usize;
    let mut record_path = PathBuf::from("results/minizoxide-baseline.jsonl");
    let mut compare_gtfszip = false;
    let mut output_buffer_size = DEFAULT_OUTPUT_BUFFER_SIZE;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--case" => {
                let spec = args.next().ok_or("--case requires LABEL=ARCHIVE#ENTRY")?;
                let (label, location) = spec
                    .split_once('=')
                    .ok_or("case must be LABEL=ARCHIVE#ENTRY")?;
                let (archive, selector) = location
                    .rsplit_once('#')
                    .ok_or("case must end with #ENTRY or #*")?;
                if label.is_empty() || archive.is_empty() || selector.is_empty() {
                    return Err("case label, archive, and selector must be non-empty".into());
                }
                cases.push((
                    label.to_owned(),
                    expand_home(PathBuf::from(archive)),
                    selector.to_owned(),
                ));
            }
            "--runs" => {
                repetitions = args.next().ok_or("--runs requires a number")?.parse()?;
            }
            "--record" => {
                record_path = PathBuf::from(args.next().ok_or("--record requires a path")?);
            }
            "--write-buffer-size" => {
                output_buffer_size = args
                    .next()
                    .ok_or("--write-buffer-size requires bytes")?
                    .parse()?;
                if output_buffer_size == 0 {
                    return Err("--write-buffer-size must be greater than zero".into());
                }
            }
            "--compare-gtfszip" => compare_gtfszip = true,
            "--help" | "-h" => {
                print_usage();
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}").into()),
        }
    }

    if cases.is_empty() {
        print_usage();
        return Err("provide at least one --case".into());
    }
    Ok((
        cases,
        repetitions,
        record_path,
        compare_gtfszip,
        output_buffer_size,
    ))
}

fn print_usage() {
    eprintln!(
        "Usage: gtfszip-deflate-bench --case LABEL=ARCHIVE#ENTRY [--case LABEL=ARCHIVE#*] [--runs 5] [--record PATH] [--write-buffer-size BYTES] [--compare-gtfszip]"
    );
}

fn expand_home(path: PathBuf) -> PathBuf {
    if let Some(text) = path.to_str() {
        if text == "~" {
            return env::var_os("HOME").map(PathBuf::from).unwrap_or(path);
        }
        if let Some(rest) = text.strip_prefix("~/") {
            if let Some(home) = env::var_os("HOME") {
                return PathBuf::from(home).join(rest);
            }
        }
    }
    path
}

fn locate_entries(
    archive_path: &Path,
    selector: &str,
) -> Result<Vec<RawEntry>, Box<dyn std::error::Error>> {
    let file = File::open(archive_path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut entries = Vec::new();

    if selector == "*" {
        for index in 0..archive.len() {
            let entry = archive.by_index(index)?;
            if entry.is_dir() {
                continue;
            }
            entries.push(raw_entry(&entry)?);
        }
    } else {
        let entry = archive.by_name(selector)?;
        entries.push(raw_entry(&entry)?);
    }

    if entries.is_empty() {
        return Err(format!("no files selected from {}", archive_path.display()).into());
    }
    for entry in &entries {
        if !matches!(
            entry.method,
            CompressionMethod::Deflated | CompressionMethod::Stored
        ) {
            return Err(format!(
                "{} uses unsupported benchmark method {}",
                entry.name,
                method_code(entry.method)
            )
            .into());
        }
    }
    Ok(entries)
}

fn raw_entry<R: Read + Seek>(
    entry: &zip::read::ZipFile<'_, R>,
) -> Result<RawEntry, Box<dyn std::error::Error>> {
    Ok(RawEntry {
        name: entry.name()?.into_owned(),
        start: entry.data_start().ok_or("ZIP entry has no data start")?,
        compressed_size: entry.compressed_size(),
        uncompressed_size: entry.size(),
        crc32: entry.crc32(),
        method: entry.compression(),
    })
}

fn hash_compressed_ranges(
    archive_path: &Path,
    entries: &[RawEntry],
) -> Result<String, Box<dyn std::error::Error>> {
    let mut file = File::open(archive_path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; INPUT_BUFFER_SIZE];
    let mut single = entries.len() == 1;

    for entry in entries {
        if !single {
            hasher.update((entry.name.len() as u64).to_le_bytes());
            hasher.update(entry.name.as_bytes());
            hasher.update(entry.compressed_size.to_le_bytes());
        }
        file.seek(SeekFrom::Start(entry.start))?;
        let mut range = (&mut file).take(entry.compressed_size);
        loop {
            let count = range.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hasher.update(&buffer[..count]);
        }
        single = false;
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn measure(
    case: &Case,
    crc_mode: CrcMode,
    backend: DecoderBackend,
    output_buffer_size: usize,
) -> Result<Sample, Box<dyn std::error::Error>> {
    match backend {
        DecoderBackend::Miniz => measure_miniz(case, crc_mode, output_buffer_size),
        DecoderBackend::Gtfszip => {
            if !matches!(crc_mode, CrcMode::None) {
                return Err("gtfszip paired benchmark currently measures decode-only".into());
            }
            measure_gtfszip(case, output_buffer_size)
        }
    }
}

fn measure_miniz(
    case: &Case,
    crc_mode: CrcMode,
    output_buffer_size: usize,
) -> Result<Sample, Box<dyn std::error::Error>> {
    let mut readers = case
        .entries
        .iter()
        .map(|_| File::open(&case.archive_path))
        .collect::<io::Result<Vec<_>>>()?;
    let mut output = vec![0u8; output_buffer_size];
    let mut sink = io::sink();
    let mut total_output = 0u64;
    let start_time = Instant::now();

    for (entry, reader) in case.entries.iter().zip(readers.iter_mut()) {
        reader.seek(SeekFrom::Start(entry.start))?;
        let limited = (&mut *reader).take(entry.compressed_size);
        let mut entry_output = 0u64;
        let mut crc = CrcState::new(crc_mode);

        match entry.method {
            CompressionMethod::Deflated => {
                let mut decoder =
                    DeflateDecoder::new_with_buf(limited, vec![0u8; INPUT_BUFFER_SIZE]);
                loop {
                    let count = decoder.read(&mut output)?;
                    if count == 0 {
                        break;
                    }
                    entry_output = entry_output
                        .checked_add(count as u64)
                        .ok_or("decoded byte counter overflow")?;
                    crc.update(&output[..count]);
                    sink.write_all(&output[..count])?;
                }
            }
            CompressionMethod::Stored => {
                let mut limited = limited;
                loop {
                    let count = limited.read(&mut output)?;
                    if count == 0 {
                        break;
                    }
                    entry_output = entry_output
                        .checked_add(count as u64)
                        .ok_or("decoded byte counter overflow")?;
                    crc.update(&output[..count]);
                    sink.write_all(&output[..count])?;
                }
            }
            _ => unreachable!("methods are checked before measuring"),
        }

        if entry_output != entry.uncompressed_size {
            return Err(format!(
                "{} decoded to {} bytes, expected {}",
                entry.name, entry_output, entry.uncompressed_size
            )
            .into());
        }
        if let Some(actual_crc) = crc.finalize() {
            if actual_crc != entry.crc32 {
                return Err(format!("CRC32 mismatch in {}", entry.name).into());
            }
        }
        total_output = total_output
            .checked_add(entry_output)
            .ok_or("decoded byte counter overflow")?;
    }

    Ok(Sample {
        elapsed_ns: start_time.elapsed().as_nanos(),
        output_bytes: total_output,
    })
}

fn measure_gtfszip(
    case: &Case,
    output_buffer_size: usize,
) -> Result<Sample, Box<dyn std::error::Error>> {
    let mut readers = case
        .entries
        .iter()
        .map(|_| File::open(&case.archive_path))
        .collect::<io::Result<Vec<_>>>()?;
    let mut input = vec![0u8; INPUT_BUFFER_SIZE];
    let mut output = vec![0u8; output_buffer_size];
    let mut sink = io::sink();
    let mut total_output = 0u64;
    let start_time = Instant::now();

    for (entry, reader) in case.entries.iter().zip(readers.iter_mut()) {
        reader.seek(SeekFrom::Start(entry.start))?;
        let mut entry_output = 0u64;
        match entry.method {
            CompressionMethod::Deflated => {
                let mut decoder = gtfszip::DeflateDecoder::new();
                let mut compressed_remaining = entry.compressed_size;
                let mut input_start = 0usize;
                let mut input_end = 0usize;
                loop {
                    if input_start == input_end && compressed_remaining > 0 {
                        let request_len =
                            compressed_remaining.min(INPUT_BUFFER_SIZE as u64) as usize;
                        let read = reader.read(&mut input[..request_len])?;
                        if read == 0 {
                            return Err(
                                format!("{} compressed range ended early", entry.name).into()
                            );
                        }
                        compressed_remaining -= read as u64;
                        input_start = 0;
                        input_end = read;
                    }
                    let input_is_final = compressed_remaining == 0;
                    let result = decoder.process(
                        &input[input_start..input_end],
                        &mut output,
                        input_is_final,
                    )?;
                    input_start += result.input_consumed;
                    entry_output = entry_output
                        .checked_add(result.output_written as u64)
                        .ok_or("decoded byte counter overflow")?;
                    sink.write_all(&output[..result.output_written])?;
                    match result.status {
                        gtfszip::DeflateStatus::NeedInput => {
                            if input_start != input_end || compressed_remaining == 0 {
                                return Err(format!(
                                    "{} decoder requested invalid input",
                                    entry.name
                                )
                                .into());
                            }
                        }
                        gtfszip::DeflateStatus::NeedOutput
                        | gtfszip::DeflateStatus::BlockBoundary => {}
                        gtfszip::DeflateStatus::Done => {
                            if input_start != input_end || compressed_remaining != 0 {
                                return Err(format!(
                                    "{} has trailing compressed bytes",
                                    entry.name
                                )
                                .into());
                            }
                            let byte_end =
                                result.bit_position / 8 + u64::from(result.bit_position % 8 != 0);
                            if byte_end != entry.compressed_size {
                                return Err(format!(
                                    "{} DEFLATE end does not match compressed size",
                                    entry.name
                                )
                                .into());
                            }
                            break;
                        }
                    }
                }
            }
            CompressionMethod::Stored => {
                let mut remaining = entry.compressed_size;
                while remaining > 0 {
                    let limit = remaining.min(output_buffer_size as u64) as usize;
                    let read = reader.read(&mut output[..limit])?;
                    if read == 0 {
                        return Err(format!("{} stored range ended early", entry.name).into());
                    }
                    sink.write_all(&output[..read])?;
                    entry_output = entry_output
                        .checked_add(read as u64)
                        .ok_or("decoded byte counter overflow")?;
                    remaining -= read as u64;
                }
            }
            _ => unreachable!("methods are checked before measuring"),
        }

        if entry_output != entry.uncompressed_size {
            return Err(format!(
                "{} decoded to {} bytes, expected {}",
                entry.name, entry_output, entry.uncompressed_size
            )
            .into());
        }
        total_output = total_output
            .checked_add(entry_output)
            .ok_or("decoded byte counter overflow")?;
    }

    Ok(Sample {
        elapsed_ns: start_time.elapsed().as_nanos(),
        output_bytes: total_output,
    })
}

#[allow(clippy::too_many_arguments)]
fn make_record(
    case: &Case,
    metric: &str,
    decoder: &str,
    samples: &[Sample],
    repetitions: usize,
    run_id: &str,
    rustc_version: &str,
    cpu_model: &str,
    crate_versions: &BTreeMap<String, String>,
    output_buffer_size: usize,
) -> Value {
    let mut times: Vec<u128> = samples.iter().map(|sample| sample.elapsed_ns).collect();
    times.sort_unstable();
    let median_ns = if times.len() & 1 == 0 {
        (times[times.len() / 2 - 1] + times[times.len() / 2]) / 2
    } else {
        times[times.len() / 2]
    };
    let output_bytes = samples
        .first()
        .map(|sample| sample.output_bytes)
        .unwrap_or(0);
    let compressed_bytes: u64 = case.entries.iter().map(|entry| entry.compressed_size).sum();
    let entries_per_case = case.entries.len();
    let throughput_mib_s = if median_ns == 0 {
        0.0
    } else {
        output_bytes as f64 * 1_000_000_000.0 / median_ns as f64 / (1024.0 * 1024.0)
    };
    let entries: Vec<Value> = case
        .entries
        .iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "method_code": method_code(entry.method),
                "compressed_bytes": entry.compressed_size,
                "uncompressed_bytes": entry.uncompressed_size,
                "crc32": format!("{:08x}", entry.crc32),
            })
        })
        .collect();

    json!({
        "schema_version": 1,
        "run_id": run_id,
        "recorded_unix_ns": unix_time_ns(),
        "case": case.label,
        "archive_file": case.archive_path.file_name().and_then(|name| name.to_str()).unwrap_or("unknown"),
        "entries": entries,
        "compressed_ranges_sha256": case.compressed_sha256,
        "decoder": decoder,
        "metric": metric,
        "read_buffer_bytes": INPUT_BUFFER_SIZE,
        "write_buffer_bytes": output_buffer_size,
        "runs": repetitions,
        "entries_per_case": entries_per_case,
        "samples_ns": samples.iter().map(|sample| sample.elapsed_ns).collect::<Vec<_>>(),
        "median_ns": median_ns,
        "min_ns": times.first().copied().unwrap_or(0),
        "max_ns": times.last().copied().unwrap_or(0),
        "decoded_bytes": output_bytes,
        "compressed_bytes": compressed_bytes,
        "median_decoded_mib_per_sec": throughput_mib_s,
        "median_us_per_entry": median_ns as f64 / entries_per_case as f64 / 1_000.0,
        "min_us_per_entry": times.first().copied().unwrap_or(0) as f64 / entries_per_case as f64 / 1_000.0,
        "max_us_per_entry": times.last().copied().unwrap_or(0) as f64 / entries_per_case as f64 / 1_000.0,
        "rustc": rustc_version,
        "crate_versions": crate_versions,
        "cpu_model": cpu_model,
        "crc_verified": metric != "decode_only",
        "output": "io::sink() fed from a configurable output buffer",
    })
}

#[allow(clippy::too_many_arguments)]
fn make_crc_delta_record(
    case: &Case,
    decode_only: &[Sample],
    decode_with_crc: &[Sample],
    metric: &str,
    repetitions: usize,
    run_id: &str,
    rustc_version: &str,
    cpu_model: &str,
    crate_versions: &BTreeMap<String, String>,
    output_buffer_size: usize,
) -> Value {
    let mut deltas: Vec<i128> = decode_only
        .iter()
        .zip(decode_with_crc)
        .map(|(without_crc, with_crc)| with_crc.elapsed_ns as i128 - without_crc.elapsed_ns as i128)
        .collect();
    deltas.sort_unstable();
    let median_ns = if deltas.len() & 1 == 0 {
        (deltas[deltas.len() / 2 - 1] + deltas[deltas.len() / 2]) / 2
    } else {
        deltas[deltas.len() / 2]
    };
    let entries: Vec<Value> = case
        .entries
        .iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "method_code": method_code(entry.method),
                "compressed_bytes": entry.compressed_size,
                "uncompressed_bytes": entry.uncompressed_size,
                "crc32": format!("{:08x}", entry.crc32),
            })
        })
        .collect();

    json!({
        "schema_version": 1,
        "run_id": run_id,
        "recorded_unix_ns": unix_time_ns(),
        "case": case.label,
        "archive_file": case.archive_path.file_name().and_then(|name| name.to_str()).unwrap_or("unknown"),
        "entries": entries,
        "compressed_ranges_sha256": case.compressed_sha256,
        "decoder": "flate2::read::DeflateDecoder",
        "metric": metric,
        "read_buffer_bytes": INPUT_BUFFER_SIZE,
        "write_buffer_bytes": output_buffer_size,
        "runs": repetitions,
        "entries_per_case": case.entries.len(),
        "paired_delta_samples_ns": deltas,
        "median_delta_ns": median_ns,
        "median_delta_us_per_entry": median_ns as f64 / case.entries.len() as f64 / 1_000.0,
        "min_delta_ns": deltas.first().copied().unwrap_or(0),
        "max_delta_ns": deltas.last().copied().unwrap_or(0),
        "rustc": rustc_version,
        "crate_versions": crate_versions,
        "cpu_model": cpu_model,
        "note": "paired CRC-enabled decoding minus decode-only; negative samples indicate timing noise",
    })
}

#[allow(clippy::too_many_arguments)]
fn make_decoder_ratio_record(
    case: &Case,
    miniz: &[Sample],
    gtfszip: &[Sample],
    repetitions: usize,
    run_id: &str,
    rustc_version: &str,
    cpu_model: &str,
    crate_versions: &BTreeMap<String, String>,
    output_buffer_size: usize,
) -> Value {
    let mut ratios: Vec<f64> = miniz
        .iter()
        .zip(gtfszip)
        .map(|(reference, candidate)| {
            reference.elapsed_ns as f64 / candidate.elapsed_ns.max(1) as f64 * 100.0
        })
        .collect();
    ratios.sort_by(|left, right| left.partial_cmp(right).unwrap());
    let median_ratio = if ratios.len() & 1 == 0 {
        (ratios[ratios.len() / 2 - 1] + ratios[ratios.len() / 2]) / 2.0
    } else {
        ratios[ratios.len() / 2]
    };
    let mut miniz_times: Vec<u128> = miniz.iter().map(|sample| sample.elapsed_ns).collect();
    let mut gtfszip_times: Vec<u128> = gtfszip.iter().map(|sample| sample.elapsed_ns).collect();
    miniz_times.sort_unstable();
    gtfszip_times.sort_unstable();
    json!({
        "schema_version": 1,
        "run_id": run_id,
        "recorded_unix_ns": unix_time_ns(),
        "case": case.label,
        "archive_file": case.archive_path.file_name().and_then(|name| name.to_str()).unwrap_or("unknown"),
        "compressed_ranges_sha256": case.compressed_sha256,
        "metric": "gtfszip_over_miniz_decode_throughput_percent",
        "runs": repetitions,
        "paired_throughput_ratio_samples_percent": ratios,
        "median_gtfszip_over_miniz_throughput_percent": median_ratio,
        "miniz_decode_median_ns": miniz_times[miniz_times.len() / 2],
        "gtfszip_decode_median_ns": gtfszip_times[gtfszip_times.len() / 2],
        "read_buffer_bytes": INPUT_BUFFER_SIZE,
        "write_buffer_bytes": output_buffer_size,
        "rustc": rustc_version,
        "crate_versions": crate_versions,
        "cpu_model": cpu_model,
        "note": "paired alternating decode-only samples in one process; ratio is miniz time / gtfszip time",
    })
}

fn append_records(path: &Path, records: &[Value]) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    for record in records {
        serde_json::to_writer(&mut file, record)?;
        file.write_all(b"\n")?;
    }
    Ok(())
}

fn dependency_versions() -> Result<BTreeMap<String, String>, Box<dyn std::error::Error>> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let output = Command::new("cargo")
        .args(["tree", "--locked", "--manifest-path"])
        .arg(manifest)
        .output()?;
    if !output.status.success() {
        return Err("cargo tree --locked failed while recording crate versions".into());
    }
    let text = String::from_utf8(output.stdout)?;
    let names = [
        "gtfszip",
        "flate2",
        "miniz_oxide",
        "zip",
        "crc32fast",
        "sha2",
    ];
    let mut versions = BTreeMap::new();
    for line in text.lines() {
        for name in names {
            let needle = format!("{name} v");
            if let Some(position) = line.find(&needle) {
                let version_start = position + needle.len();
                let version = line[version_start..]
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches(['*', ']']);
                versions.insert(name.to_owned(), version.to_owned());
            }
        }
    }
    Ok(versions)
}

fn cpu_model() -> String {
    if let Ok(value) = command_output("sysctl", &["-n", "machdep.cpu.brand_string"]) {
        return value;
    }
    command_output("uname", &["-m"]).unwrap_or_else(|_| "unknown".to_owned())
}

fn command_output(program: &str, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new(program).args(args).output()?;
    if !output.status.success() {
        return Err(format!("{program} {:?} failed", args).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn unix_time_ns() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

#[allow(deprecated)]
fn method_code(method: CompressionMethod) -> u16 {
    method.to_u16()
}

fn verify_crc_implementations() -> Result<(), Box<dyn std::error::Error>> {
    let known = b"123456789";
    let mut software = SoftwareCrc32::new();
    software.update(known);
    if software.finalize() != 0xcbf43926 {
        return Err("software CRC32 failed the IEEE known-answer check".into());
    }

    let mut data = vec![0u8; 65_537];
    for (index, byte) in data.iter_mut().enumerate() {
        *byte = (index.wrapping_mul(31) ^ (index >> 3)) as u8;
    }
    let mut software = SoftwareCrc32::new();
    software.update(&data);
    let mut fast = Crc32::new();
    fast.update(&data);
    if software.finalize() != fast.finalize() {
        return Err("software CRC32 disagrees with crc32fast".into());
    }
    Ok(())
}
