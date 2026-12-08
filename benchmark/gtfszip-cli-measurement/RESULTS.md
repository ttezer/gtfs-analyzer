# gtfszip CLI Measurement

Date: 2026-12-08

Analyzer baseline: `7e9088e988d99dc779136baaa97d17a8c4b8fa50`.
The measurement branch is based on that commit and adapts only the CLI pipeline's ZIP reader.

## Corpus parity

All 831 files in the local ZIP corpus were validated by both release binaries with
`validate --json --today 20261206`. For every file, the full JSON SHA-256 and process
exit code matched. Differences: **0**. This includes the two non-ZIP candidates.

The run summary was written to `/tmp/gtfszip-corpus-parity.jsonl`; the full per-feed
record is intentionally not checked in.

## BODS measurement

Input: local `latest (4).zip`, 2,155,595,192 bytes. Both binaries used
`GTFS_CLI_TIMING=1 GTFS_MEM_STEPS=1`, `/usr/bin/time -l`,
`validate --json --today 20261206`, and the same feed. Output went to `/dev/null` for
the resource-only repetitions. The first pair also captured full JSON output.

| Pair | Condition/order | Main real (s) | gtfszip real (s) | Main max RSS (bytes) | gtfszip max RSS (bytes) | Main peak footprint (bytes) | gtfszip peak footprint (bytes) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | central-directory fuzz running; main then gtfszip | 161.89 | 165.80 | 6,585,516,032 | 6,673,563,648 | 10,480,888,800 | 10,576,849,816 |
| 2 | central-directory fuzz running; main then gtfszip | 168.97 | 181.06 | 6,851,788,800 | 5,571,231,744 | 10,124,847,592 | 10,489,260,880 |
| 3 | no fuzz target running; main then gtfszip | 172.71 | 195.54 | 6,282,067,968 | 4,722,212,864 | 10,796,461,048 | 10,272,582,312 |
| 4 | no fuzz target running; gtfszip then main | 159.33 | 202.17 | 6,855,049,216 | 5,594,365,952 | 10,339,019,504 | 10,553,224,016 |

The first pair's full JSON outputs were byte-identical. Both had SHA-256
`41dc04b97405d897d6004acfcc6a0b19839a5ba0ddc8157b5b93dfafe11ce905`.

Across these four observations, median wall time was 165.43 s for main and 188.30 s
for gtfszip (+13.8%). Median maximum RSS was 6.72 GB for main and 5.58 GB for gtfszip;
median peak footprint was 10.41 GB and 10.52 GB respectively. The wall-time and memory
results vary substantially between runs, so they do not establish a stable end-to-end
performance improvement. The observed median time exceeds the agreed +10% ceiling.
The current CLI integration should not be used to justify WASM/SDK or K1/K2 integration.

## BODS profile

`xctrace` was unavailable because this machine has Command Line Tools but no full Xcode.
Both release binaries were instead sampled with macOS `/usr/bin/sample` for 180 seconds
at a 1 ms interval, with the same feed and validation options. Sampling adds runtime
overhead; these runs are used for stack diagnosis, not as the wall-time benchmark. Raw
profiles remain at `/tmp/gtfszip-main-profile.txt` and
`/tmp/gtfszip-branch-profile.txt`.

| Timer | Main (s) | gtfszip (s) | Difference |
| --- | ---: | ---: | ---: |
| K2 validation | 72.787 | 73.450 | +0.663 |
| K2 shapes | 30.515 | 30.440 | -0.075 |
| K2 stop_times | 39.480 | 40.009 | +0.529 |
| K2 trips | 2.258 | 2.483 | +0.225 |
| K6 analytics | 76.265 | 72.313 | -3.952 |

The profiles show the expected implementation frames: main has `miniz_oxide` and the
`zip` reader; gtfszip has `EntryReader::read_chunk`, the DEFLATE/Huffman decoder, and
software CRC. After excluding sampled wait/timer frames, the leaf stack samples are
not function wall times; they provide only a rough CPU-share signal for the profiled run.
Of 184,389 non-wait main leaf samples,
12,595 (6.83%) are `miniz_oxide`, 3,852 (2.09%) are ZIP reader, and 70 (0.04%) are
`crc32fast`. Of 179,569 non-wait gtfszip leaf samples, 4,994 (2.78%) are decoder,
4,698 (2.62%) are `read_chunk`, and 2,781 (1.55%) are CRC. These samples do not identify
a single new layer consuming the extra 23 seconds. More importantly, the profiled stage
timers do not reproduce that slowdown: K2 differs by 0.66 seconds, while K6 is faster in
the gtfszip profile. The unprofiled slowdown therefore remains unexplained and needs a
controlled rerun before optimizing the decoder, CRC, or adapter.

## Memory interpretation

The reader-only 2.23 MiB RSS measurement describes gtfszip's working set, not analyzer
RSS. On this Unix CLI, `read_feed` memory-maps the compressed ZIP for both implementations;
the adapter borrows the same byte slice and does not make a second ZIP copy. For the large
BODS tables, K1 reads a bounded probe and K2 consumes entries with the incremental
`ZipCsvReader`. K2 still retains parsed rows and validation indexes in memory. Replacing
the ZIP reader does not remove those analyzer allocations, so the reader-only result cannot
be presented as a CLI memory saving. It is also inaccurate to say the whole decompressed
text of each large table is passed to K1/K2 as one `Vec`: this path streams the table text
and retains the parsed structures instead.

## Verification

- `cargo build --release -p gtfs-analyzer` passed on the measurement branch.
- `cargo test -p gtfs-pipeline` passed: 933 unit tests plus integration and doc tests.
- `cargo clippy -p gtfs-pipeline --all-targets -- -D warnings` passed.
