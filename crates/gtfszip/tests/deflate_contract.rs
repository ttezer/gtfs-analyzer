use gtfszip::{DeflateDecoder, DeflateErrorKind, DeflateStatus, Error};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/deflate")
}

fn expected_error(name: &str) -> DeflateErrorKind {
    match name {
        "UnexpectedEof" => DeflateErrorKind::UnexpectedEof,
        "ReservedBlockType" => DeflateErrorKind::ReservedBlockType,
        "OversubscribedCodeLengthTree" => DeflateErrorKind::OversubscribedCodeLengthTree,
        "IncompleteCodeLengthTree" => DeflateErrorKind::IncompleteCodeLengthTree,
        "OversubscribedLiteralLengthTree" => DeflateErrorKind::OversubscribedLiteralLengthTree,
        "IncompleteLiteralLengthTree" => DeflateErrorKind::IncompleteLiteralLengthTree,
        "OversubscribedDistanceTree" => DeflateErrorKind::OversubscribedDistanceTree,
        "IncompleteDistanceTree" => DeflateErrorKind::IncompleteDistanceTree,
        "RepeatWithoutPreviousCodeLength" => DeflateErrorKind::RepeatWithoutPreviousCodeLength,
        "CodeLengthRepeatOverrun" => DeflateErrorKind::CodeLengthRepeatOverrun,
        "EndOfBlockCodeMissing" => DeflateErrorKind::EndOfBlockCodeMissing,
        "ReservedLiteralLengthSymbol" => DeflateErrorKind::ReservedLiteralLengthSymbol,
        "ReservedDistanceSymbol" => DeflateErrorKind::ReservedDistanceSymbol,
        "DistanceBeforeOutputStart" => DeflateErrorKind::DistanceBeforeOutputStart,
        "StoredLengthComplementMismatch" => DeflateErrorKind::StoredLengthComplementMismatch,
        other => panic!("unknown expected DEFLATE error kind {other}"),
    }
}

fn decode(
    input: &[u8],
    input_chunk_size: usize,
    output_chunk_size: usize,
) -> Result<(Vec<u8>, u64), DeflateErrorKind> {
    let mut decoder = DeflateDecoder::new();
    let mut output = Vec::new();
    let mut output_chunk = vec![0u8; output_chunk_size];
    let mut next_input = 0usize;
    let mut pending_start = 0usize;
    let mut pending_end = 0usize;
    let mut consumed_total = 0usize;

    loop {
        if pending_start == pending_end && next_input < input.len() {
            pending_start = next_input;
            pending_end = (next_input + input_chunk_size).min(input.len());
            next_input = pending_end;
        }
        let is_final = pending_end == input.len();
        let result = decoder
            .process(
                &input[pending_start..pending_end],
                &mut output_chunk,
                is_final,
            )
            .map_err(|error| match error {
                Error::InvalidDeflate(kind) => kind,
                other => panic!("unexpected error variant: {other}"),
            })?;
        pending_start += result.input_consumed;
        consumed_total += result.input_consumed;
        output.extend_from_slice(&output_chunk[..result.output_written]);

        match result.status {
            DeflateStatus::NeedInput => {
                assert_eq!(
                    pending_start, pending_end,
                    "decoder asked for input before consuming the chunk"
                );
                assert!(next_input < input.len(), "decoder asked past final input");
            }
            DeflateStatus::NeedOutput | DeflateStatus::BlockBoundary => {}
            DeflateStatus::Done => {
                assert_eq!(
                    pending_start, pending_end,
                    "trailing bytes remain in the offered chunk"
                );
                assert_eq!(
                    next_input,
                    input.len(),
                    "trailing bytes were not offered to the decoder"
                );
                assert_eq!(
                    consumed_total,
                    input.len(),
                    "compressed input has trailing bytes"
                );
                assert_eq!(result.bit_position.div_ceil(8), input.len() as u64);
                return Ok((output, result.bit_position));
            }
        }
    }
}

#[test]
fn deflate_fixtures_match_manifest_in_one_shot_and_streaming_modes() {
    let root = fixture_root();
    let manifest: Value = serde_json::from_slice(
        &fs::read(root.join("manifest.json")).expect("read DEFLATE fixture manifest"),
    )
    .expect("parse DEFLATE fixture manifest");

    for case in manifest["cases"].as_array().expect("manifest cases") {
        let name = case["file"].as_str().expect("fixture filename");
        let compressed = fs::read(root.join(name)).expect("read compressed fixture");
        let valid = case["category"] == "valid";
        let expected_kind = if valid {
            None
        } else {
            Some(expected_error(
                case["expected_error_kind"]
                    .as_str()
                    .expect("invalid fixture error kind"),
            ))
        };

        for (chunk_size, output_size) in [(compressed.len().max(1), 4096), (1, 7)] {
            let actual = decode(&compressed, chunk_size, output_size);
            if let Some(expected_kind) = expected_kind {
                assert_eq!(actual.unwrap_err(), expected_kind, "fixture {name}");
            } else {
                let (actual, _) = actual.expect("valid fixture should decode");
                let expected_name = case["expected_output_file"]
                    .as_str()
                    .expect("valid fixture expected output");
                let expected = fs::read(root.join(expected_name)).expect("read expected output");
                assert_eq!(actual, expected, "fixture {name}");
            }
        }
    }
}

#[test]
fn match_can_cross_from_prior_call_history_into_current_output() {
    let root = fixture_root();
    let compressed = fs::read(root.join("stream_boundary_distance_100.deflate"))
        .expect("read output-boundary fixture");
    let expected = fs::read(root.join("stream_boundary_distance_100.expected"))
        .expect("read output-boundary expected bytes");

    let (actual, _) =
        decode(&compressed, compressed.len(), 60).expect("stream-boundary fixture should decode");
    assert_eq!(actual, expected);
}
