#!/usr/bin/env bash
# Usage: time-fire-build.sh <report> <demo>...
#
# Times `fire build demo/<demo>` three times from an empty build dir with the
# release binaries in target/release, and appends one line per demo to
# <report>:
#
#   image <demo>  build_s: <median>  img_bytes: <size of build/<demo>.img>
#
# or `build_s: FAIL  img_bytes: FAIL` when a build did not complete.
#
# A failure prints the build's log tail and moves on to the next demo.
set -u
report=$1
shift
export FIRE_FIC="$PWD/target/release/fic"
for demo in "$@"; do
  times=()
  for _ in 1 2 3; do
    rm -rf "demo/$demo/build"
    start=$(date +%s.%N)
    if ! target/release/fire build "demo/$demo" > /tmp/fire-build.log 2>&1; then
      echo "::warning::fire build demo/$demo failed"
      tail -n 15 /tmp/fire-build.log
      times=()
      break
    fi
    times+=("$(awk -v a="$start" -v b="$(date +%s.%N)" 'BEGIN { printf "%.2f", b - a }')")
  done
  if [ ${#times[@]} -eq 3 ]; then
    median=$(printf '%s\n' "${times[@]}" | sort -n | sed -n 2p)
    bytes=$(wc -c < "demo/$demo/build/$demo.img" | tr -d ' ')
  else
    median=FAIL
    bytes=FAIL
  fi
  echo "image $demo  build_s: $median  img_bytes: $bytes" | tee -a "$report"
done
