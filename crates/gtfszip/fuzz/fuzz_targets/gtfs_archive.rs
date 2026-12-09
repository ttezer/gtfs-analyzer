#![no_main]

use gtfszip::{DuplicateComparisonLimits, GtfsArchive, MemorySource};
use libfuzzer_sys::fuzz_target;

const MAX_ENTRY_OUTPUT: u64 = 256 * 1024;

fuzz_target!(|data: &[u8]| {
    let limits = DuplicateComparisonLimits {
        max_total_decompressed: MAX_ENTRY_OUTPUT,
        max_entry_decompressed: MAX_ENTRY_OUTPUT,
        ratio_floor: 8 * 1024,
        max_ratio: 100,
    };
    let archive = match GtfsArchive::open_with_duplicate_limits(
        MemorySource::new(data.to_vec()),
        limits,
    ) {
        Ok(archive) => archive,
        Err(_) => return,
    };
    for entry in archive.entries() {
        if archive
            .entry_info(entry.index)
            .map_or(true, |info| info.uncompressed_size > MAX_ENTRY_OUTPUT)
        {
            continue;
        }
        let mut reader = match archive.open_entry(entry.index) {
            Ok(reader) => reader,
            Err(_) => continue,
        };
        let mut output = [0u8; 4096];
        let mut total = 0u64;
        let mut complete = false;
        loop {
            match reader.read_chunk(&mut output) {
                Ok(0) => {
                    complete = true;
                    break;
                }
                Ok(count) => {
                    total = total.saturating_add(count as u64);
                    if total > MAX_ENTRY_OUTPUT {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        if complete {
            let _ = reader.finish();
        }
    }
});
