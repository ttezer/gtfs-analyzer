#!/usr/bin/env python3
"""Interleaved CLI timing for the gtfszip stage 8 acceptance check.

Runs a base binary and a candidate binary on one feed: one untimed warm-up each, then
N pairs in alternating order (base/candidate, candidate/base, ...). Wall time is taken
around the process; peak memory comes from /usr/bin/time (-v on Linux, -l on macOS).
The two warm-up reports are compared with `engine_commit` removed, so the timing is
only read as a like-for-like comparison when both builds produce the same report.

Writes <out>.json (every run plus the summary) and <out>.md (one table).
"""
import argparse
import hashlib
import json
import os
import platform
import re
import statistics
import subprocess
import tempfile
import sys
import time
from pathlib import Path

LINUX = platform.system() == "Linux"
ENGINE_COMMIT = re.compile(rb'"engine_commit":"[^"]*"')


def host_info():
    info = {"system": platform.system(), "machine": platform.machine(), "cpus": os.cpu_count()}
    try:
        if LINUX:
            text = Path("/proc/cpuinfo").read_text()
            m = re.search(r"model name\s*:\s*(.+)", text)
            info["cpu_model"] = m.group(1).strip() if m else None
            mem = Path("/proc/meminfo").read_text()
            info["mem_total_kb"] = int(re.search(r"MemTotal:\s+(\d+)", mem).group(1))
        else:
            info["cpu_model"] = subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"],
                                               capture_output=True, text=True).stdout.strip()
    except (OSError, AttributeError, ValueError):
        pass
    return info


def peak_rss_bytes(time_text):
    if LINUX:
        m = re.search(r"Maximum resident set size \(kbytes\): (\d+)", time_text)
        return int(m.group(1)) * 1024 if m else None
    m = re.search(r"(\d+)\s+maximum resident set size", time_text)
    return int(m.group(1)) if m else None


def report_hash(path):
    data = Path(path).read_bytes()
    return hashlib.sha256(ENGINE_COMMIT.sub(b"", data)).hexdigest(), len(data)


def run_once(binary, feed, today, keep_output):
    out_fd, out_path = tempfile.mkstemp(suffix=".json") if keep_output else (None, os.devnull)
    if out_fd is not None:
        os.close(out_fd)
    time_fd, time_path = tempfile.mkstemp(suffix=".time")
    os.close(time_fd)
    cmd = [binary, "validate", "--json", "--today", today, feed]
    if LINUX:
        cmd = ["/usr/bin/time", "-v", "-o", time_path] + cmd
        stderr_target = subprocess.DEVNULL
    else:
        cmd = ["/usr/bin/time", "-l"] + cmd
        stderr_target = open(time_path, "w")
    with open(out_path, "wb") as sink:
        t0 = time.monotonic()
        code = subprocess.run(cmd, stdout=sink, stderr=stderr_target).returncode
        wall = time.monotonic() - t0
    if not LINUX:
        stderr_target.close()
    time_text = Path(time_path).read_text(errors="replace")
    os.unlink(time_path)
    record = {"wall_s": round(wall, 3), "peak_rss_bytes": peak_rss_bytes(time_text), "exit": code}
    if keep_output:
        record["report_sha256"], record["report_bytes"] = report_hash(out_path)
        os.unlink(out_path)
    return record


def spread(values):
    return {"median": round(statistics.median(values), 3), "min": round(min(values), 3),
            "max": round(max(values), 3), "n": len(values)}


def verdict(median_delta):
    if median_delta <= 5:
        return "within the 5% target"
    if median_delta <= 10:
        return "above the 5% target, within the 10% ceiling"
    return "above the 10% ceiling"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--candidate", required=True)
    ap.add_argument("--feed", required=True)
    ap.add_argument("--feed-id", required=True)
    ap.add_argument("--pairs", type=int, required=True)
    ap.add_argument("--today", required=True)
    ap.add_argument("--out", required=True, help="output path without extension")
    args = ap.parse_args()

    binaries = {"base": args.base, "candidate": args.candidate}
    runs = []

    def go(variant, pair, keep_output=False):
        rec = run_once(binaries[variant], args.feed, args.today, keep_output)
        rec.update({"variant": variant, "pair": pair})
        runs.append(rec)
        print(json.dumps(rec), flush=True)

    go("base", "warmup", keep_output=True)
    go("candidate", "warmup", keep_output=True)
    for i in range(1, args.pairs + 1):
        order = ("base", "candidate") if i % 2 else ("candidate", "base")
        for variant in order:
            go(variant, i)

    warm = {r["variant"]: r for r in runs if r["pair"] == "warmup"}
    parity = (warm["base"]["report_sha256"] == warm["candidate"]["report_sha256"]
              and warm["base"]["exit"] == warm["candidate"]["exit"])
    timed = [r for r in runs if r["pair"] != "warmup"]
    by_pair = {}
    for r in timed:
        by_pair.setdefault(r["pair"], {})[r["variant"]] = r
    deltas = [round((p["candidate"]["wall_s"] / p["base"]["wall_s"] - 1) * 100, 2)
              for _, p in sorted(by_pair.items())]
    summary = {
        "feed_id": args.feed_id,
        "feed_bytes": Path(args.feed).stat().st_size,
        "host": host_info(),
        "report_parity": parity,
        "warmup": warm,
        "exit_codes": sorted({r["exit"] for r in runs}),
        "wall_s": {v: spread([r["wall_s"] for r in timed if r["variant"] == v]) for v in binaries},
        "peak_rss_gb": {v: spread([r["peak_rss_bytes"] / 1e9 for r in timed
                                    if r["variant"] == v and r["peak_rss_bytes"]]) for v in binaries},
        "pair_delta_pct": deltas,
        "median_delta_pct": round(statistics.median(deltas), 2),
    }
    summary["verdict"] = verdict(summary["median_delta_pct"]) if parity else "report parity failed"
    Path(args.out + ".json").write_text(json.dumps({"summary": summary, "runs": runs}, indent=2))

    w, m = summary["wall_s"], summary["peak_rss_gb"]
    lines = [
        f"### CLI · {args.feed_id} ({summary['feed_bytes'] / 1e6:.0f} MB) · {args.pairs} interleaved pairs",
        "",
        f"Host: {summary['host'].get('cpu_model')} · {summary['host'].get('cpus')} CPUs. "
        f"Report parity (warm-up, engine_commit removed): **{'identical' if parity else 'DIFFERENT'}**. "
        f"Exit codes: {summary['exit_codes']}.",
        "",
        "| | base median [min, max] | candidate median [min, max] |",
        "|---|---|---|",
        f"| Wall time (s) | {w['base']['median']} [{w['base']['min']}, {w['base']['max']}] "
        f"| {w['candidate']['median']} [{w['candidate']['min']}, {w['candidate']['max']}] |",
        f"| Peak RSS (GB) | {m['base']['median']} [{m['base']['min']}, {m['base']['max']}] "
        f"| {m['candidate']['median']} [{m['candidate']['min']}, {m['candidate']['max']}] |",
        "",
        f"Pair deltas (candidate vs base): {', '.join(f'{d:+.2f}%' for d in deltas)} → "
        f"median **{summary['median_delta_pct']:+.2f}%** ({summary['verdict']}).",
        "",
    ]
    Path(args.out + ".md").write_text("\n".join(lines))
    print("\n".join(lines))
    # Timing is meaningless if the two builds disagree: make the job fail.
    sys.exit(0 if parity else 2)


if __name__ == "__main__":
    main()
