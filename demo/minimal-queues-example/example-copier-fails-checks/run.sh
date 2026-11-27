#!/usr/bin/env bash
# Example 2, the copier that fails fic's checks: what fic says about it,
# and, with VERIFYTA set to UPPAAL's verifyta, what the model checker says.
# When example 1 (../example-internal-buffer) is beside it, the same steps
# run on that copier too, for comparison.
#
#   demo/minimal-queues-example/example-copier-fails-checks/run.sh
#
# It builds fic and fire with cargo first. Run it outside `nix develop`,
# whose CC is the AArch64 cross compiler.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
held=$(cd "$here/.." && pwd)/example-internal-buffer
[ -f "$held/queues.fis" ] || held=

cd "$root" || exit 1
echo "Building fic and fire (cargo build --release) ..."
cargo build --release --quiet -p fic -p fire || exit 1
target=${CARGO_TARGET_DIR:-$root/target}
fic=$target/release/fic
fire=$target/release/fire

step() { printf '\n== %s\n\n' "$1"; }

# fic's front end and checks, without its progress lines.
check() {
    out=$("$fic" --check "$@" 2>&1 | grep -v '✓')
    if [ -n "$out" ]; then echo "$out"; else echo "(no warnings)"; fi
}

step "1. Example 2: take a frame, then wait for a free buffer in the handler"
sed -n '/^@bind(microkit.notified)/,$p' "$here/copy.fi"
echo
check --allow-wf2-cycles "$here"

if [ -n "$held" ]; then
    step "2. Example 1: take either at the head, hold it, pair them by guards"
    sed -n '/^@bind(microkit.notified)/,$p' "$held/copy.fi" | grep -v '^//'
    echo
    check --allow-wf2-cycles "$held"
else
    step "2. Example 1 (../example-internal-buffer) is not here: skipped"
fi

step "3. WF2, the other check: each active/free pair is a cycle"
# Example 1 when it is here, as it draws no other warning.
check "${held:-$here}"
echo
echo "Both examples have these cycles, so both set allow_wf2_cycles in"
echo "fire.toml and leave deadlock freedom to the model checker. The rule on"
echo "receives (step 1) is the check that tells them apart."

if [ -z "${VERIFYTA:-}" ]; then
    step "4. Model check: skipped (set VERIFYTA to UPPAAL's verifyta)"
    exit 0
fi

for dir in "$here" ${held:+"$held"}; do
    step "4. Model check of $(basename "$dir") (spec/queues.q)"
    # fire build keeps a model newer than its sources; build afresh.
    rm -f "$dir"/build/*.xta
    "$fire" build --target=xta "$dir" >/dev/null 2>&1 ||
        { echo "fire build --target=xta failed"; exit 1; }
    # Example 2's two lost-wake-up queries FAIL by design.
    "$fire" verify "$dir" 2>&1 | grep -E '^ *Q[0-9]+ '
done
