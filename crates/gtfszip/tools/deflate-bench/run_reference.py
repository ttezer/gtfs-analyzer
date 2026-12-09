#!/usr/bin/env python3
"""Run each reference case under macOS /usr/bin/time and persist JSONL records."""

import argparse
import json
import re
import subprocess
import tempfile
from pathlib import Path


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bods-archive", required=True)
    parser.add_argument("--medium-archive", required=True)
    parser.add_argument("--small-archive", required=True)
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--write-buffer-size", type=int, default=64 * 1024)
    parser.add_argument(
        "--only",
        choices=["bods_stop_times", "medium_stop_times", "small_feed_all_entries"],
        help="run a single case, useful for adding more repetitions without rerunning all inputs",
    )
    parser.add_argument(
        "--compare-gtfszip",
        action="store_true",
        help="alternate decode-only samples for miniz_oxide and the new gtfszip decoder in one process",
    )
    parser.add_argument(
        "--record", type=Path, default=Path("results/minizoxide-baseline.jsonl")
    )
    args = parser.parse_args()
    if args.runs < 5:
        parser.error("--runs must be at least 5")

    project_root = Path(__file__).resolve().parents[2]
    manifest = project_root / "tools/deflate-bench/Cargo.toml"
    subprocess.run(["cargo", "build", "--release", "--manifest-path", str(manifest)], check=True)
    binary = project_root / "tools/deflate-bench/target/release/gtfszip-deflate-bench"
    args.record.parent.mkdir(parents=True, exist_ok=True)

    cases = [
        ("bods_stop_times", args.bods_archive, "stop_times.txt"),
        ("medium_stop_times", args.medium_archive, "stop_times.txt"),
        ("small_feed_all_entries", args.small_archive, "*"),
    ]
    if args.only:
        cases = [case for case in cases if case[0] == args.only]
    with tempfile.TemporaryDirectory(prefix="gtfszip-deflate-bench-") as temp_name:
        temp_dir = Path(temp_name)
        for label, archive, selector in cases:
            scratch_record = temp_dir / f"{label}.jsonl"
            command = [
                "/usr/bin/time",
                "-l",
                str(binary),
                "--case",
                f"{label}={archive}#{selector}",
                "--runs",
                str(args.runs),
                "--record",
                str(scratch_record),
                "--write-buffer-size",
                str(args.write_buffer_size),
            ]
            if args.compare_gtfszip:
                command.append("--compare-gtfszip")
            result = subprocess.run(command, capture_output=True, text=True)
            if result.returncode:
                raise SystemExit(
                    f"{label} failed ({result.returncode})\n{result.stderr}\n{result.stdout}"
                )

            match = re.search(r"(\d+)\s+maximum resident set size", result.stderr)
            if not match:
                match = re.search(r"maximum resident set size\s+(\d+)", result.stderr)
            if not match:
                raise SystemExit(f"could not parse /usr/bin/time -l RSS for {label}:\n{result.stderr}")
            peak_rss_bytes = int(match.group(1))
            records = [json.loads(line) for line in result.stdout.splitlines() if line.strip()]
            with args.record.open("a", encoding="utf-8") as output:
                for record in records:
                    record["process_peak_rss_bytes_time_l"] = peak_rss_bytes
                    record["process_peak_rss_source"] = "/usr/bin/time -l"
                    output.write(json.dumps(record, separators=(",", ":")) + "\n")
                    print(
                        f"{label}: {record['metric']} median={record.get('median_ns', record.get('median_delta_ns'))} ns; "
                        f"peak RSS={peak_rss_bytes} bytes"
                    )

    print(f"appended records to {args.record}")


if __name__ == "__main__":
    main()
