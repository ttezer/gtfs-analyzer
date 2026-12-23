use gtfszip::{
    DuplicateComparison, DuplicateComparisonLimits, DuplicateIncompleteReason, ErrorKind,
    GtfsArchive, MemorySource, PathSafety,
};
use std::path::PathBuf;

fn fixture(name: &str) -> GtfsArchive<MemorySource> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    GtfsArchive::open(MemorySource::new(std::fs::read(path).unwrap())).unwrap()
}

fn contents(archive: &GtfsArchive<MemorySource>, index: usize) -> Vec<u8> {
    let mut reader = archive.open_entry(index).unwrap();
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 97];
    loop {
        let count = reader.read_chunk(&mut chunk).unwrap();
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    reader.finish().unwrap();
    bytes
}

#[test]
fn one_wrapper_directory_exposes_exact_logical_table_names() {
    let archive = fixture("wrapped_feed.zip");
    assert_eq!(archive.root_prefix(), Some("feed/"));
    for required in archive.required_tables() {
        let entry = archive.first_table(required).unwrap();
        assert_eq!(entry.normalized_name, format!("feed/{required}"));
        assert_eq!(entry.logical_name, required);
        assert!(entry.is_subdirectory_text);
    }
}

#[test]
fn nested_zip_policy_is_case_sensitive_and_does_not_remove_duplicate_groups() {
    let archive = fixture("nested_name_policy.zip");
    assert!(archive.entries()[0].is_nested_archive);
    assert!(!archive.entries()[1].is_nested_archive);
    assert!(archive.first_named("inner.zip").is_none());
    assert!(archive.first_named("UPPER.ZIP").is_some());

    let duplicated = fixture("nested_zip_duplicate.zip");
    assert!(duplicated.entries()[0].is_nested_archive);
    assert_eq!(duplicated.duplicate_groups().len(), 1);
    assert_eq!(
        duplicated.duplicate_groups()[0].comparison,
        DuplicateComparison::Different
    );
}

#[test]
fn duplicate_groups_keep_central_order_and_compare_contents() {
    let identical = fixture("duplicate_identical.zip");
    assert_eq!(identical.duplicate_groups().len(), 1);
    assert_eq!(
        identical.duplicate_groups()[0].comparison,
        DuplicateComparison::Identical
    );

    let collision = fixture("duplicate_crc_collision.zip");
    assert_eq!(
        collision.duplicate_groups()[0].comparison,
        DuplicateComparison::Different
    );

    let reordered = fixture("duplicate_central_order.zip");
    assert_eq!(reordered.duplicate_groups()[0].copies, [0, 1]);
    assert_eq!(contents(&reordered, 0), b"central first");
}

#[test]
fn duplicate_comparison_reports_incomplete_for_a_broken_stream() {
    let archive = fixture("duplicate_broken_stream.zip");
    assert_eq!(
        archive.duplicate_groups()[0].comparison,
        DuplicateComparison::Incomplete(DuplicateIncompleteReason::Read(ErrorKind::InvalidEntry))
    );
}

#[test]
fn paths_are_normalized_for_policy_and_unsafe_paths_are_only_marked() {
    let subdirectory = fixture("subdirectory_txt.zip");
    assert!(subdirectory.entries()[0].is_subdirectory_text);
    assert_eq!(
        subdirectory.entries()[0].normalized_name,
        "wrapped/stops.txt"
    );
    assert_eq!(subdirectory.entries()[0].path_safety, PathSafety::Safe);
    assert!(subdirectory.first_table("stops.txt").is_none());

    let unsafe_path = fixture("unsafe_path.zip");
    assert_eq!(unsafe_path.entries()[0].path_safety, PathSafety::Unsafe);
    assert_eq!(unsafe_path.entry_info(0).unwrap().raw_name, b"../stops.txt");
}

