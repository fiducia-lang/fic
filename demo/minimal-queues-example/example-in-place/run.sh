#!/usr/bin/env bash
# Example 3, the copier that waits in place: what fic says about it and,
# with VERIFYTA set to UPPAAL's verifyta, what the model checker says.
#
#   demo/minimal-queues-example/example-in-place/run.sh
#
# It builds fic and fire with cargo first. Run it outside `nix develop`,
# whose CC is the AArch64 cross compiler.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)

cd "$root" || exit 1
echo "Building fic and fire (cargo build --release) ..."
cargo build --release --quiet -p fic -p fire || exit 1
target=${CARGO_TARGET_DIR:-$root/target}
fic=$target/release/fic
fire=$target/release/fire

step() { printf '\n== %s\n\n' "$1"; }

step "1. The copier: take a frame and a free buffer together, or neither"
sed -n '/^@bind(microkit.notified)/,$p' "$here/copy.fi"

step "2. What fic says: the rule on receives, broken on purpose"
"$fic" --check --allow-wf2-cycles "$here" 2>&1 | grep -v '✓'

if [ -z "${VERIFYTA:-}" ]; then
    step "3. Model check: skipped (set VERIFYTA to UPPAAL's verifyta)"
    exit 0
fi

step "3. Model check (spec/queues.q): Q3 and Q4 FAIL by design"
# fire build keeps a model newer than its sources; build afresh.
rm -f "$here"/build/*.xta
"$fire" build --target=xta "$here" >/dev/null 2>&1 ||
    { echo "fire build --target=xta failed"; exit 1; }
"$fire" verify "$here" 2>&1 | grep -E '^ *Q[0-9]+ '
