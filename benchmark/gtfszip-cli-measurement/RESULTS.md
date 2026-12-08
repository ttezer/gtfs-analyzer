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
performance improvement. The current CLI integration should not be used to justify
WASM/SDK or K1/K2 integration. Further parser and pipeline work would need its own
measurement and approval.

## Verification

- `cargo build --release -p gtfs-analyzer` passed on the measurement branch.
- `cargo test -p gtfs-pipeline` passed: 933 unit tests plus integration and doc tests.
- `cargo clippy -p gtfs-pipeline --all-targets -- -D warnings` passed.
