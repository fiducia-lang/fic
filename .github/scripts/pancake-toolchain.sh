#!/usr/bin/env bash
# Provision the Pancake contract toolchain — ViperTools, the CakeML compiler
# and pancake2viper — so the benchmark can build `demo/pingpongpan` and its
# `fire verify` report a contracts row instead of SKIPPED.
#
# Idempotent: each piece is skipped when already present, so a restored cache
# costs one smoke test. The environment is exported only after that smoke test
# passes: a broken toolchain must leave the row SKIPPED, never report FAIL,
# which would read as the contracts failing rather than the install.
#
# Needs JAVA_HOME (JDK 11–21; Viper 4.3.1 is Feb-2024 Scala), cargo, curl,
# unzip, git and a C compiler. Writes KEY=VALUE lines to $GITHUB_ENV when set,
# and prints them either way.
#
#   TOOLCHAIN_DIR  where everything lands (default: $HOME/pancake-toolchain)
set -euo pipefail

# Pins. Changing any of these changes the script's hash, and with it the CI
# cache key. Two CakeML revisions, because no one revision serves both tools:
#   CAKE_REV           images. 2960's export stub clobbers the callee-saved
#                      x19–x24/x29 of any C calling into Pancake (fixed upstream
#                      in 195e546b85).
#   VERIFIER_CAKE_REV  pancake2viper, which parses `cake --explore` and silently
#                      drops every function 3440 prints — so it must stay at the
#                      transpiler's own `cake-toolchain` pin.
VIPER_VERSION=v4.3.1
CAKE_REV=3440
VERIFIER_CAKE_REV=2960
TRANSPILER_REV=de3b5ad3e98627cd4b4645b454a26d4042626ef9

DIR="${TOOLCHAIN_DIR:-$HOME/pancake-toolchain}"
: "${JAVA_HOME:?JAVA_HOME must point at a JDK 11–21}"
mkdir -p "$DIR/bin"

# Each path carries its pin, so bumping one fetches afresh rather than finding
# a versionless path already present and keeping the old build.
viper_dir="$DIR/ViperTools-$VIPER_VERSION"
cake_root="$DIR/cakeml-$CAKE_REV"
verifier_cake_root="$DIR/cakeml-$VERIFIER_CAKE_REV"
p2v="$DIR/bin/pancake2viper-${TRANSPILER_REV:0:12}"

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)
    viper_zip=ViperToolsLinux.zip
    cake="cake-x64-64"
    # jni links libjvm with no rpath; the loader needs to be told where it is.
    jvm_libs="LD_LIBRARY_PATH=$JAVA_HOME/lib/server"
    ;;
  Darwin-arm64)
    viper_zip=ViperToolsMacARM.zip
    cake="cake-arm8-64"
    # Temurin's libjli.dylib has an @rpath install name jni records no rpath for.
    jvm_libs="DYLD_FALLBACK_LIBRARY_PATH=$JAVA_HOME/lib:$JAVA_HOME/lib/server:$JAVA_HOME/lib/jli"
    ;;
  *)
    echo "pancake-toolchain: unsupported host $(uname -s)-$(uname -m)" >&2
    exit 1
    ;;
esac
export "${jvm_libs?}"

step() { echo "pancake-toolchain: $*" >&2; }

# 1. ViperTools — the Viper backends (viperserver.jar) and a bundled z3.
if [ ! -f "$viper_dir/backends/viperserver.jar" ]; then
  step "fetching ViperTools $VIPER_VERSION ($viper_zip)"
  curl -fsSL -o "$DIR/viper.zip" \
    "https://github.com/viperproject/viper-ide/releases/download/$VIPER_VERSION/$viper_zip"
  unzip -q -o "$DIR/viper.zip" -d "$viper_dir"
  rm "$DIR/viper.zip"
fi
# Not every unzip keeps the exec bit; viper-ide's own installer re-sets it too.
chmod +x "$viper_dir/z3/bin/z3"
export VIPER_HOME="$viper_dir/backends"
export Z3_EXE="$viper_dir/z3/bin/z3"

# 2. CakeML, twice: one revision for images, one for pancake2viper (see Pins).
fetch_cake() {
  if [ ! -x "$2/$cake/cake" ]; then
    step "fetching CakeML rev $1 ($cake)"
    mkdir -p "$2"
    curl -fsSL "https://cakeml.org/regression/artefacts/$1/$cake.tar.gz" | tar -xz -C "$2"
    make -s -C "$2/$cake" cake
  fi
}
fetch_cake "$CAKE_REV" "$cake_root"
fetch_cake "$VERIFIER_CAKE_REV" "$verifier_cake_root"
export CAKE_ML="$cake_root/$cake/cake"
export PANCAKE2VIPER_CAKE="$verifier_cake_root/$cake/cake"

# 3. pancake2viper — no binary releases exist, so build it. Its build script
#    reads VIPER_HOME and JAVA_HOME and fetches asm.jar from Maven. Only the
#    binary is kept: the JNI wrappers are compiled in, and the build tree is
#    gigabytes a cache should not carry.
if [ ! -x "$p2v" ]; then
  step "building pancake2viper at ${TRANSPILER_REV:0:12}"
  src="$DIR/pancake-transpiler"
  rm -rf "$src"
  git clone -q https://github.com/au-ts/pancake-transpiler.git "$src"
  git -C "$src" checkout -q "$TRANSPILER_REV"
  git -C "$src" submodule update -q --init --recursive
  pinned=$(tr -d '[:space:]' < "$src/cake-toolchain")
  if [ "$pinned" != "$VERIFIER_CAKE_REV" ]; then
    echo "pancake-toolchain: the transpiler pins cake $pinned but VERIFIER_CAKE_REV is $VERIFIER_CAKE_REV" >&2
    exit 1
  fi
  (cd "$src" && cargo build -q --release -p pancake2viper)
  cp "$src/target/release/pancake2viper" "$p2v"
  rm -rf "$src"
fi
export PANCAKE2VIPER="$p2v"

# 4. Smoke test — one real proof, end to end: cake parses, the JVM loads,
#    Silicon runs. It also checks `f` reached the Viper program, since
#    pancake2viper verifies an empty one when it cannot read cake's output.
step "smoke test"
smoke='export fun 1 f() {
    /@ ensures retval == 1 @/
    return 1;
}'
smoke_vpr="$DIR/smoke.vpr"
if ! out=$(printf '%s\n' "$smoke" \
           | CAKE_ML="$PANCAKE2VIPER_CAKE" "$PANCAKE2VIPER" transpile-verify - "$smoke_vpr" 2>&1) \
   || ! grep -q "finished verification successfully" <<<"$out" \
   || ! grep -q "method f_f(" "$smoke_vpr"; then
  echo "pancake-toolchain: smoke test failed — environment NOT exported:" >&2
  echo "$out" | tail -15 >&2
  exit 1
fi
step "ok — $(grep -o 'successfully in [0-9.]*s' <<<"$out")"

for kv in "PANCAKE2VIPER=$PANCAKE2VIPER" "VIPER_HOME=$VIPER_HOME" "Z3_EXE=$Z3_EXE" \
          "CAKE_ML=$CAKE_ML" "PANCAKE2VIPER_CAKE=$PANCAKE2VIPER_CAKE" \
          "JAVA_HOME=$JAVA_HOME" "$jvm_libs"; do
  echo "$kv"
  if [ -n "${GITHUB_ENV:-}" ]; then echo "$kv" >> "$GITHUB_ENV"; fi
done
