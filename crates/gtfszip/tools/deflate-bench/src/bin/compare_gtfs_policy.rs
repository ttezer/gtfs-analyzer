#![forbid(unsafe_code)]

use gtfszip::{FileSource, GtfsArchive};
use serde_json::json;
use std::collections::HashMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

const KNOWN_FILES: &[&str] = &[
    "agency.txt",
    "stops.txt",
    "routes.txt",
    "trips.txt",
    "stop_times.txt",
    "calendar.txt",
    "calendar_dates.txt",
    "shapes.txt",
    "frequencies.txt",
    "transfers.txt",
    "fare_attributes.txt",
    "fare_rules.txt",
    "pathways.txt",
    "levels.txt",
    "feed_info.txt",
    "licenses.txt",
    "translations.txt",
    "attributions.txt",
    "route_networks.txt",
    "areas.txt",
    "stop_areas.txt",
    "networks.txt",
    "rider_categories.txt",
    "fare_media.txt",
    "fare_products.txt",
    "fare_leg_rules.txt",
    "fare_leg_join_rules.txt",
    "fare_transfer_rules.txt",
    "timeframes.txt",
    "booking_rules.txt",
    "location_groups.txt",
    "location_group_stops.txt",
    "agency_jp.txt",
    "routes_jp.txt",
    "office_jp.txt",
    "pattern_jp.txt",
];
type LegacyDuplicateGroup = (String, Vec<usize>, bool);
type LegacyDuplicateGroups = (Vec<LegacyDuplicateGroup>, usize);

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
            .ok_or("usage: compare_gtfs_policy CORPUS_DIR RECORD.jsonl")?,
    );
    let record_path = PathBuf::from(
        args.next()
            .ok_or("usage: compare_gtfs_policy CORPUS_DIR RECORD.jsonl")?,
    );
    if args.next().is_some() {
        return Err("usage: compare_gtfs_policy CORPUS_DIR RECORD.jsonl".into());
    }
    let mut archives = fs::read_dir(corpus)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("zip"))
        .collect::<Vec<_>>();
    archives.sort();
    if let Some(parent) = record_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut output = OpenOptions::new()
        .create(true)
        .append(true)
        .open(record_path)?;
    let mut checked = 0usize;
    let mut skipped = 0usize;
    let mut differing_archives = 0usize;

    for path in archives {
        let legacy_file = File::open(&path)?;
        let mut legacy = match ZipArchive::new(legacy_file) {
            Ok(archive) => archive,
            Err(error) => {
                skipped += 1;
                writeln!(
                    output,
                    "{}",
                    json!({"kind":"archive_skipped", "archive_file": file_name(&path), "reason": error.to_string()})
                )?;
                continue;
            }
        };
        let legacy_names = (0..legacy.len())
            .map(|index| {
                legacy
                    .by_index(index)
                    .and_then(|entry| entry.name().map(|name| name.into_owned()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let legacy_root = legacy_detect_wrapped_root(&legacy_names);
        let candidate = match GtfsArchive::open(FileSource::open(&path)?) {
            Ok(archive) => archive,
            Err(error) => {
                differing_archives += 1;
                checked += 1;
                writeln!(
                    output,
                    "{}",
                    json!({"kind":"archive_mismatch", "archive_file": file_name(&path), "reason": error.to_string()})
                )?;
                continue;
            }
        };

        let mut selection_differences = Vec::new();
        let mut selections = serde_json::Map::new();
        for table in KNOWN_FILES.iter().copied().chain(["locations.geojson"]) {
            let legacy_index = legacy_first_named(&legacy_names, legacy_root.as_deref(), table);
            let candidate_index = if table == "locations.geojson" {
                candidate.first_named(table).map(|entry| entry.index)
            } else {
                candidate.first_table(table).map(|entry| entry.index)
            };
            selections.insert(
                table.to_string(),
                json!({"legacy":legacy_index,"gtfszip":candidate_index}),
            );
            if legacy_index != candidate_index {
                selection_differences.push(table.to_string());
            }
        }
        let candidate_names = candidate
            .entries()
            .iter()
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>();
        let candidate_root = candidate.root_prefix().map(str::to_string);
        let roots_match = legacy_root == candidate_root;
        let legacy_nested = legacy_names
            .iter()
            .enumerate()
            .filter_map(|(index, name)| {
                let logical = logical_name(name, legacy_root.as_deref());
                logical.ends_with(".zip").then_some(index)
            })
            .collect::<Vec<_>>();
        let candidate_nested = candidate
            .entries()
            .iter()
            .filter(|entry| entry.is_nested_archive)
            .map(|entry| entry.index)
            .collect::<Vec<_>>();
        let nested_match = legacy_nested == candidate_nested;
        let legacy_subdirectory_text = legacy_names
            .iter()
            .enumerate()
            .filter_map(|(index, name)| {
                let logical = logical_name(name, legacy_root.as_deref());
                (logical.ends_with(".txt")
                    && (logical != *name || logical.contains('/') || logical.contains('\\')))
                .then_some(index)
            })
            .collect::<Vec<_>>();
        let candidate_subdirectory_text = candidate
            .entries()
            .iter()
            .filter(|entry| entry.is_subdirectory_text)
            .map(|entry| entry.index)
            .collect::<Vec<_>>();
        let subdirectory_match = legacy_subdirectory_text == candidate_subdirectory_text;
        let (legacy_duplicates, legacy_duplicate_mismatches) =
            legacy_duplicate_groups(&path, &legacy_names)?;
        let candidate_duplicates = candidate
            .duplicate_groups()
            .iter()
            .map(|group| {
                (
                    group.name.clone(),
                    group.copies.clone(),
                    matches!(group.comparison, gtfszip::DuplicateComparison::Identical),
                )
            })
            .collect::<Vec<_>>();
        let duplicates_match = legacy_duplicates == candidate_duplicates;
        let matches = roots_match
            && nested_match
            && subdirectory_match
            && selection_differences.is_empty()
            && duplicates_match;
        if !matches {
            differing_archives += 1;
        }
        checked += 1;
        writeln!(
            output,
            "{}",
            json!({
                "kind":"archive_policy",
                "archive_file":file_name(&path),
                "matches":matches,
                "legacy_root":legacy_root,
                "gtfszip_root":candidate_root,
                "roots_match":roots_match,
                "nested_names_match":nested_match,
                "subdirectory_text_match":subdirectory_match,
                "table_selection_differences":selection_differences,
                "table_selections":selections,
                "legacy_duplicate_groups":legacy_duplicates,
                "gtfszip_duplicate_groups":candidate_duplicates,
                "legacy_duplicate_read_failures":legacy_duplicate_mismatches,
                "entry_names":candidate_names,
            })
        )?;
    }
    let summary = json!({"kind":"summary", "archives_checked":checked, "archives_skipped":skipped, "archives_with_differences":differing_archives});
    writeln!(output, "{summary}")?;
    println!("{summary}");
    if differing_archives != 0 {
        return Err(format!("{differing_archives} archive policy mismatch(es)").into());
    }
    Ok(())
}

fn legacy_detect_wrapped_root(names: &[String]) -> Option<String> {
    let normalized = names
        .iter()
        .map(|name| name.replace('\\', "/"))
        .collect::<Vec<_>>();
    let text_files = || {
        normalized.iter().filter(|name| {
            name.ends_with(".txt") && *name != "__MACOSX" && !name.starts_with("__MACOSX/")
        })
    };
    if text_files().any(|name| !name.contains('/')) {
        return None;
    }
    let mut root = None;
    for name in text_files() {
        let (directory, rest) = name.split_once('/')?;
        if rest.contains('/') {
            return None;
        }
        match root {
            None => root = Some(directory),
            Some(current) if current == directory => {}
            Some(_) => return None,
        }
    }
    let directory = root?;
    let required = [
        "agency.txt",
        "stops.txt",
        "routes.txt",
        "trips.txt",
        "stop_times.txt",
    ];
    required
        .iter()
        .all(|table| {
            normalized
                .iter()
                .any(|name| name == &format!("{directory}/{table}"))
        })
        .then(|| format!("{directory}/"))
}

fn logical_name(name: &str, root: Option<&str>) -> String {
    match root {
        Some(prefix) => {
            let normalized = name.replace('\\', "/");
            normalized.strip_prefix(prefix).unwrap_or(name).to_string()
        }
        None => name.to_string(),
    }
}

fn legacy_first_named(names: &[String], root: Option<&str>, wanted: &str) -> Option<usize> {
    names.iter().enumerate().find_map(|(index, name)| {
        let logical = logical_name(name, root);
        (logical == wanted && !logical.ends_with(".zip")).then_some(index)
    })
}

fn legacy_duplicate_groups(
    path: &Path,
    names: &[String],
) -> Result<LegacyDuplicateGroups, Box<dyn std::error::Error>> {
    let mut archive = ZipArchive::new(File::open(path)?)?;
    let mut positions = HashMap::<Vec<u8>, usize>::new();
    let mut groups = Vec::<LegacyDuplicateGroup>::new();
    for (index, name) in names.iter().enumerate() {
        let raw = archive.by_index(index)?.name_raw().to_vec();
        if let Some(&position) = positions.get(&raw) {
            groups[position].1.push(index);
        } else {
            positions.insert(raw, groups.len());
            groups.push((name.clone(), vec![index], true));
        }
    }
    groups.retain(|group| group.1.len() > 1);
    let mut read_failures = 0;
    for group in &mut groups {
        let first = group.1[0];
        for &other in group.1.iter().skip(1) {
            let (first_size, first_crc) = {
                let entry = archive.by_index_raw(first)?;
                (entry.size(), entry.crc32())
            };
            let (other_size, other_crc) = {
                let entry = archive.by_index_raw(other)?;
                (entry.size(), entry.crc32())
            };
            if first_size != other_size || first_crc != other_crc {
                group.2 = false;
                continue;
            }
            match compare_legacy_entries(path, first, other) {
                Ok(true) => {}
                Ok(false) => group.2 = false,
                Err(()) => {
                    group.2 = false;
                    read_failures += 1;
                }
            }
        }
    }
    Ok((groups, read_failures))
}

fn compare_legacy_entries(path: &Path, left: usize, right: usize) -> Result<bool, ()> {
    let mut left_archive = ZipArchive::new(File::open(path).map_err(|_| ())?).map_err(|_| ())?;
    let mut right_archive = ZipArchive::new(File::open(path).map_err(|_| ())?).map_err(|_| ())?;
    let mut left = left_archive.by_index(left).map_err(|_| ())?;
    let mut right = right_archive.by_index(right).map_err(|_| ())?;
    let mut left_buffer = [0u8; 32 * 1024];
    let mut right_buffer = [0u8; 32 * 1024];
    loop {
        let left_len = left.read(&mut left_buffer).map_err(|_| ())?;
        let right_len = right.read(&mut right_buffer).map_err(|_| ())?;
        if left_len != right_len || left_buffer[..left_len] != right_buffer[..right_len] {
            return Ok(false);
        }
        if left_len == 0 {
            return Ok(true);
        }
    }
}

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("unknown")
}
