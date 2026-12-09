use gtfszip::{
    EntryDiagnostic, EntryVerificationStatus, ErrorKind, MemorySource, RandomAccessSource,
    RangeKind, ZipArchive, ZipIndexParser,
};
use serde_json::Value;
use std::path::PathBuf;

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn decode_base64(input: &str) -> Vec<u8> {
    let mut output = Vec::new();
    let mut accumulator = 0u32;
    let mut bits = 0u8;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => panic!("invalid base64 in fixture manifest"),
        };
        accumulator = (accumulator << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((accumulator >> bits) as u8);
        }
    }
    output
}

fn expected_error_kind(value: &str) -> ErrorKind {
    match value {
        "Io" => ErrorKind::Io,
        "InvalidArchive" => ErrorKind::InvalidArchive,
        "Unsupported" => ErrorKind::Unsupported,
        "LimitExceeded" => ErrorKind::LimitExceeded,
        "InvalidEntry" => ErrorKind::InvalidEntry,
        other => panic!("unknown expected error kind: {}", other),
    }
}

#[test]
fn archive_fixtures_match_manifest() {
    let root = fixture_root();
    let manifest: Value = serde_json::from_str(include_str!("fixtures/manifest.json")).unwrap();
    for case in manifest["cases"].as_array().unwrap() {
        let file = case["file"].as_str().unwrap();
        let bytes = std::fs::read(root.join(file)).unwrap();
        let expected_error = case.get("expected_error");
        let expected_stage = expected_error.and_then(|spec| spec["stage"].as_str());
        if let Some(spec) = expected_error {
            expected_error_kind(spec["kind"].as_str().unwrap());
            assert!(
                matches!(expected_stage, Some("index" | "open" | "read" | "finish")),
                "{} has an unknown error stage",
                file
            );
        }
        let result = ZipArchive::open(MemorySource::new(bytes));
        if expected_stage == Some("index") {
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("{} should fail during indexing", file),
            };
            assert_eq!(
                error.kind(),
                expected_error_kind(expected_error.unwrap()["kind"].as_str().unwrap()),
                "{}",
                file
            );
            let message = error.to_string();
            if file == "zip64_eocd_classic_mismatch.zip" {
                assert!(
                    message.contains("disagrees with classic end record"),
                    "{}",
                    message
                );
            }
            if file == "eocd_central_size_mismatch.zip" {
                assert!(
                    message.contains("central directory bounds do not match end record"),
                    "{}",
                    message
                );
                assert!(
                    !message.contains("end of central directory not found"),
                    "{}",
                    message
                );
            }
            continue;
        }

        let archive = result.unwrap_or_else(|error| panic!("{}: {}", file, error));
        let expected = case["entries"].as_array().unwrap();
        assert_eq!(archive.entries().len(), expected.len(), "{}", file);
        for (index, entry) in expected.iter().enumerate() {
            let expected_name = entry["name"].as_str().unwrap().as_bytes();
            let actual = &archive.entries()[index];
            assert_eq!(actual.raw_name, expected_name, "{} entry {}", file, index);
            assert_eq!(
                actual.method as u64,
                entry["method"].as_u64().unwrap(),
                "{} entry {}",
                file,
                index
            );

            let entry_error = entry.get("expected_error");
            let expected_entry_stage = entry_error.and_then(|spec| spec["stage"].as_str());
            let error_spec = if expected_error.is_some() {
                expected_error
            } else {
                entry_error
            };
            let error_stage = expected_error
                .and_then(|spec| spec["stage"].as_str())
                .or(expected_entry_stage);

            let mut reader = match archive.open_entry(index) {
                Ok(_reader) if error_stage == Some("open") => {
                    panic!("{} entry {} should fail while opening", file, index)
                }
                Ok(reader) => reader,
                Err(error) if error_stage == Some("open") => {
                    assert_eq!(
                        error.kind(),
                        expected_error_kind(error_spec.unwrap()["kind"].as_str().unwrap()),
                        "{} entry {}",
                        file,
                        index
                    );
                    continue;
                }
                Err(error) => panic!("{} entry {}: {}", file, index, error),
            };
            assert_eq!(
                reader.verification_status(),
                EntryVerificationStatus::Unverified
            );

            if file == "local_central_flag_mismatch.zip" {
                assert!(reader
                    .diagnostics()
                    .contains(&EntryDiagnostic::LocalCentralMismatch));
            }

            let expected_output =
                decode_base64(entry["expected_uncompressed_base64"].as_str().unwrap());
            let mut output = Vec::new();
            let mut scratch = [0u8; 701];
            let read_error = loop {
                match reader.read_chunk(&mut scratch) {
                    Ok(0) => break None,
                    Ok(count) => output.extend_from_slice(&scratch[..count]),
                    Err(error) => break Some(error),
                }
            };
            if error_stage == Some("read") {
                let error = read_error.expect("entry should fail while reading");
                assert_eq!(
                    error.kind(),
                    expected_error_kind(error_spec.unwrap()["kind"].as_str().unwrap()),
                    "{} entry {}",
                    file,
                    index
                );
                continue;
            }
            assert!(read_error.is_none(), "{} entry {}", file, index);
            assert_eq!(output, expected_output, "{} entry {}", file, index);

            let finish = reader.finish();
            if error_stage == Some("finish") {
                let error = finish.expect_err("entry should fail during finish");
                assert_eq!(
                    error.kind(),
                    expected_error_kind(error_spec.unwrap()["kind"].as_str().unwrap()),
                    "{} entry {}",
                    file,
                    index
                );
            } else {
                let verification =
                    finish.unwrap_or_else(|error| panic!("{} entry {}: {}", file, index, error));
                assert_eq!(
                    reader.verification_status(),
                    EntryVerificationStatus::Verified
                );
                assert_eq!(reader.bytes_read(), actual.uncompressed_size);
                assert_eq!(reader.compressed_bytes_read(), actual.compressed_size);
                if file == "descriptor_zip64_signed.zip" || file == "descriptor_zip64_unsigned.zip"
                {
                    assert!(verification
                        .diagnostics
                        .contains(&EntryDiagnostic::DataDescriptorWidthMismatch));
                }
                if file == "descriptor_zip64_local_hint.zip" {
                    assert!(!verification
                        .diagnostics
                        .contains(&EntryDiagnostic::DataDescriptorWidthMismatch));
                }
            }
        }
    }
}

