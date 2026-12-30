    use super::*;
    use crate::gtfszip::{detect_wrapped_root, open, PreparedZip};
    use std::io::{Cursor, Read, Write};

    fn duplicate_archive_with(
        bodies: &[&[u8]],
        central_order: &[usize],
        zip64_local: bool,
    ) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mut options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        if zip64_local {
            options = options.large_file(true);
        }
        for (index, body) in bodies.iter().enumerate() {
            let file_name = format!("{}.txt", char::from(b'a' + index as u8));
            writer.start_file(file_name, options).unwrap();
            writer.write_all(body).unwrap();
        }
        let mut bytes = writer.finish().unwrap().into_inner();
        let records = central_directory_records(&bytes, 0).unwrap();
        for record in &records {
            let start = record.local_range.start;
            bytes[start + 30..start + 35].copy_from_slice(b"x.txt");
        }
        let eocd = find_eocd(&bytes).unwrap();
        let central_start = u32_at(&bytes, eocd + 16).unwrap() as usize;
        let central_end = eocd;
        let mut reordered = Vec::new();
        for &source_index in central_order {
            let mut central = records[source_index].central_bytes.clone();
            central[46..51].copy_from_slice(b"x.txt");
            reordered.extend_from_slice(&central);
        }
        bytes.splice(central_start..central_end, reordered);
        bytes
    }

    fn duplicate_archive(first_body: &[u8], second_body: &[u8], first_central: usize) -> Vec<u8> {
        duplicate_archive_with(&[first_body, second_body], &[first_central, 1 - first_central], false)
    }

    fn duplicate_stops_feed(first_stops: &[u8], second_stops: &[u8]) -> Vec<u8> {
        let files: [(&str, &[u8]); 7] = [
            ("agency.txt", b"agency_name,agency_url,agency_timezone\nExample,https://example.com,Etc/UTC\n"),
            ("s1ops.txt", first_stops),
            ("routes.txt", b"route_id,route_short_name,route_type\nr,1,3\n"),
            ("trips.txt", b"route_id,service_id,trip_id\nr,s,t\n"),
            ("s2ops.txt", second_stops),
            ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nt,08:00:00,08:00:00,s,1\n"),
            ("calendar.txt", b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\ns,1,1,1,1,1,0,0,20260101,20261231\n"),
        ];
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, body) in files {
            writer.start_file(name, options).unwrap();
            writer.write_all(body).unwrap();
        }
        let mut bytes = writer.finish().unwrap().into_inner();
        let records = central_directory_records(&bytes, 0).unwrap();
        let mut central_records = Vec::with_capacity(records.len());
        for record in &records {
            let renamed = record.raw_name == b"s1ops.txt" || record.raw_name == b"s2ops.txt";
            if renamed {
                let local_start = record.local_range.start;
                bytes[local_start + 30..local_start + 39].copy_from_slice(b"stops.txt");
            }
            let mut central = record.central_bytes.clone();
            if renamed {
                central[46..55].copy_from_slice(b"stops.txt");
            }
            central_records.push(central);
        }
        let eocd = find_eocd(&bytes).unwrap();
        let central_start = u32_at(&bytes, eocd + 16).unwrap() as usize;
        let mut central = Vec::new();
        for record in central_records {
            central.extend_from_slice(&record);
        }
        bytes.splice(central_start..eocd, central);
        bytes
    }

    fn duplicate_wrapped_stops_feed() -> Vec<u8> {
        let files: [(&str, &[u8]); 7] = [
            ("feed/agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n1,A,https://e.org,Europe/Istanbul\n"),
            ("feed/s1ops.txt", b"stop_id,stop_name,stop_lat,stop_lon\ns,First,1,1\n"),
            ("feed/routes.txt", b"route_id,agency_id,route_short_name,route_type\nr,1,1,3\n"),
            ("feed/trips.txt", b"route_id,service_id,trip_id\nr,s,t\n"),
            ("feed/s2ops.txt", b"stop_id,stop_name,stop_lat,stop_lon\ns,Second\n"),
            ("feed/stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nt,08:00:00,08:00:00,s,1\n"),
            ("feed/calendar.txt", b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\ns,1,1,1,1,1,0,0,20260101,20261231\n"),
        ];
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, body) in files {
            writer.start_file(name, options).unwrap();
            writer.write_all(body).unwrap();
        }
        let mut bytes = writer.finish().unwrap().into_inner();
        let records = central_directory_records(&bytes, 0).unwrap();
        let mut central = Vec::new();
        for record in &records {
            let renamed = record.raw_name == b"feed/s1ops.txt" || record.raw_name == b"feed/s2ops.txt";
            if renamed {
                let local = record.local_range.start;
                bytes[local + 30..local + 44].copy_from_slice(b"feed/stops.txt");
            }
            let mut copy = record.central_bytes.clone();
            if renamed {
                copy[46..60].copy_from_slice(b"feed/stops.txt");
            }
            central.extend_from_slice(&copy);
        }
        let eocd = find_eocd(&bytes).unwrap();
        let central_start = u32_at(&bytes, eocd + 16).unwrap() as usize;
        bytes.splice(central_start..eocd, central);
        bytes
    }

    fn valid_feed_with_unknown_duplicate() -> Vec<u8> {
        let files: [(&str, &[u8]); 8] = [
            ("agency.txt", b"agency_id,agency_name,agency_url,agency_timezone\n1,A,https://e.org,Europe/Istanbul\n"),
            ("stops.txt", b"stop_id,stop_name,stop_lat,stop_lon\ns,Stop,1,1\n"),
            ("routes.txt", b"route_id,agency_id,route_short_name,route_type\nr,1,1,3\n"),
            ("trips.txt", b"route_id,service_id,trip_id\nr,s,t\n"),
            ("stop_times.txt", b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nt,08:00:00,08:00:00,s,1\n"),
            ("calendar.txt", b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\ns,1,1,1,1,1,0,0,20260101,20261231\n"),
            ("f00.txt", b"first"),
            ("f01.txt", b"second"),
        ];
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, body) in files {
            writer.start_file(name, options).unwrap();
            writer.write_all(body).unwrap();
        }
        let mut bytes = writer.finish().unwrap().into_inner();
        let records = central_directory_records(&bytes, 0).unwrap();
        let mut central = Vec::new();
        for record in &records {
            let renamed = record.raw_name == b"f00.txt" || record.raw_name == b"f01.txt";
            if renamed {
                let local = record.local_range.start;
                bytes[local + 30..local + 37].copy_from_slice(b"foo.txt");
            }
            let mut copy = record.central_bytes.clone();
            if renamed {
                copy[46..53].copy_from_slice(b"foo.txt");
            }
            central.extend_from_slice(&copy);
        }
        let eocd = find_eocd(&bytes).unwrap();
        let central_start = u32_at(&bytes, eocd + 16).unwrap() as usize;
        bytes.splice(central_start..eocd, central);
        bytes
    }

    fn parse_test_feed(bytes: &[u8]) -> crate::k1_parse::K1Result {
        crate::k1_parse::parse(bytes, &gtfs_config::ValidatorConfig::default()).unwrap()
    }

    #[test]
    fn duplicate_policy_uses_first_central_record_even_when_local_order_differs() {
        let bytes = duplicate_archive(b"physical first", b"central first", 1);
        let prepared = PreparedZip::open(&bytes).unwrap();
        assert_eq!(prepared.duplicates().len(), 1);
        assert!(!prepared.duplicates()[0].identical);
        assert_eq!(prepared.duplicates()[0].copies[0].index, 0);

        let mut archive = open(prepared.reader_bytes()).unwrap();
        let mut entry = archive.by_name("x.txt").unwrap();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        assert_eq!(body, b"central first");
    }

    #[test]
    fn duplicate_policy_identifies_byte_identical_copies() {
        let bytes = duplicate_archive(b"same bytes", b"same bytes", 0);
        let prepared = PreparedZip::open(&bytes).unwrap();
        assert_eq!(prepared.duplicates().len(), 1);
        assert!(prepared.duplicates()[0].identical);
    }

    #[test]
    fn ordinary_feed_preparation_does_not_change_the_input_bytes() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("agency.txt", options).unwrap();
        writer.write_all(b"agency_name\nExample\n").unwrap();
        writer.start_file("stops.txt", options).unwrap();
        writer.write_all(b"stop_id\n1\n").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let prepared = PreparedZip::open(&bytes).unwrap();
        assert_eq!(prepared.reader_bytes(), bytes);
        assert!(prepared.duplicates().is_empty());
    }

    #[test]
    fn first_copy_is_used_when_the_first_copy_is_bad() {
        let bytes = duplicate_archive(b"bad first", b"good second", 0);
        let prepared = PreparedZip::open(&bytes).unwrap();
        let mut archive = open(prepared.reader_bytes()).unwrap();
        let mut entry = archive.by_name("x.txt").unwrap();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        assert_eq!(body, b"bad first");
    }

    #[test]
    fn duplicate_stops_with_a_bad_first_copy_reports_its_schema_errors() {
        let bytes = duplicate_stops_feed(
            b"stop_id,stop_name,stop_lat,stop_lon\ns,First\n",
            b"stop_id,stop_name,stop_lat,stop_lon\ns,Second,1,1\n",
        );
        let parsed = parse_test_feed(&bytes);
        assert!(parsed.files["stops.txt"].headers.iter().any(|header| header == "stop_lat"));
        assert!(parsed.notices.iter().any(|notice| {
            notice.rule_id == "ARC_012" && notice.file.as_deref() == Some("stops.txt")
        }));
        let duplicate = parsed.notices.iter().find(|notice| notice.rule_id == "ARC_038").unwrap();
        assert_eq!(duplicate.field, None);
        assert_eq!(duplicate.details.as_ref().and_then(|d| d.get("duplicate_files")).map(String::as_str), Some("stops.txt"));
        assert_eq!(duplicate.details.as_ref().and_then(|d| d.get("different_group_count")).map(String::as_str), Some("1"));
        assert!(!parsed.notices.iter().any(|notice| notice.rule_id == "ARC_039"));
    }

    #[test]
    fn first_copy_is_used_when_only_the_second_copy_is_bad() {
        let bytes = duplicate_archive(b"good first", b"bad second", 0);
        let prepared = PreparedZip::open(&bytes).unwrap();
        let mut archive = open(prepared.reader_bytes()).unwrap();
        let mut entry = archive.by_name("x.txt").unwrap();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        assert_eq!(body, b"good first");
    }

    #[test]
    fn duplicate_stops_with_a_bad_second_copy_keeps_the_good_first_copy() {
        let bytes = duplicate_stops_feed(
            b"stop_id,stop_name,stop_lat,stop_lon\ns,First,1,1\n",
            b"stop_id,stop_name,stop_lat,stop_lon\ns,Second\n",
        );
        let parsed = parse_test_feed(&bytes);
        assert!(parsed.files["stops.txt"].headers.iter().any(|header| header == "stop_lat"));
        assert!(!parsed.notices.iter().any(|notice| {
            notice.rule_id == "ARC_012" && notice.file.as_deref() == Some("stops.txt")
        }));
        let duplicate = parsed.notices.iter().find(|notice| notice.rule_id == "ARC_038").unwrap();
        assert_eq!(duplicate.field, None);
        assert_eq!(duplicate.details.as_ref().and_then(|d| d.get("duplicate_files")).map(String::as_str), Some("stops.txt"));
    }

    #[test]
    fn every_copy_is_recorded_when_a_name_occurs_three_times() {
        let bytes = duplicate_archive_with(&[b"first", b"second", b"third"], &[0, 1, 2], false);
        let prepared = PreparedZip::open(&bytes).unwrap();
        assert_eq!(prepared.duplicates()[0].copies.len(), 3);
        assert_eq!(prepared.duplicates()[0].copies[2].index, 2);
    }

    #[test]
    fn equal_crc_and_size_still_require_byte_comparison() {
        // These distinct eight-byte strings have the same CRC-32.
        let bytes = duplicate_archive(b"plumless", b"buckeroo", 0);
        let prepared = PreparedZip::open(&bytes).unwrap();
        assert_eq!(prepared.duplicates()[0].copies[0].size, prepared.duplicates()[0].copies[1].size);
        assert_eq!(prepared.duplicates()[0].copies[0].crc32, prepared.duplicates()[0].copies[1].crc32);
        assert!(!prepared.duplicates()[0].identical);
    }

    #[test]
    fn duplicate_members_with_zip64_local_headers_are_preserved() {
        let bytes = duplicate_archive_with(&[b"first", b"second"], &[0, 1], true);
        let prepared = PreparedZip::open(&bytes).unwrap();
        let mut archive = open(prepared.reader_bytes()).unwrap();
        let mut entry = archive.by_name("x.txt").unwrap();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        assert_eq!(body, b"first");
    }

    #[test]
    fn bad_crc_in_the_used_copy_is_not_repaired_by_cleaning() {
        let mut bytes = duplicate_archive(b"used copy", b"unused copy", 0);
        let records = central_directory_records(&bytes, 0).unwrap();
        let eocd = find_eocd(&bytes).unwrap();
        let central_start = u32_at(&bytes, eocd + 16).unwrap() as usize;
        let local_start = records[0].local_range.start;
        let bad_crc = records[0].crc32 ^ 1;
        bytes[central_start + 16..central_start + 20].copy_from_slice(&bad_crc.to_le_bytes());
        bytes[local_start + 14..local_start + 18].copy_from_slice(&bad_crc.to_le_bytes());

        let prepared = PreparedZip::open(&bytes).unwrap();
        let mut archive = open(prepared.reader_bytes()).unwrap();
        let mut entry = archive.by_name("x.txt").unwrap();
        let mut body = Vec::new();
        assert!(entry.read_to_end(&mut body).is_err());
    }

    #[test]
    fn wrapped_root_detection_stays_correct_with_duplicate_entries() {
        let mut names: Vec<String> = crate::k1_parse::REQUIRED_FILES
            .iter()
            .map(|name| format!("feed/{name}"))
            .collect();
        names.push("feed/stops.txt".to_string());
        assert_eq!(detect_wrapped_root(&names).as_deref(), Some("feed/"));
    }

    #[test]
    fn wrapped_root_is_parsed_when_stops_has_a_duplicate() {
        let parsed = parse_test_feed(&duplicate_wrapped_stops_feed());
        assert!(parsed.files.contains_key("stops.txt"));
        // The duplicate is not counted twice.
        let count = parsed.files.len().to_string();
        assert!(parsed.notices.iter().any(|notice| {
            notice.rule_id == "ARC_024" && notice.observed_value.as_deref() == Some(count.as_str())
        }));
        assert!(parsed.notices.iter().any(|notice| notice.rule_id == "ARC_038"));
    }

    #[test]
    fn unknown_duplicate_name_is_kept_as_its_literal_name() {
        let bytes = duplicate_archive(b"first", b"second", 0);
        let prepared = PreparedZip::open(&bytes).unwrap();
        assert_eq!(prepared.duplicates()[0].name, "x.txt");
        assert!(!crate::k1_parse::is_required_file(&prepared.duplicates()[0].name));
    }

    #[test]
    fn duplicate_unknown_file_emits_no_file_specific_notice() {
        let parsed = crate::validate_bytes(
            &valid_feed_with_unknown_duplicate(),
            &crate::ValidatorConfig::default(),
            20_260_601,
        );
        let crate::ValidateResult::Ok(parsed) = parsed else { panic!("fixture was fatal") };
        assert_eq!(parsed.notices.iter().filter(|notice| notice.rule_id == "ARC_038").count(), 1);
        let duplicate = parsed.notices.iter().find(|notice| notice.rule_id == "ARC_038").unwrap();
        assert_eq!(duplicate.field, None);
        assert!(duplicate.details.as_ref().and_then(|d| d.get("duplicate_files")).is_some_and(|names| names.split(", ").any(|name| name == "foo.txt")));
        assert!(!parsed.notices.iter().any(|notice| {
            notice.file.as_deref() == Some("foo.txt")
                || notice.file.as_deref() == Some("f00.txt")
                || notice.file.as_deref() == Some("f01.txt")
        }), "unknown duplicate notices: {:?}", parsed.notices.iter().filter(|notice| notice.file.as_deref().is_some_and(|file| file.contains("foo") || file.contains("f00") || file.contains("f01"))).map(|notice| (&notice.rule_id, &notice.file, &notice.field, &notice.message)).collect::<Vec<_>>());
    }

    #[test]
    fn identical_duplicates_emit_low_severity_rule_with_names_in_details() {
        let body = b"stop_id,stop_name,stop_lat,stop_lon\ns,Same,1,1\n";
        let parsed = parse_test_feed(&duplicate_stops_feed(body, body));
        assert!(!parsed.notices.iter().any(|notice| notice.rule_id == "ARC_038"));
        let duplicate = parsed.notices.iter().find(|notice| notice.rule_id == "ARC_039").unwrap();
        assert_eq!(duplicate.field, None);
        assert_eq!(duplicate.details.as_ref().and_then(|d| d.get("duplicate_files")).map(String::as_str), Some("stops.txt"));
        assert_eq!(duplicate.details.as_ref().and_then(|d| d.get("identical_group_count")).map(String::as_str), Some("1"));
    }

    #[test]
    fn large_unique_archive_does_not_allocate_a_clean_copy() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file("large.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&vec![b'x'; 2 * 1024 * 1024]).unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let prepared = PreparedZip::open(&bytes).unwrap();
        assert!(std::ptr::eq(prepared.reader_bytes().as_ptr(), bytes.as_ptr()));
    }

    #[test]
    fn each_duplicate_rule_lists_only_its_own_groups() {
        use crate::gtfszip::DuplicateGroup;
        let group = |name: &str, identical| DuplicateGroup { name: name.to_string(), copies: Vec::new(), identical };
        let groups = [group("stops.txt", false), group("routes.txt", true), group("trips.txt", false)];
        let (different, different_count) = crate::k1_parse::duplicate_group_details(&groups, false);
        let (identical, identical_count) = crate::k1_parse::duplicate_group_details(&groups, true);
        assert_eq!((different_count, identical_count), (2, 1));
        assert_eq!(different.get("duplicate_files").map(String::as_str), Some("stops.txt, trips.txt"));
        assert_eq!(different.get("different_group_count").map(String::as_str), Some("2"));
        assert_eq!(different.get("identical_group_count"), None);
        assert_eq!(identical.get("duplicate_files").map(String::as_str), Some("routes.txt"));
        assert_eq!(identical.get("identical_group_count").map(String::as_str), Some("1"));
        assert_eq!(identical.get("different_group_count"), None);
    }

    /// Random-access source over owned bytes, standing in for the browser `Blob` source.
    struct OwnedSource(Vec<u8>);

    impl crate::gtfszip::RandomAccessSource for OwnedSource {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }

        fn read_at(&self, offset: u64, buffer: &mut [u8]) -> std::io::Result<usize> {
            let start = (offset as usize).min(self.0.len());
            // Short reads on purpose: callers must loop.
            let count = buffer.len().min(self.0.len() - start).min(7_919);
            buffer[..count].copy_from_slice(&self.0[start..start + count]);
            Ok(count)
        }
    }

    fn k1_and_k2_summary(input: crate::gtfszip::ZipInput<'_>) -> String {
        let config = gtfs_config::ValidatorConfig::default();
        let mut prepared = crate::k1_parse::prepare_zip_input(input).unwrap();
        let k1 = crate::k1_parse::parse_prepared_with_limits(
            &mut prepared,
            &config,
            crate::decompress_guard::DEFAULT_DECOMPRESSION_LIMITS,
            None,
        )
        .unwrap();
        let k1_view = format!("{:?}|{:?}", k1.notices, k1.present_files.iter().collect::<std::collections::BTreeSet<_>>());
        let k2 = crate::k2::validate(k1.files, Some(prepared.reader_input()), &config);
        format!("{k1_view}|{:?}", k2.notices)
    }

    #[test]
    fn source_input_matches_byte_input_for_k1_and_k2() {
        for bytes in [
            duplicate_stops_feed(b"stop_id,stop_name,stop_lat,stop_lon\nS1,A,1,1\n", b"broken"),
            duplicate_wrapped_stops_feed(),
            valid_feed_with_unknown_duplicate(),
        ] {
            let from_bytes = k1_and_k2_summary(crate::gtfszip::ZipInput::Bytes(&bytes));
            let source = OwnedSource(bytes.clone());
            let from_source = k1_and_k2_summary(crate::gtfszip::ZipInput::Source(&source));
            assert_eq!(from_bytes, from_source);
        }
    }

    #[test]
    fn unreadable_source_input_gets_the_same_diagnosis_as_bytes() {
        let bytes = b"PK\x03\x04 definitely not a complete zip archive".to_vec();
        let from_bytes = crate::k1_parse::prepare_zip(&bytes).err().unwrap();
        let source = OwnedSource(bytes.clone());
        let from_source =
            crate::k1_parse::prepare_zip_input(crate::gtfszip::ZipInput::Source(&source)).err().unwrap();
        assert_eq!(format!("{from_bytes:?}"), format!("{from_source:?}"));
    }

    /// What web servers append to real feeds after the end record (corpus run 48328651473).
    const APPENDED_PAGE: &[u8] = b"\r\n\r\n<!DOCTYPE html>\r\n<html><body>download</body></html>\r\n";

    fn with_appended_page(mut bytes: Vec<u8>) -> Vec<u8> {
        bytes.extend_from_slice(APPENDED_PAGE);
        bytes
    }

    #[test]
    fn bytes_after_the_end_record_do_not_change_k1_and_k2() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("agency.txt", options).unwrap();
        writer.write_all(b"agency_name,agency_url,agency_timezone\nExample,https://example.com,Etc/UTC\n").unwrap();
        writer.start_file("stops.txt", options).unwrap();
        writer.write_all(b"stop_id,stop_name,stop_lat,stop_lon\nS1,A,1,1\n").unwrap();
        let ordinary = writer.finish().unwrap().into_inner();
        for bytes in [
            ordinary,
            duplicate_stops_feed(b"stop_id,stop_name,stop_lat,stop_lon\nS1,A,1,1\n", b"broken"),
            duplicate_wrapped_stops_feed(),
            valid_feed_with_unknown_duplicate(),
        ] {
            let expected = k1_and_k2_summary(crate::gtfszip::ZipInput::Bytes(&bytes));
            let appended = with_appended_page(bytes);
            assert_eq!(k1_and_k2_summary(crate::gtfszip::ZipInput::Bytes(&appended)), expected);
            let source = OwnedSource(appended);
            assert_eq!(k1_and_k2_summary(crate::gtfszip::ZipInput::Source(&source)), expected);
        }
    }

    #[test]
    fn duplicate_cleaning_keeps_the_first_copy_when_bytes_follow_the_end_record() {
        let bytes = with_appended_page(duplicate_archive(b"central first", b"second", 0));
        let prepared = PreparedZip::open(&bytes).unwrap();
        assert_eq!(prepared.duplicates().len(), 1);
        let mut archive = open(prepared.reader_bytes()).unwrap();
        let mut body = Vec::new();
        archive.by_name("x.txt").unwrap().read_to_end(&mut body).unwrap();
        assert_eq!(body, b"central first");
    }

    #[test]
    fn an_end_record_not_anchored_to_its_directory_is_still_rejected_before_appended_bytes() {
        let mut bytes = duplicate_archive(b"first", b"second", 0);
        let eocd = find_eocd(&bytes).unwrap();
        let size = u32_at(&bytes, eocd + 12).unwrap();
        bytes[eocd + 12..eocd + 16].copy_from_slice(&(size + 1).to_le_bytes());
        let bytes = with_appended_page(bytes);
        assert!(find_eocd(&bytes).is_none());
        assert!(PreparedZip::open(&bytes).is_err());
    }

    #[test]
    fn unix_entry_with_all_zero_attributes_records_no_permissions() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer.start_file("stops.txt", zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(b"stop_id\n1\n").unwrap();
        let mut bytes = writer.finish().unwrap().into_inner();
        let eocd = find_eocd(&bytes).unwrap();
        let central = u32_at(&bytes, eocd + 16).unwrap() as usize;
        bytes[central + 4..central + 6].copy_from_slice(&0x031e_u16.to_le_bytes());
        bytes[central + 38..central + 42].copy_from_slice(&0u32.to_le_bytes());
        let mut archive = open(bytes.as_slice()).unwrap();
        assert_eq!(archive.by_name("stops.txt").unwrap().unix_mode(), None);
        assert!(!parse_test_feed(&bytes).notices.iter().any(|notice| notice.rule_id == "ARC_027"));

        bytes[central + 38..central + 42].copy_from_slice(&(0o100_200_u32 << 16).to_le_bytes());
        let mut archive = open(bytes.as_slice()).unwrap();
        assert_eq!(archive.by_name("stops.txt").unwrap().unix_mode(), Some(0o100_200));
        assert!(parse_test_feed(&bytes).notices.iter().any(|notice| notice.rule_id == "ARC_027"));
    }
