# Fiducia Compiler - Cheatsheet

## Installation

```bash
cd <path to fiducia compiler>/fic
cargo install --path .
```

## User Commands

```bash
# Parse a system specification (.fis)
fic system.fis

# Parse a program implementation (.fi)
fic eth_outer.fi

# Parse an entire project directory
fic path/to/project/

# Generate SDF XML from .fis
fic system.fis --emit=sdf
fic system.fis --emit=sdf -o output.system

# Dump AST as JSON (works with .fis, .fi, or directory)
fic system.fis --emit=ast
fic eth_outer.fi --emit=ast
fic path/to/project/ --emit=ast
fic system.fis --emit=ast -o ast.json

# Help & version
fic                # Show help
fic --help         # Show help
fic --version      # Show version
```

## Developer Commands

### Build

```bash
cargo build              # Debug build
cargo build --release    # Optimized build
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
cargo clean && cargo build --release && cargo test && fic tests/system_1.fis --emit=sdf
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
RUST_LOG=debug cargo run -- file.fis    # Debug logging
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
# Single .fis file
fic tests/system_1.fis

# Single .fi file
fic tests/program_1.fi

# Project directory (one .fis + .fi per PD)
fic tests/datadiode/

# Generate XML
fic tests/system_1.fis --emit=sdf -o hello.system

# Dump AST as JSON
fic tests/system_1.fis --emit=ast
fic tests/program_1.fi --emit=ast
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
time ./target/release/fic tests/system_1.fis
```

## Distribution

```bash
# Build release
cargo build --release

# Binary location
ls -lh target/release/fic

# Create package
tar -czf fic-0.4.0.tar.gz -C target/release fic
```
