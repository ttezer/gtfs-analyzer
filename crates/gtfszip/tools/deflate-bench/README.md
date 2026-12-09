# DEFLATE reference benchmark

This development-only tool locates ZIP entry ranges from the central directory,
then reads only each entry's compressed byte range. The `zip` crate is used only
to locate metadata and the local data offset; entry contents are decoded with
`flate2::read::DeflateDecoder` directly, without ZIP CRC processing.

The decoder input buffer is fixed at 64 KiB. The discard/output buffer defaults
to 64 KiB and can be changed with `--write-buffer-size` to compare caller
buffer sizes while keeping both decoders on the same size.
Each case runs five or more paired samples: decode to `io::sink()`, decode with
`crc32fast`, decode with the production crate's `unsafe`-free slicing-by-16 CRC32, and the
paired incremental CRC costs. A SHA-256 hash covers the compressed range (or
the ordered, framed ranges for a whole feed). The wrapper runs each case under
macOS `/usr/bin/time -l` and adds its peak RSS to every JSONL record. The small
feed case is required to contain more than 10 entries and less than 1 MB of
uncompressed data; its records include median/min/max microseconds per entry.

Example:

```sh
python3 tools/deflate-bench/run_reference.py \
  --bods-archive "$HOME/Downloads/latest (4).zip" \
  --medium-archive /path/to/corpus/mdb-2904.zip \
  --small-archive /path/to/corpus/mdb-2045.zip \
  --runs 5 \
  --write-buffer-size 65536 \
  --record results/minizoxide-baseline.jsonl
```

The result file records compressed-range hashes, crate and Rust versions, CPU,
all timing samples, median/min/max, decoded throughput, and process peak RSS.

To compare every Stored and Deflate entry in a ZIP corpus against reference
output hashes and CRC32 using deterministic variable input and output chunks
from 1 to 8 KiB (the first argument may be either a corpus directory or one ZIP
file):

```sh
cargo run --release --manifest-path tools/deflate-bench/Cargo.toml \
  --bin verify_corpus -- /path/to/corpus/zips \
  results/deflate-corpus-verification.jsonl
```

The verifier records one JSONL row per supported entry and a final summary.
Stored entries are read directly; Deflate entries use miniz as the reference.
Candidate rows include diagnostics returned by `finish()`. Files that are not
ZIP archives are recorded as skipped archives.

To compare the GTFS path/root/table/duplicate selection policy against the
current analyzer implementation on the same corpus:

```sh
cargo run --release --manifest-path tools/deflate-bench/Cargo.toml \
  --bin compare_gtfs_policy -- /path/to/corpus/zips \
  results/gtfs-policy-comparison.jsonl
```

This checks wrapper-root selection, all analyzer-known table names,
`locations.geojson`, subdirectory text files, case-sensitive nested ZIP names,
and duplicate copy groups. It does not emit ARC notices; notice mapping belongs
to the analyzer adapter.
