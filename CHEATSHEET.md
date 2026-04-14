# Fiducia Compiler - Cheatsheet

## Installation (for users)

Pre-built binaries are published automatically to [GitHub Releases](https://github.com/fiducia-lang/fiducia-lang/releases) on every merged PR.

```bash
# Download and extract (replace <version> and <platform> accordingly)
# Platforms: linux-x86-64, macos-arm64
curl -fsSL -o fic.tar.gz \
  https://github.com/fiducia-lang/fiducia-lang/releases/download/v<version>/fic-<platform>-<version>.tar.gz
tar -xzf fic.tar.gz

# Move to a directory in your PATH
sudo mv fic /usr/local/bin/
# Or for user-local installation
mv fic ~/.local/bin/

# Verify installation
fic --version
```

## User Commands

```bash
# Validate a project (parse, validate, typecheck — no output file)
fic path/to/project/

# Emit the raw parsed AST as JSON (before validation)
fic path/to/project/ --emit=rawast

# Emit the validated AST as JSON
fic path/to/project/ --emit=ast
fic path/to/project/ --emit=ast -o ast.json

# Emit SDF IR as XML (seL4 Microkit system description)
fic path/to/project/ --emit=ir
fic path/to/project/ --emit=ir -o system.xml

# Emit a Graphviz DOT topology graph and render it
fic path/to/project/ --emit=dot
dot -Tpng path/to/project/project.dot -o topology.png

# Generate a bootable Microkit image (not yet implemented)
fic path/to/project/ --emit=img --board=qemu_virt_aarch64 --profile=debug -o output.img

# Start the LSP server (requires --features lsp build)
fic --lsp

# Help & version
fic --help         # Show help with all --emit options
fic -h             # Show compact help
fic --version      # Show version
```

## Developer Common Workflows

## Prerequisites

### Option A: Nix (recommended)

Nix provides the Rust toolchain and Microkit SDK automatically. No cross-compiler
is needed until `--emit=img` is implemented.

```bash
# Install Nix (if not already installed)
curl --proto '=https' --tlsv1.2 -sSf https://install.determinate.systems/nix | sh -s -- install

# Enter the dev shell — Rust toolchain and Microkit SDK are provided automatically
nix develop
```

### Option B: Manual

```bash
# 1. Install Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# 2. Download and extract the Microkit SDK
# macOS (Apple Silicon):
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.1.0/microkit-sdk-2.1.0-macos-arm64.tar.gz
# Linux (x86-64):
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.1.0/microkit-sdk-2.1.0-linux-x86-64.tar.gz

tar -xzf microkit-sdk.tar.gz

# 3. Download and extract the AArch64 bare-metal cross-compiler
# macOS (Apple Silicon):
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/12.2.rel1/binrel/arm-gnu-toolchain-12.2.rel1-darwin-arm64-aarch64-none-elf.tar.xz
# Linux (x86-64):
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/12.2.rel1/binrel/arm-gnu-toolchain-12.2.rel1-x86_64-aarch64-none-elf.tar.xz

tar -xJf arm-gnu-toolchain.tar.xz
```

## Environment Variables

| Variable | Required for | Description |
|----------|-------------|-------------|
| `MICROKIT_SDK` | integration tests, `--emit=img` | Path to the extracted Microkit SDK |
| `TOOLCHAIN` | `--emit=img` | Cross-compiler prefix (e.g. `aarch64-none-elf`) |
| `PATH` | `--emit=img` | Must include the cross-compiler `bin/` directory |
| `RUST_LOG` | debugging | Log verbosity (`debug`, `info`, `warn`) |
| `RUST_BACKTRACE` | debugging | Show backtraces on panic (`1` or `full`) |

```bash
# Set once — add to your shell profile
export MICROKIT_SDK=<path-to-microkit-sdk>
export TOOLCHAIN=aarch64-none-elf
export PATH=<path-to-arm-gnu-toolchain>/bin:$PATH

# Debug logging
RUST_LOG=debug cargo run -- path/to/project/
RUST_BACKTRACE=1 cargo test
```

### Making Changes

```bash
# Edit → Check → Test → Format → Lint
cargo check && cargo test && cargo fmt && cargo clippy
```

### Full Build & Test

```bash
cargo clean && cargo build --release && cargo test && fic tests/datadiode/ --emit=ir
```

### Install After Changes

```bash
cargo install --path . --force
```

## Testing Patterns

```bash
# Integration tests
cargo test --test integration

# Lowering tests
cargo test lower::tests

# SDF tests
cargo test sdf::tests

# Parser tests
cargo test parser::program::tests

# Single test by name
cargo test test_memory_region_basic

# With output
cargo test -- --nocapture
```

## Troubleshooting

```bash
# Not compiling? Clean and rebuild
cargo clean && cargo build

# Binary not found? Check PATH
echo $PATH | grep cargo

# Old version? Force reinstall
cargo install --path . --force

# Weird errors? Update Rust
rustup update
```

## Git CI Workflow

CI runs on PRs to `main` via two jobs in `.github/workflows/firs.yml`:

| Job | Runs on | Steps |
|-----|---------|-------|
| `cargo` | ubuntu | `cargo test` → `cargo clippy -- -D warnings` → `cargo fmt --check` |
| `nix` | ubuntu | `nix flake check -L` (runs only if cargo passes) |

### Replicate CI locally

```bash
# Set MICROKIT_SDK (required for cargo test — add to your shell profile)
export MICROKIT_SDK=<path-to-microkit-sdk>

# Replicate the cargo job
cargo test
cargo clippy -- -D warnings
cargo fmt --check

# Replicate the nix job
nix flake check -L
```

## Performance

```bash
# Run criterion benchmarks (time + peak heap memory)
cargo bench

# Build timing
cargo build --release --timings

# Runtime timing
time ./target/release/fic tests/datadiode/
```

## Distribution

```bash
# Build release
cargo build --release

# Binary location
ls -lh target/release/fic

# Create package
tar -czf fic-<version>.tar.gz -C target/release fic
```
