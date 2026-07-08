#!/usr/bin/env bash
# Compare the fic-generated datadiode (tests/datadiode) against the
# hand-written baseline (~/Development/data-diode): build both, run both
# in QEMU, analyze conformance / size / performance into results/report.md.
#
# Requirements: qemu-system-aarch64, the AArch64 cross toolchain (GCC/LD
# env vars or .cargo/config.toml), MICROKIT_SDK, and the baseline repo
# (override with DATADIODE_BASELINE).
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
FIC_ROOT="$(cd "$HERE/../.." && pwd)"
BASELINE="${DATADIODE_BASELINE:-$HOME/Development/data-diode}"
RESULTS="$HERE/results"
RUN_SECS="${RUN_SECS:-12}"
BOARD=qemu_virt_aarch64

[ -d "$BASELINE" ] || { echo "baseline repo not found: $BASELINE (set DATADIODE_BASELINE)"; exit 1; }
command -v qemu-system-aarch64 >/dev/null || { echo "qemu-system-aarch64 not found"; exit 1; }
mkdir -p "$RESULTS"

now_ms() { python3 -c 'import time; print(int(time.time()*1000))'; }

echo "== building fic compiler =="
(cd "$FIC_ROOT" && cargo build -q --release)

echo "== building fic datadiode (timed) =="
rm -rf "$FIC_ROOT/tests/datadiode/build" "$FIC_ROOT/tests/datadiode/datadiode.img"
T0=$(now_ms)
(cd "$FIC_ROOT" && ./target/release/fic tests/datadiode --board $BOARD --build-profile debug) \
    > "$RESULTS/fic-build.log" 2>&1
FIC_BUILD_MS=$(( $(now_ms) - T0 ))
FIC_IMG="$FIC_ROOT/tests/datadiode/datadiode.img"
[ -f "$FIC_IMG" ] || { echo "fic image missing"; exit 1; }

echo "== building baseline (timed) =="
T0=$(now_ms)
(cd "$BASELINE" && [ -f env.sh ] && source env.sh; cd "$BASELINE" && make clean && make build) \
    > "$RESULTS/baseline-build.log" 2>&1
BASE_BUILD_MS=$(( $(now_ms) - T0 ))
BASE_IMG="$BASELINE/build/loader.img"
[ -f "$BASE_IMG" ] || { echo "baseline image missing"; exit 1; }

run_qemu() { # $1 image, $2 log
    qemu-system-aarch64 -machine virt,virtualization=on -cpu cortex-a53 \
        -serial "file:$2" \
        -device "loader,file=$1,addr=0x70000000,cpu-num=0" \
        -m size=2G -display none -nographic &
    local pid=$!
    sleep "$RUN_SECS"
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
}

echo "== running fic image ($RUN_SECS s) =="
run_qemu "$FIC_IMG" "$RESULTS/fic-run.log"
echo "== running baseline image ($RUN_SECS s) =="
run_qemu "$BASE_IMG" "$RESULTS/baseline-run.log"

echo "== analyzing =="
python3 "$HERE/analyze.py" \
    --fic-root "$FIC_ROOT" \
    --baseline "$BASELINE" \
    --fic-log "$RESULTS/fic-run.log" \
    --baseline-log "$RESULTS/baseline-run.log" \
    --fic-build-ms "$FIC_BUILD_MS" \
    --baseline-build-ms "$BASE_BUILD_MS" \
    --out "$RESULTS/report.md"

echo "report: $RESULTS/report.md"
