#!/usr/bin/env bash
# Count SLOC for the fic crate via scc, with test code excluded.
#
# Every file in src/ places its #[cfg(test)] module(s) at the end, so
# truncating each file at the first occurrence (sed's `/pat/,$d`) drops
# all test code without needing a full Rust parser to find the
# matching brace. The truncated copies are counted with scc
# (https://github.com/boyter/scc), so comment/blank-line stripping is a
# well-tested tool's job, not a hand-rolled heuristic.
#
# Usage: sloc.sh <src-dir>
# Prints one integer to stdout: total Rust `Code` lines per scc.
set -euo pipefail

src_dir="${1:?usage: sloc.sh <src-dir>}"
tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

i=0
while IFS= read -r -d '' f; do
  i=$((i + 1))
  sed '/#\[cfg(test)\]/,$d' "$f" > "$tmp_dir/${i}.rs"
done < <(find "$src_dir" -name '*.rs' -print0)

scc "$tmp_dir" | awk '/^Rust/ { gsub(",", "", $6); print $6 }'
