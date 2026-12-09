#![no_main]

use gtfszip::{index_source, IndexLimits, MemorySource};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let source = MemorySource::new(data.to_vec());
    let _ = index_source(&source, IndexLimits::default());
});
