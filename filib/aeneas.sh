#!/usr/bin/env bash
# Translate filib's index arithmetic (src/arithmetic.rs) to Lean with Charon
# and Aeneas, and compare with the translation Lean4Corefi has proofs about
# (CoreFi/Ring/Filib.lean). They must be the same code: a difference means
# arithmetic.rs changed, or the tools did, and the Lean file is to be replaced
# and its proofs (CoreFi/Ring/FilibArithmetic.lean) rebuilt.
#
#   filib/aeneas.sh <aeneas-dir> <Filib.lean>
#
# <aeneas-dir> is an unpacked Aeneas release (it holds `aeneas` and `charon`),
# at the version CoreFi/Ring/FilibArithmetic.lean names. Not part of
# `nix flake check`: Aeneas is not in nixpkgs.
set -euo pipefail

if [ $# -ne 2 ]; then
    echo "usage: $0 <aeneas-dir> <Filib.lean>" >&2
    exit 2
fi
tools=$(cd "$1" && pwd)
expected=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
filib=$(cd "$(dirname "$0")" && pwd)

out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT

echo "aeneas: $("$tools/aeneas" -version)"
echo "charon: $("$tools/charon" version)"

cd "$filib"
PATH="$tools:$PATH" CARGO_TARGET_DIR="$out/target" charon cargo --preset=aeneas \
    --start-from crate::arithmetic --dest-file "$out/filib.llbc" >"$out/charon.log" 2>&1 ||
    { cat "$out/charon.log" >&2; exit 2; }
"$tools/aeneas" -backend lean "$out/filib.llbc" -dest "$out" >"$out/aeneas.log" 2>&1 ||
    { cat "$out/aeneas.log" >&2; exit 2; }

# The translation cites each function's lines in arithmetic.rs, which move
# when a comment does; they are left out of the comparison.
code() { grep -v "^ *Source: '" "$1"; }

if diff -u <(code "$expected") <(code "$out/Filib.lean"); then
    echo "same: $expected is the translation of filib/src/arithmetic.rs"
else
    echo "different: replace $expected with the translation above and rebuild its proofs" >&2
    exit 1
fi
