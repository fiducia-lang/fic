# Fiducia Compiler (fic)

A Rust implementation of the Fiducia language compiler for embedded applications on seL4 Microkit systems.

### Installation

Download the pre-built binaries from the [website](https://fiducia-lang.github.io/releases/):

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

### Usage

See [CHEATSHEET.md](CHEATSHEET.md) for a full command reference.

#### `fire` — build, run, and verify

`fire` reads a `fire.toml` manifest and dispatches to a subcommand:

```bash
# Build and run the data-diode demo in QEMU
fire run demo/datadiode/

# Build only (no QEMU launch): the image and the UPPAAL model
# (`--target=img` or `--target=xta` for just one)
fire build demo/datadiode/

# Verify the model `fire build` wrote with verifyta (`fire verify` never
# emits or rewrites it: build first, and again after a source changes)
fire verify demo/datadiode/

# Remove the generated files (build/, include/gen/)
fire clean demo/datadiode/
```

A minimal `fire.toml`:

```toml
[project]
name = "datadiode"
src  = "."                    # dir with .fis/.fi files, relative to this file

[run]
mode = "qemu"
args = [                      # {img} is substituted with the built image path
    "-machine", "virt,virtualization=on",
    "-cpu",     "cortex-a53",
    "-serial",  "mon:stdio",
    "-device",  "loader,file={img},addr=0x70000000,cpu-num=0",
    "-m",       "size=2G",
    "-nographic",
]

[run.target]
board   = "qemu_virt_aarch64"
profile = "debug"
# sdk / gcc / ld — optional, fall back to $MICROKIT_SDK / $GCC / $LD

[verify.model_checker]
mode = "verifyta"
# path / args — optional, fall back to $VERIFYTA / PATH
```

#### `fic` — compiler

```bash
# Check a project (parse, resolve and layout, typing, information flow, well-formedness — no output file;
# a channel cycle (WF2), an undecided choice, a receive off the notified head and the like are warnings)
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

# Emit a UPPAAL timed-automata model (.xta); queries are user-authored.
# --pretty writes it instead as pretty-printed XML (with coordinates)
# for the UPPAAL GUI; verification reads the .xta, never the XML
fic path/to/project/ --emit=xta

# Verify the built model (`fire build --target=xta` first; requires verifyta
# on PATH or $VERIFYTA): checks every hand-written query in <src>/spec/
# (*.q), or the file passed with -q.
# A project that imports Pancake (.pnk) additionally proves each PD's
# Pancake program against its contracts with pancake2viper first — the
# model declares each contract as a function (requires as assert, ensures
# as the return), so it is only as sound as those contracts are.
fire verify path/to/project/

# Worked example — ping-pong (demo/pingpong/). Two PDs bounce a bounded
# notification; `spec/pingpong.q` proves it is deadlock-free until the rally
# completes (ping<->pong is a channel cycle, so WF2 is bypassed via
# `allow_wf2_cycles` in fire.toml, with `fire verify` as the authority).
fire verify demo/pingpong/

# Worked example — ping-pong in Pancake (demo/pingpongpan/). Same rally, but
# the device code is Pancake carrying Viper contracts: fire verify proves
# the contracts with pancake2viper, then checks the model that assumes them.
# `nix develop` provides the Pancake toolchain (CakeML, pancake2viper).
fire verify demo/pingpongpan/

# Worked example — a buffered channel (demo/ring/). `tx` sends five values
# through `Chan c = tx --> rx via ring<uint64>`; `rx` is woken once and
# receives all five, in order, from filib's ring.
fire run demo/ring/

# Worked example — a device driver (demo/timer/), Microkit's example/timer on
# QEMU's Arm generic timer. Prints the time once a second; fire verify proves
# the tick/ns conversions free of overflow and lists the register accesses
# as ASSUMED.
fire run demo/timer/
fire verify demo/timer/

# Worked example — four PDs (demo/ethernet/), Microkit's example/ethernet on
# QEMU: two NICs joined through `pass`, which forwards frames both ways and
# sets a timeout on `gpt` by protected call. `inject.py` drives frames.
fire run demo/ethernet/

# Generate a bootable Microkit image (fic's default mode) — each PD's
# event loop is C generated from its .fi; imported .h/.c files are linked
# in, with whatever the project's other .c files supply (build/libproject.a),
# and imported .pnk files are compiled by CakeML into the image (.rs has
# no reader yet) — --check already verifies every alias.fn() call against
# the imported header's exported prototypes
fic path/to/project/ --board=qemu_virt_aarch64 --build-profile=debug -o output.img

# Front-end check only — no artifact (the `cargo check` of Fiducia)
fic path/to/project/ --check

# Search another directory for the headers imported C includes (repeatable;
# fire.toml's project.include does this for fire)
fic path/to/project/ --check -I "$VENDOR/include"

# Help
fic --help
```

## Language Reference

The Fiducia Language Reference is an mdBook covering `.fis` system files, `.fi`
program files, and the expression grammar. The source lives under `book/`.

```bash
# Install mdBook once.
cargo install mdbook

# Build the rendered book into book/book/index.html
mdbook build book/

# Or live-preview with auto-reload at http://localhost:3000
mdbook serve book/
```

See [CHEATSHEET.md](CHEATSHEET.md#language-reference) for the same incantation
plus the deploy-on-`main` workflow.

## Editor Support

Syntax highlighting, syntax-error diagnostics and hover for `.fis` and `.fi` files in VSCode and Cursor. Resolution and type errors are reported by `fic --check` and `fire build`, not yet in the editor.

1. Download the tarball for your platform and `fiducia-<version>.vsix` from [fiducia-lang.github.io/releases](https://fiducia-lang.github.io/releases/); the tarball holds `fic-lsp` beside `fic` and `fire`.
2. Install the extension:
   ```bash
   code --install-extension fiducia-<version>.vsix
   ```
3. Ensure `fic-lsp` is on your `PATH`, or set the binary path in settings:
   ```json
   { "fiducia.serverPath": "/path/to/fic-lsp" }
   ```

## Publications

## Version History

See the [GitHub Releases](https://github.com/fiducia-lang/fic/releases) page.