#[test]
fn finish_drains_remaining_payload_and_returns_verification() {
    let root = fixture_root();
    let bytes = std::fs::read(root.join("deflate_dynamic.zip")).unwrap();
    let archive = ZipArchive::open(MemorySource::new(bytes)).unwrap();
    let mut reader = archive.open_entry(0).unwrap();
    assert_eq!(
        reader.verification_status(),
        EntryVerificationStatus::Unverified
    );
    let mut first = [0u8; 1];
    assert_eq!(reader.read_chunk(&mut first).unwrap(), 1);
    let verification = reader.finish().unwrap();
    assert_eq!(
        reader.verification_status(),
        EntryVerificationStatus::Verified
    );
    assert_eq!(
        verification.uncompressed_bytes,
        archive.entries()[0].uncompressed_size
    );
    assert_eq!(verification.crc32, archive.entries()[0].crc32);
}

#[test]
fn central_directory_records_can_cross_range_boundaries() {
    let root = fixture_root();
    let manifest: Value = serde_json::from_str(include_str!("fixtures/manifest.json")).unwrap();
    let case = manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["file"] == "central_record_split.zip")
        .unwrap();
    let bytes = std::fs::read(root.join("central_record_split.zip")).unwrap();
    let source = MemorySource::new(bytes.clone());
    let mut parser = ZipIndexParser::new(source.len(), Default::default()).unwrap();
    let split_offsets: Vec<u64> = case["split_offsets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_u64().unwrap())
        .collect();

    while let Some(request) = parser.next_request() {
        let mut count = request.max_len;
        if request.kind == RangeKind::CentralDirectory {
            let relative = request.offset - case["central_directory_offset"].as_u64().unwrap();
            if let Some(next_split) = split_offsets
                .iter()
                .copied()
                .find(|offset| *offset > relative)
            {
                count = count.min((next_split - relative) as usize);
            }
        }
        let mut response = vec![0; count];
        let actual = source.read_at(request.offset, &mut response).unwrap();
        assert!(actual > 0);
        parser.provide(request.offset, &response[..actual]).unwrap();
    }
    let index = parser.finish().unwrap();
    assert_eq!(index.entries().len(), 2);
}
