#!/usr/bin/env python3
"""Count SLOC for the fic crate via `scc`, with test code excluded.

Every file in src/ places its `#[cfg(test)]` module(s) at the end, so
truncating each file at the first occurrence drops all test code without
needing a full Rust parser to find the matching brace. The truncated
copies are then counted with `scc` (https://github.com/boyter/scc), so
comment/blank-line stripping is a well-tested tool's job, not a
hand-rolled heuristic.

Usage: sloc.py <src-dir> [--scc-bin scc]
Prints one integer to stdout: total Rust `Code` lines per `scc`.
"""

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path


def strip_tests(text: str) -> str:
    idx = text.find("#[cfg(test)]")
    return text if idx == -1 else text[:idx]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("src_dir", type=Path, help="directory to scan for .rs files")
    ap.add_argument("--scc-bin", default="scc", help="path to the scc binary")
    args = ap.parse_args()

    if not args.src_dir.is_dir():
        print(f"error: {args.src_dir} is not a directory", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = Path(tmp)
        for src_file in args.src_dir.rglob("*.rs"):
            rel = src_file.relative_to(args.src_dir)
            dest = tmp_path / rel
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_text(strip_tests(src_file.read_text()))

        result = subprocess.run(
            [args.scc_bin, str(tmp_path), "--format", "json"],
            capture_output=True,
            text=True,
            check=True,
        )

    languages = json.loads(result.stdout)
    for lang in languages:
        if lang["Name"] == "Rust":
            print(lang["Code"])
            return 0

    print(0)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
