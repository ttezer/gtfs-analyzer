#![no_main]

use gtfszip::{MemorySource, ZipArchive};
use libfuzzer_sys::fuzz_target;

const MAX_ENTRY_OUTPUT: u64 = 256 * 1024;

fuzz_target!(|data: &[u8]| {
    let archive = match ZipArchive::open(MemorySource::new(data.to_vec())) {
        Ok(archive) => archive,
        Err(_) => return,
    };
    for (index, info) in archive.entries().iter().enumerate() {
        if info.uncompressed_size > MAX_ENTRY_OUTPUT {
            continue;
        }
        let mut reader = match archive.open_entry(index) {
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
