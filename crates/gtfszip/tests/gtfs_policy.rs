use gtfszip::{
    DuplicateComparison, DuplicateIncompleteReason, ErrorKind, GtfsArchive, MemorySource,
    PathSafety,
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
