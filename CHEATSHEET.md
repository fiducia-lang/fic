# Fiducia Compiler - Cheatsheet

## Installation (for users)

Pre-built binaries are published monthly (and on manual dispatch) to the [website](https://fiducia-lang.github.io/releases/) and to [GitHub Releases](https://github.com/fiducia-lang/fic/releases).

```bash
# Download and extract (replace <version> and <platform> accordingly)
# Platforms: linux-x86-64, macos-arm64
curl -fsSL -o fic.tar.gz \
  https://fiducia-lang.github.io/releases/v<version>/fic-<platform>-<version>.tar.gz
tar -xzf fic.tar.gz

# Move to a directory in your PATH (the tarball contains all three binaries)
sudo mv fic fire fic-lsp /usr/local/bin/
# Or for user-local installation
mv fic fire fic-lsp ~/.local/bin/

# Verify installation — fic and fire share one toolchain version
fic --version
fire --version
```

## `fire` — Build, Run, and Verify

`fire` reads a `fire.toml` manifest and dispatches to a subcommand —
`build`, `run`, `verify`, or `clean` (mimicking the `cargo` tools). Each takes
the project directory, or runs in the current one when it holds a `fire.toml`.

### `fire build` — produce the image and the model

```bash
# Build build/<name>.img without launching (requires MICROKIT_SDK, GCC, LD),
# and build/<name>.xta, the UPPAAL model `fire verify` then reuses
fire build demo/datadiode/

# Also write the model pretty-printed as build/<name>.xml, for the
# UPPAAL GUI (verification reads the .xta, never the XML)
fire build demo/datadiode/ --target=xta --pretty

# Only one of them: the image (img) or the model (xta); comma-separate for both
fire build --target=xta demo/datadiode/
fire build --target=img demo/datadiode/

# Override the output image path
fire build -o /tmp/my.img demo/datadiode/
```

### `fire run` — build and launch

```bash
# Build and run in QEMU (additionally requires qemu-system-aarch64)
fire run demo/datadiode/

# Override the output image path
fire run -o /tmp/my.img demo/datadiode/
```

### `fire verify` — run verifyta on the built model

Queries are user-authored (application-dependent): `fire verify` checks
every `.q` in `<src>/spec/`, or the file passed with `-q`. It only verifies: the
model is `build/<name>.xta` from `fire build`, never emitted or rewritten here.
Build first (and again after a source changes), or it stops with "no model".

```bash
# Run verifyta on each <src>/spec/*.q against build/<name>.xta
fire build demo/datadiode/ --target=xta
fire verify demo/datadiode/

# Check a different query file
fire verify demo/datadiode/ -q path/to/custom.q

# Save the report (plain text, as on stderr) to a file, plus the tools' own
# statistics: `verify contracts …` (C: files, functions proved, WP goals,
# assumed, external; Pancake: exports, transpiled, Silicon's time) and
# `verify model …` (the first query's verifyta -u state counts, CPU time)
fire verify demo/datadiode/ -o results.txt
```

### `fire clean` — remove the generated files

```bash
# Remove build/ (the image, the model, and anything the UPPAAL GUI saved
# beside it, such as .ugi files) and include/gen/, then include/ if that
# leaves it empty; sources stay
fire clean demo/datadiode/
```

```bash
# Help & version
fire --help
fire build --help
fire run --help
fire verify --help
fire clean --help
fire --version
```

### `fire.toml` reference

```toml
[project]
name = "datadiode"     # used as the output stem: build/<name>.img / build/<name>.xta
src  = "."             # dir with .fis/.fi files, relative to this file
# include = ["$VENDOR/include"]  # optional — header dirs for imported C, passed to fic as -I ($NAME from the env)

[run]
mode = "qemu"          # qemu | hardware (hardware not yet implemented)
args = [               # arguments for qemu-system-aarch64; {img} → image path
    "-machine", "virt,virtualization=on",
    "-cpu",     "cortex-a53",
    "-serial",  "mon:stdio",
    "-device",  "loader,file={img},addr=0x70000000,cpu-num=0",
    "-m",       "size=2G",
    "-nographic",
]

[run.target]
board   = "qemu_virt_aarch64"   # Microkit board identifier
profile = "debug"               # debug | release
# sdk = "/path/to/microkit-sdk" # optional — falls back to $MICROKIT_SDK
# gcc = "/usr/bin/aarch64-gcc"  # optional — falls back to $GCC
# ld  = "/usr/bin/aarch64-ld"   # optional — falls back to $LD
# allow_wf2_cycles = true       # skip WF2 (else a cycle is a warning, but for a carried cycle of rings); `fire verify` can establish deadlock-freedom

[verify.model_checker]
mode = "verifyta"               # verifyta (future: spin, prism, …)
# path = "/path/to/verifyta"    # optional — falls back to $VERIFYTA / PATH
# args = []                     # optional extra flags

[[verify.code_verifier]]         # one entry per foreign language whose contracts reach the model
language = "pnk"
# path = "/path/to/pancake2viper" # optional — falls back to $PANCAKE2VIPER / PATH
# args = []                       # optional extra flags

[[verify.code_verifier]]         # only needed if some imported .c/.h carries ACSL
language = "c"                   # covers both .c and .h
# path = "/path/to/frama-c"       # optional — falls back to $FRAMAC / PATH
# args = []                       # optional extra flags
# assume = ["virtio_net_rx"]      # optional — C functions taken on trust, listed as ASSUMED
```

For a project with any `.pnk` files, `fire verify` concatenates every one of
them into a single combined program and runs `pancake2viper` on the result
*before* `verifyta` (`pancake2viper` runs its own `cpp` internally, so `fire`
doesn't preprocess): the model declares one function per Pancake export
(`requires` as `assert`s, `ensures` as the `return`), so its verdict holds
only if those contracts were proved. A missing `pancake2viper` is an error,
not a skip. See [`demo/pingpongpan/`](demo/pingpongpan/).

A channel's ring can be worked by a Pancake file in place of fic's runtime:
`Chan c = a --> b via region<T, N> by "ring.pnk";` in the `.fis`. `fic` then
writes the ring's specification to `include/gen/` (below) and holds the file
to it: the four functions `fic_ring_send`, `fic_ring_ready`, `fic_ring_ask`
and `fic_ring_take`, each with fic's two contracts, and nothing else. `fire
verify` proves that file in a run of its own, before the project's other
Pancake, and prints one `ASSUMED` row for the specification itself. `T` is a
scalar, N at most 510, and every `by` of a system names one file. In the
model (`--emit=xta`) a send or a receive on such a ring is its loads and
stores, a transition each (`<location>_<channel>_<step>`), so the queries
are checked over every order of them: write a lost-wake-up query with
`!q_c.sending`, and ask `A[] not P.<location>_<channel>_empty` of a take.
See [`demo/copier-pancake/`](demo/copier-pancake/).

The same holds for C: an imported `.c`/`.h` carrying ACSL (`/*@ requires … @*/`)
has its contracts read from Frama-C's own parse — the `fic-acsl` plugin in
[`fic-acsl/`](fic-acsl/) prints each specification's typed logic AST as JSON,
which `fic` lowers to the model's declared functions the same way — and
`fire verify` proves them with `frama-c -wp` before `verifyta`. Only annotated
files are involved — C with no ACSL never invokes Frama-C, stays opaque in the
model, and needs no verifier entry. Contracts are read only for the model
(`--emit=xta`) and `--check`; an image build never invokes Frama-C. A contract may name a `.fis` constant
through `#include "gen/types.h"`, with each constant a named `static const`
under `__FRAMAC__` (a `#define` would reach the model as its value).
`nix develop` provides the plugin; without nix, build and install it once:

```bash
cd fic-acsl && dune build @install && dune install   # into Frama-C's plugins site
```

See [`demo/pingpong/`](demo/pingpong/).

### Generated headers: `include/gen/`

`fic` writes the `.fis` data layer to `include/gen/types.h` (C) and
`include/gen/types.pnk` (Pancake) on every run, before reading any import;
code includes them as `"gen/types.h"` / `"gen/types.pnk"`, and every tool
gets `<project>/include` on its include path. `include/gen/` is fic's —
ignore it in git; the rest of `include/` is yours.

A project with a channel `by "ring.pnk"` also gets `include/gen/ring.vpr`,
the steps a ring end may make, as a Viper model, and `include/gen/ring.pnk`,
the contracts of the ring file's four functions, which that file includes as
`"gen/ring.pnk"`. `fire verify` fails if either is not the text `fic` writes.

A project that imports C also gets `include/gen/mem.h`: `memcpy`, `memmove`,
`memset`, `memcmp`, `bcmp` and `fi_memcpy_u8` (a `uint8_t *` copy), which
fic links into every PD, each with an ACSL contract Frama-C has proved of
its body.

### Environment variables

All toolchain paths in `fire.toml` (`[run.target] sdk/gcc/ld`,
`[verify.model_checker] path`, `[[verify.code_verifier]] path`) are optional.
As an alternative, leave them unset and configure the toolchain once via
these environment variables (`nix develop` sets all of them but `FIRE_FIC` and
`VERIFYTA`):

| Variable        | Subcommand              | Description |
|-----------------|--------------------------|-------------|
| `FIRE_FIC`      | all                      | Override the path to the `fic` binary (default: `fic` beside `fire`, then PATH) |
| `MICROKIT_SDK`  | `build` / `run`          | Fallback when `[run.target] sdk` is not set |
| `GCC` / `LD`    | `build` / `run`          | Cross compiler/linker for image builds. Fallback when `[run.target] gcc`/`ld` are not set |
| `VERIFYTA`      | `verify`                | Fallback when `[verify.model_checker] path` is not set |
| `PANCAKE2VIPER` | `verify`                | Fallback when the `language = "pnk"` `[[verify.code_verifier]]` entry's `path` is not set — needed only by projects that `import "*.pnk"` |
| `CAKE_ML`       | `build`, `run`, `verify` | The CakeML compiler (rev 3440 or later) — needed only by projects that `import "*.pnk"`: `build` compiles each PD's Pancake into its image |
| `PANCAKE2VIPER_CAKE` | `verify` | The CakeML compiler `pancake2viper` parses with — rev 2960, the transpiler's own pin. It cannot read 3440's output, and `verify` fails, naming the functions it never saw, if given one it cannot read |
| `FRAMAC`        | `build` / `run` / `verify` | The `frama-c` binary, for reading and proving ACSL. Fallback when the `language = "c"` `[[verify.code_verifier]]` entry's `path` is not set — needed only by projects whose imported C carries ACSL |
| `FIC_ACSL_PLUGIN` | `build` / `run` / `verify` | A built but uninstalled `fic_acsl.cmxs` (see [`fic-acsl/`](fic-acsl/)); `fic` passes it to Frama-C with `-load-module`. Unset once the plugin is installed into Frama-C's plugins site |
| `VIPER_HOME` / `Z3_EXE` | `verify`          | ViperTools' backends directory and its z3, read by `pancake2viper` — needed only by projects that `import "*.pnk"` |
| `LIBCLANG_PATH` | all                      | Directory containing `libclang`, for projects that import a `.h`/`.c` file; usually auto-detected |

## Language Reference

```bash
# Install mdBook (once).
cargo install mdbook

# Build the rendered HTML book into book/book/.
mdbook build book/

# Or live-preview with auto-reload at http://localhost:3000.
mdbook serve book/

# Clean the rendered output.
mdbook clean book/
```

The book sources live under `book/src/`. The rendered output (`book/book/`) is
gitignored. On a push to `main` that touches `book/`, `manual/` or `src/`,
`.github/workflows/book.yml` rebuilds and deploys the book to
`https://fiducia-lang.github.io/docs/lang-spec` automatically — no manual
deploy step is needed. The same workflow deploys
the user manual to `docs/manual` and the compiler's rustdoc to `docs/api`
(locally: `cargo doc --open`).

## User Commands

```bash
# Check a project (parse, resolve and layout, typing, information flow, well-formedness — no output file;
# a channel cycle (WF2) that is not a carried cycle of rings, an undecided choice, a receive off the notified
# head that no ring test promised and the like are warnings)
fic path/to/project/ --check

# Emit the raw parsed AST as JSON (before name resolution)
fic path/to/project/ --emit=rawast

# Emit the AST as JSON after the front end's checks (name resolution +
# vaddr layout validate but never write back — vaddrs shown are exactly what you wrote)
fic path/to/project/ --emit=ast
fic path/to/project/ --emit=ast -o ast.json

# Emit the resolved AST (rast) as JSON: every name an id, vaddrs allocated
fic path/to/project/ --emit=rast

# Emit the typed AST (tast) as JSON: every declaration typed, consts folded, structs laid out
fic path/to/project/ --emit=tast

# Emit the Ccfg as JSON: per program one graph per entry point, its guards and
# labels the typed AST's nodes
fic path/to/project/ --emit=ccfg

# Emit a Graphviz DOT topology graph and render it
fic path/to/project/ --emit=dot
dot -Tpng path/to/project/project.dot -o topology.png

# Emit the generated C state machines (one per PD) without building
# an image — written to
# <project>/build/gen/; the data layer is <project>/include/gen/types.h
fic path/to/project/ --emit=c

# Emit a UPPAAL timed-automata model (.xta, the text verifyta reads); write
# your own query file (.q) against the emitted automata (e.g. `A[] not deadlock`)
fic path/to/project/ --emit=xta

# The same model pretty-printed as XML for the UPPAAL GUI
# (<project>.xml); verifyta and `fire verify` use the .xta
fic path/to/project/ --emit=xta --pretty

# Verify the built model (`fire build --target=xta` first; requires verifyta
# on PATH or $VERIFYTA); checks every <src>/spec/*.q, or the file passed with -q:
fire verify path/to/project/
fire verify path/to/project/ -q path/to/custom.q

# Worked example — ping-pong (demo/pingpong/): two PDs bounce a bounded
# notification. Ships a hand-written spec/pingpong.q proving deadlock-freedom
# until the rally completes; the model snapshot lives in
# tests/uppaal/pingpong/expected.xta.
fire verify demo/pingpong/

# Generate a bootable Microkit image (fic's default mode) — each PD's
# event loop is C generated from its .fi; imports (.h/.c, .pnk) are linked
# in, with what the project's other .c files supply (build/libproject.a) — --check already verifies every alias.fn() call against the imported
# file's exported functions
fic path/to/project/ --board=qemu_virt_aarch64 --build-profile=debug -o output.img

# Skip the WF2 channel-cycle check (deadlock-freedom established by verifyta instead)
fic path/to/project/ --check --allow-wf2-cycles

# Search another directory for the headers imported C includes (repeatable)
fic path/to/project/ --check -I "$VENDOR/include"

# Start the language server (separate binary; used by the editor extensions)
fic-lsp

# Help & version
fic --help         # Show help with all --emit options
fic -h             # Show compact help
fic --version      # Show version
```

## Developer Common Workflows

## Prerequisites

### Option A: Nix (recommended)

Nix provides the Rust toolchain and Microkit SDK automatically. See [CONTRIBUTING.md](CONTRIBUTING.md) for details.

```bash
# Install Nix (if not already installed)
# macOS:
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install)
# Linux:
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install) --daemon

# Enter the dev shell: MICROKIT_SDK, GCC/LD and the Pancake toolchain
# (CakeML, pancake2viper, ViperTools) set; verifyta is yours
nix develop

# Update pinned dependencies
nix flake update

# Free unused store cache
nix store gc
```

### Option B: Manual

```bash
# 1. Install Rust, with the bare-metal target fic's build compiles filib for
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup target add aarch64-unknown-none

# 2. Download and extract the Microkit SDK
# macOS (Apple Silicon):
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.3.0/microkit-sdk-2.3.0-macos-aarch64.tar.gz
# Linux (x86-64):
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.3.0/microkit-sdk-2.3.0-linux-x86-64.tar.gz

tar -xzf microkit-sdk.tar.gz

# 3. Download and extract the AArch64 bare-metal cross-compiler
# macOS (Apple Silicon):
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/15.2.rel1/binrel/arm-gnu-toolchain-15.2.rel1-darwin-arm64-aarch64-none-elf.tar.xz
# Linux (x86-64):
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/15.2.rel1/binrel/arm-gnu-toolchain-15.2.rel1-x86_64-aarch64-none-elf.tar.xz

tar -xJf arm-gnu-toolchain.tar.xz
```

## Environment Variables

| Variable | Required for | Description |
|----------|-------------|-------------|
| `MICROKIT_SDK` | integration tests, image generation | Path to the extracted Microkit SDK |
| `GCC` | image generation | Full path to the AArch64 cross-compiler binary |
| `LD` | image generation | Full path to the AArch64 cross-linker binary |
| `RUST_BACKTRACE` | debugging | Show backtraces on panic (`1` or `full`) |

```bash
# Set once — add to your shell profile
export MICROKIT_SDK=<path-to-microkit-sdk>
export GCC=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-gcc
export LD=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-ld

# Backtraces on panic
RUST_BACKTRACE=1 cargo test
```

### Making Changes

```bash
# Edit → Check → Test → Format → Lint
cargo check && cargo test && cargo fmt && cargo clippy
```

### Full Build & Test

```bash
cargo clean && cargo build --release && cargo test && fic demo/datadiode/ --check
```

### Install After Changes

`cargo install` installs the package at the given path only — `fire` is a
workspace member, so it needs its own invocation.

```bash
cargo install --path . --force       # fic
cargo install --path fire --force    # fire
```

## Testing Patterns

```bash
# Integration tests
cargo test --test integration

# Well-formedness tests
cargo test --test wellformed

# Parser tests
cargo test parser::program::tests

# Single test by name
cargo test test_parse_import_c_file

# With output
cargo test -- --nocapture

# fire's tests — NOT run by plain `cargo test`, which at the workspace root
# selects the `fic` package only. Includes `fire build` on datadiode,
# pingpong and pingpongpan (needs `cargo build` first, for the `fic` binary)
cargo test -p fire
```

## Troubleshooting

```bash
# Not compiling? Clean and rebuild
cargo clean && cargo build

# Binary not found? Check PATH
echo $PATH | grep cargo

# Old version? Force reinstall (all three binaries)
cargo install --path . --force
cargo install --path fire --force
cargo install --path fic-lsp --force

# Weird errors? Update Rust
rustup update
```

## Git CI Workflow

The PR gate is one job in `.github/workflows/firs.yml`, skipped for drafts and
for PRs touching only `*.md`, `editors/`, `book/`, `manual/` or `fic-lsp/`;
`kani.yml` also runs for `filib/` changes, and `benchmark.yml` comments once
the PR is ready for review:

| Job | Runs on | Steps |
|-----|---------|-------|
| `nix (ubuntu)` | ubuntu | `nix flake check -L` — runs `cargo test`, `cargo test -p fire -p benchmark`, `cargo clippy -p fic -p fire -p benchmark --all-targets -- -D warnings`, `cargo fmt --check`, `cargo doc`, the `fic-acsl` plugin build and the package build as flake checks (`flake.nix`'s `tests`/`fire-tests`/`clippy`/`fmt`/`doc`/`fic-acsl`/`default` outputs) in a hermetic Nix sandbox |

### Replicate CI locally

```bash
# Set MICROKIT_SDK (required for cargo test — add to your shell profile)
export MICROKIT_SDK=<path-to-microkit-sdk>

# Replicate the underlying checks directly (faster than the full Nix sandbox)
cargo test
cargo build && cargo test -p fire -p benchmark
cargo clippy -p fic -p fire -p benchmark --all-targets -- -D warnings
cargo fmt --check
cargo doc

# Or replicate the nix job exactly
nix flake check -L
```

Nix reads tracked files' content from your working tree, so a local edit to a
demo's `fire.toml` reaches the sandbox too. An absolute toolchain path there
(`sdk = "/Users/…"`) does not exist inside it, and `fire-tests`' build of that
demo fails locally while passing in CI. Keep machine paths in environment
variables (`$MICROKIT_SDK`, `$GCC`, `$LD`, `$VERIFYTA`), which `fire.toml`
falls back to, rather than in the manifest.

## Performance

```bash
# Compiler checkpoints (criterion: time + peak heap memory)
cargo bench -p benchmark --bench benchmark

# Image build time and size, and verification metrics: what CI's benchmark measures
time fire build demo/datadiode/ && wc -c demo/datadiode/build/datadiode.img
fire build demo/datadiode/ --target=xta && fire verify demo/datadiode/ -o report.txt && grep '^verify' report.txt

# Build timing
cargo build --release --timings

# Runtime timing
time ./target/release/fic demo/datadiode/ --board=qemu_virt_aarch64 --build-profile=debug
```

