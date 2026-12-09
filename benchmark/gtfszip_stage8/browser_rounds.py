#!/usr/bin/env python3
"""Rotating browser timing for the gtfszip stage 8 acceptance check.

Each round runs every variant once through browser_run.mjs; the starting variant rotates
per round so no variant always runs first. Result reports are compared across variants
with `engine_commit` removed.

Variants:
  base        base UI build, ?wasm64=1
  cand-bytes  candidate UI build, ?wasm64=1 (ZIP copied into WASM, read by gtfszip)
  cand-blob   candidate UI build, ?wasm64=1&gtfszip-blob=1 (ZIP stays a Blob)

Writes <out>.json and <out>.md.
"""
import argparse
import hashlib
import json
import re
import statistics
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ENGINE_COMMIT = re.compile(rb'"engine_commit":"[^"]*"')
STAGE = re.compile(r"\[time\] (\w+): \+(\d+)ms")


def stage_ms(summary, name):
    for s in summary.get("stages") or []:
        m = STAGE.match(s["stage"])
        if m and m.group(1) == name:
            return int(m.group(2))
    return None


def spread(values):
    values = [v for v in values if v is not None]
    if not values:
        return None
    return {"median": round(statistics.median(values), 3), "min": round(min(values), 3),
            "max": round(max(values), 3), "n": len(values)}


def fmt(sp):
    return "—" if not sp else f"{sp['median']} [{sp['min']}, {sp['max']}]"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--feed", required=True)
    ap.add_argument("--feed-id", required=True)
    ap.add_argument("--base-dist", required=True)
    ap.add_argument("--cand-dist", required=True)
    ap.add_argument("--variants", required=True, help="comma-separated: base,cand-bytes,cand-blob")
    ap.add_argument("--rounds", type=int, required=True)
    ap.add_argument("--out", required=True, help="output path without extension")
    args = ap.parse_args()

    setup = {
        "base": (args.base_dist, "wasm64=1"),
        "cand-bytes": (args.cand_dist, "wasm64=1"),
        "cand-blob": (args.cand_dist, "wasm64=1&gtfszip-blob=1"),
    }
    variants = [v.strip() for v in args.variants.split(",") if v.strip()]
    for v in variants:
        if v not in setup:
            sys.exit(f"unknown variant {v}")

    runs = []
    report = Path(args.out + ".report.json")
    for i in range(1, args.rounds + 1):
        k = (i - 1) % len(variants)
        for v in variants[k:] + variants[:k]:
            dist, query = setup[v]
            report.unlink(missing_ok=True)
            proc = subprocess.run(["node", str(HERE / "browser_run.mjs"), args.feed, dist, query, str(report)],
                                  capture_output=True, text=True)
            line = next((l for l in proc.stdout.splitlines() if l.startswith("SUMMARY ")), None)
            summary = json.loads(line[len("SUMMARY "):]) if line else None
            digest = None
            if report.exists() and report.stat().st_size:
                digest = hashlib.sha256(ENGINE_COMMIT.sub(b"", report.read_bytes())).hexdigest()
            report.unlink(missing_ok=True)
            rec = {"round": i, "variant": v, "exit": proc.returncode, "report_sha256": digest, "summary": summary}
            if summary is None:
                rec["log_tail"] = (proc.stdout + proc.stderr)[-3000:]
            runs.append(rec)
            brief = {k2: (summary or {}).get(k2) for k2 in ("ok", "why", "wall_s", "peak_wasm_gb")}
            print(json.dumps({"round": i, "variant": v, "exit": proc.returncode, **brief}), flush=True)

    ok = [r for r in runs if r["summary"] and r["summary"].get("ok")]
    digests = sorted({r["report_sha256"] for r in ok})
    engines = sorted({str((r["summary"].get("meta") or {}).get("engine")) for r in ok})
    per_variant = {}
    for v in variants:
        rr = [r for r in ok if r["variant"] == v]
        per_variant[v] = {
            "ok_runs": len(rr),
            "all_runs": sum(1 for r in runs if r["variant"] == v),
            "wall_s": spread([r["summary"]["wall_s"] for r in rr]),
            "k2_ms": spread([stage_ms(r["summary"], "K2") for r in rr]),
            "peak_wasm_gb": spread([r["summary"]["peak_wasm_gb"] for r in rr]),
        }
    # Paired deltas per round against `base`, when both ran in that round.
    deltas = {}
    for v in variants:
        if v == "base":
            continue
        d = []
        for i in range(1, args.rounds + 1):
            b = next((r for r in ok if r["round"] == i and r["variant"] == "base"), None)
            c = next((r for r in ok if r["round"] == i and r["variant"] == v), None)
            if b and c:
                d.append(round((c["summary"]["wall_s"] / b["summary"]["wall_s"] - 1) * 100, 2))
        deltas[v] = {"pair_delta_pct": d, "median_delta_pct": round(statistics.median(d), 2) if d else None}

    result = {"feed_id": args.feed_id, "feed_bytes": Path(args.feed).stat().st_size, "rounds": args.rounds,
              "report_parity": len(digests) == 1 and len(ok) == len(runs), "distinct_reports": len(digests),
              "engines": engines, "per_variant": per_variant, "deltas": deltas}
    Path(args.out + ".json").write_text(json.dumps({"summary": result, "runs": runs}, indent=2))

    lines = [
        f"### Browser (wasm64) · {args.feed_id} ({result['feed_bytes'] / 1e6:.0f} MB) · {args.rounds} rotating rounds",
        "",
        f"Completed runs: {len(ok)}/{len(runs)}. Distinct reports among completed runs: {len(digests)} "
        f"(**{'identical' if result['report_parity'] else 'CHECK'}**). Engine: {', '.join(engines)}.",
        "",
        "| Variant | Runs ok | Wall time (s) median [min, max] | K2 (ms) | Peak WASM (GB) | Median delta vs base |",
        "|---|---|---|---|---|---|",
    ]
    for v in variants:
        p = per_variant[v]
        md = deltas.get(v, {}).get("median_delta_pct")
        lines.append(f"| {v} | {p['ok_runs']}/{p['all_runs']} | {fmt(p['wall_s'])} | {fmt(p['k2_ms'])} "
                     f"| {fmt(p['peak_wasm_gb'])} | {'—' if md is None else f'{md:+.2f}%'} |")
    for v, d in deltas.items():
        lines.append("")
        lines.append(f"{v} pair deltas: {', '.join(f'{x:+.2f}%' for x in d['pair_delta_pct']) or 'none'}")
    failed = [r for r in runs if not (r["summary"] and r["summary"].get("ok"))]
    for r in failed:
        why = (r["summary"] or {}).get("why") or f"exit {r['exit']}, no summary"
        lines.append(f"\nRound {r['round']} {r['variant']} did not complete: {why}.")
    lines.append("")
    Path(args.out + ".md").write_text("\n".join(lines))
    print("\n".join(lines))
    # A failed run or a differing report makes the job fail; the tables are still written.
    sys.exit(0 if result["report_parity"] else 2)


if __name__ == "__main__":
    main()
