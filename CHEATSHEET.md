# Fiducia Compiler - Cheatsheet

## Installation

```bash
cd <path to fiducia compiler>/fic
cargo install --path .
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

## Developer Commands

### Build

```bash
cargo build              # Debug build
cargo build --release    # Optimized build
cargo build --features lsp  # Build with LSP server support
cargo check              # Fast compilation check
cargo clean              # Remove build artifacts
```

### Test

```bash
cargo test               # Run all tests
cargo test <pattern>     # Run matching tests
cargo test -- --nocapture  # Show output
```

### Benchmark

```bash
cargo bench              # Run all benchmarks (time + peak heap memory)
cargo bench -- "parse"   # Run matching benchmarks
```

### Code Quality

```bash
cargo fmt                # Format code (uses rustfmt.toml)
cargo fmt --check        # Check formatting
cargo clippy             # Run linter (uses [lints.clippy] in Cargo.toml)
cargo clippy -- -D warnings  # Fail on warnings
cargo doc --no-deps      # Check documentation builds
cargo test --doc         # Run doc tests only
```

### Run

```bash
cargo run -- <args>      # Run via cargo
./target/debug/fic <args>    # Run debug binary
./target/release/fic <args>  # Run release binary
```

### Documentation

```bash
cargo doc --open         # Generate & view docs
```

## Common Workflows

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

## Environment Variables

```bash
RUST_LOG=debug cargo run -- path/to/project/  # Debug logging
RUST_BACKTRACE=1 cargo test             # Show backtraces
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

## Example Usage

```bash
# Validate a project
fic tests/datadiode/

# Emit SDF IR as XML
fic tests/datadiode/ --emit=ir -o hello.system

# Emit a topology graph and render it
fic tests/datadiode/ --emit=dot
dot -Tpng tests/datadiode/datadiode.dot -o topology.png

# Dump AST as JSON
fic tests/datadiode/ --emit=ast
```

## Git Workflow

```bash
# Before commit
cargo test && cargo fmt && cargo clippy

# After commit
cargo build --release && cargo test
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
