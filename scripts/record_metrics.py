#!/usr/bin/env python3
"""Append one row to METRICS.md for a released version.

Run by .github/workflows/metrics.yml right after each version-bump tag
push. Records clean release build time, the parse/typecheck/gen_img
checkpoint timings + peak heap from `cargo bench --bench benchmark`,
and fic's own SLOC (see sloc.py). Other checkpoints (resolve, emit_sdf,
emit_dot, emit_xta) run as part of the same `cargo bench` invocation
but aren't recorded here — these three are the pipeline stages that
matter for tracking build/runtime health over time.
"""

import argparse
import re
from datetime import date
from pathlib import Path

CHECKPOINTS = ["parse", "typecheck", "gen_img"]


def build_header() -> str:
    cols = ["Version", "Date", "Build (s)", "SLOC"]
    cols += [f"{c} time" for c in CHECKPOINTS]
    cols += [f"{c} heap" for c in CHECKPOINTS]
    header = "| " + " | ".join(cols) + " |\n"
    header += "|" + "---|" * len(cols) + "\n"
    return header


def extract(text: str) -> tuple[dict[str, str], dict[str, str]]:
    heap = {}
    for m in re.finditer(
        r"checkpoint (\w+)\s+peak heap: (\d+) bytes \(([\d.]+) (\w+)\)", text
    ):
        heap[m.group(1)] = f"{m.group(3)} {m.group(4)}"

    timing = {}
    for m in re.finditer(
        r"checkpoint: (\w+) \(datadiode\)\s+time:\s+\[\S+ \S+ ([\d.]+) ([µmn]?s)",
        text,
    ):
        timing[m.group(1)] = f"{m.group(2)} {m.group(3)}"

    return timing, heap


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--version", required=True, help="released version, e.g. 2.7.4")
    ap.add_argument("--bench-log", required=True, type=Path)
    ap.add_argument("--build-secs", required=True)
    ap.add_argument("--sloc", required=True)
    ap.add_argument("--out", required=True, type=Path)
    args = ap.parse_args()

    text = args.bench_log.read_text()
    timing, heap = extract(text)

    if not args.out.exists():
        intro = (
            "# fic metrics history\n\n"
            "One row per released version, recorded automatically by "
            "`.github/workflows/metrics.yml` right after each version-bump "
            "tag push. Timings are `qemu_virt_aarch64`/debug on the "
            "`datadiode` fixture, on `ubuntu-latest` GitHub-hosted "
            "runners — expect noise (clean release build alone has been "
            "observed to swing several seconds run-to-run on shared "
            "runners with no code changes). SLOC excludes comments, blank "
            "lines, and `#[cfg(test)]` modules — see `scripts/sloc.py`.\n\n"
        )
        args.out.write_text(intro + build_header())

    times = " | ".join(timing.get(c, "—") for c in CHECKPOINTS)
    heaps = " | ".join(heap.get(c, "—") for c in CHECKPOINTS)
    row = (
        f"| v{args.version} | {date.today().isoformat()} | "
        f"{args.build_secs} | {args.sloc} | {times} | {heaps} |\n"
    )

    with args.out.open("a") as f:
        f.write(row)

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