/// An archive whose central records all point at one stored 100-byte entry per name, so a few
/// bytes per record ask for a full comparison each.
fn overlapping_copies(names: &[(&str, usize)]) -> Vec<u8> {
    let data = [b'x'; 100];
    let crc = !data.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ byte as u32, |c, _| {
            (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
        })
    });
    // Fields shared by the local and the central header: version, flags, method, time, date,
    // CRC, sizes, name length, extra length.
    let shared = |name: &str| {
        let mut bytes = vec![20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
        bytes.extend(crc.to_le_bytes());
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend((name.len() as u16).to_le_bytes());
        bytes.extend([0, 0]);
        bytes
    };
    let (mut archive, mut central, mut records) = (Vec::new(), Vec::new(), 0u16);
    for &(name, copies) in names {
        let offset = archive.len() as u32;
        archive.extend(b"PK\x03\x04");
        archive.extend(shared(name));
        archive.extend(name.as_bytes());
        archive.extend(data);
        for _ in 0..copies {
            central.extend(b"PK\x01\x02\x14\x00");
            central.extend(shared(name));
            central.extend([0; 10]);
            central.extend(offset.to_le_bytes());
            central.extend(name.as_bytes());
            records += 1;
        }
    }
    let central_offset = archive.len() as u32;
    let central_size = central.len() as u32;
    archive.extend(central);
    archive.extend(b"PK\x05\x06\x00\x00\x00\x00");
    archive.extend(records.to_le_bytes());
    archive.extend(records.to_le_bytes());
    archive.extend(central_size.to_le_bytes());
    archive.extend(central_offset.to_le_bytes());
    archive.extend([0, 0]);
    archive
}

fn compare_overlapping(
    names: &[(&str, usize)],
    limits: DuplicateComparisonLimits,
) -> Vec<DuplicateComparison> {
    let source = MemorySource::new(overlapping_copies(names));
    GtfsArchive::open_with_duplicate_limits(source, limits)
        .unwrap()
        .duplicate_groups()
        .iter()
        .map(|group| group.comparison)
        .collect()
}

const LIMIT_EXCEEDED: DuplicateComparison =
    DuplicateComparison::Incomplete(DuplicateIncompleteReason::LimitExceeded);

#[test]
fn duplicate_comparison_total_limit_covers_the_whole_archive() {
    let limits = DuplicateComparisonLimits {
        max_total_decompressed: 250,
        ..DuplicateComparisonLimits::default()
    };
    // The first copy is the reference; each further copy adds its 100 bytes.
    assert_eq!(
        compare_overlapping(&[("stops.txt", 3)], limits),
        [DuplicateComparison::Identical]
    );
    assert_eq!(
        compare_overlapping(&[("stops.txt", 4)], limits),
        [LIMIT_EXCEEDED]
    );
    // Several names share one budget.
    assert_eq!(
        compare_overlapping(&[("stops.txt", 3), ("trips.txt", 2)], limits),
        [DuplicateComparison::Identical, LIMIT_EXCEEDED]
    );
}

#[test]
fn duplicate_comparison_ratio_limit_covers_the_whole_archive() {
    // Stored data has ratio 1, so a maximum of 0 is exceeded as soon as the floor is passed.
    let limits = DuplicateComparisonLimits {
        ratio_floor: 150,
        max_ratio: 0,
        ..DuplicateComparisonLimits::default()
    };
    assert_eq!(
        compare_overlapping(&[("stops.txt", 2)], limits),
        [DuplicateComparison::Identical]
    );
    assert_eq!(
        compare_overlapping(&[("stops.txt", 3)], limits),
        [LIMIT_EXCEEDED]
    );
}

#[test]
fn duplicate_comparison_limits_the_compressed_data_read() {
    // One stored 100-byte entry (139 bytes with its header) read twice per comparison: 200, then
    // 400 bytes. Twice the entry data is 278.
    let limits = DuplicateComparisonLimits {
        ratio_floor: 0,
        ..DuplicateComparisonLimits::default()
    };
    assert_eq!(
        compare_overlapping(&[("stops.txt", 2)], limits),
        [DuplicateComparison::Identical]
    );
    assert_eq!(
        compare_overlapping(&[("stops.txt", 3)], limits),
        [LIMIT_EXCEEDED]
    );
    // Below the floor the read limit does not apply.
    let limits = DuplicateComparisonLimits {
        ratio_floor: 1000,
        ..limits
    };
    assert_eq!(
        compare_overlapping(&[("stops.txt", 3)], limits),
        [DuplicateComparison::Identical]
    );
}
