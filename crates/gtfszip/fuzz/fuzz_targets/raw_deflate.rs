#![no_main]

use gtfszip::{DeflateDecoder, DeflateStatus};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut decoder = DeflateDecoder::new();
    let mut input_offset = 0usize;
    let mut output = [0u8; 8192];
    let mut steps = 0usize;
    while steps < 20_000 {
        steps += 1;
        let result = match decoder.process(&data[input_offset..], &mut output, true) {
            Ok(result) => result,
            Err(_) => break,
        };
        input_offset = input_offset.saturating_add(result.input_consumed);
        if result.status == DeflateStatus::Done {
            break;
        }
        // Keep calling after the input is used up: the decoder may still hold buffered bits for
        // later blocks. A block boundary is progress even when the call consumed and wrote nothing.
        if result.input_consumed == 0
            && result.output_written == 0
            && result.status != DeflateStatus::BlockBoundary
        {
            break;
        }
    }
});
