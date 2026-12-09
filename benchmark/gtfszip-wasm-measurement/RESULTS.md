# gtfszip Blob reading in the wasm64 browser path

Full report (Turkish): `../gtfszip/results/wasm-gece-raporu.md`.

- CLI, 831 corpus files: JSON (minus `engine_commit`) and exit codes identical to `main` @ `7e9088e98`.
- Browser, BODS (`latest (4).zip`, 2.16 GB): result JSON (287 MB) byte-identical to `main`.
  WASM memory after K2: 11.53 GB (main) vs 9.37 GB (Blob). Peak: 12.99 GB vs 13.14 GB, because the
  peak is reached in K7/result serialization, where `main` reuses the freed ZIP copy.
- Medium feed (mdb-3358, 120 MB), alternating 3+3 runs: 19.4 s vs 20.1 s (+3%), identical JSON.
- `cargo test --workspace`: 1,529 passed; clippy `-D warnings` clean (native and wasm32).
- Enabled only with `?gtfszip-blob=1` on the wasm64-serial engine; default behaviour unchanged.
