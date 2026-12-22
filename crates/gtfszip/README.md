# gtfszip

A ZIP reader and DEFLATE decoder for GTFS feeds, with no dependencies. It is the archive
reader of [GTFS Analyzer](https://github.com/ttezer/gtfs-analyzer) and replaces the
general-purpose `zip` and `flate2` crates there.

- Reads through a `RandomAccessSource` (`FileSource`, `MemorySource`, or your own type), so the
  whole archive never has to be in memory. The analyzer's browser build reads a `Blob` this way.
- Stored and DEFLATE entries, ZIP64 archives, data descriptors; CRC32 and size verification.
- Explicit resource limits for entry counts and central-directory metadata.
- Safe Rust only (`#![forbid(unsafe_code)]`).
- Out of scope: writing archives, encryption, and general-purpose extraction.

Add it to a project with `cargo add gtfszip`.

The API is pre-1.0 and follows the analyzer's version; breaking changes may come in any release.

```rust,no_run
use gtfszip::{FileSource, ZipArchive};
use std::io::Read;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let archive = ZipArchive::open(FileSource::open("feed.zip")?)?;
    let index = archive
        .entries()
        .iter()
        .position(|entry| entry.raw_name == b"stops.txt")
        .ok_or("stops.txt is missing")?;
    let mut reader = archive.open_entry(index)?;
    let mut text = String::new();
    reader.read_to_string(&mut text)?;
    reader.finish()?; // checks CRC32 and sizes
    println!("{} bytes", text.len());
    Ok(())
}
```

## Development

- `cargo test -p gtfszip`: fixture manifests, DEFLATE and GTFS policy tests (`tests/fixtures/`).
- Fuzzing (nightly, development only): `cd crates/gtfszip && cargo +nightly fuzz run raw_deflate`.
  The four targets are `central_directory`, `raw_deflate`, `open_entry_finish` and
  `gtfs_archive`. Keep runs small, for example
  `-- -rss_limit_mb=512 -malloc_limit_mb=256 -max_len=65536 -timeout=10 -max_total_time=60`.
- `tools/deflate-bench/` compares the decoder with reference implementations over a corpus.

Run the fuzz targets again after any change to `src/deflate.rs` or `src/index.rs`: this code
is the first to parse untrusted input.
