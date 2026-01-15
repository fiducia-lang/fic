# Fiducia Compiler - Cheatsheet

## Installation

```bash
cd <path to fiducia compiler>/fic
cargo install --path .
```

## User Commands

```bash
# Validate program
fic program.fis

# Generate XML
fic program.fis --emit=sdf

# Custom output
fic program.fis --emit=sdf -o output.system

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

### Code Quality

```bash
cargo fmt                # Format code
cargo fmt --check        # Check formatting
cargo clippy             # Run linter
cargo clippy -- -D warnings  # Fail on warnings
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
cargo clean && cargo build --release && cargo test && fic test_simple.fis --emit=sdf
```

### Install After Changes

```bash
cargo install --path . --force
```

## File Locations

| Item | Location |
|------|----------|
| Source code | `src/` |
| Parser | `src/fis.rs` |
| Tests | `tests/` |
| Test fixtures | `tests/fixtures/` |
| Debug binary | `target/debug/fic` |
| Release binary | `target/release/fic` |
| Installed binary | `~/.cargo/bin/fic` |

## Testing Patterns

```bash
# Parser tests
cargo test fis_test

# Lowering tests
cargo test lower::tests

# SDF tests
cargo test sdf::tests

# Single test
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
# Create test file
cat > hello.fis << 'EOF'
Low MemoryRegion mr1 = new MemoryRegion(1, 0x200000);
ProtectionDomain pd1 = new ProtectionDomain(100);
System = pd1;
EOF

# Compile it
fic hello.fis

# Generate XML
fic hello.fis --emit=sdf -o hello.system

# View output
cat hello.system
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
# Build timing
cargo build --release --timings

# Runtime timing
time ./target/release/fic test_simple.fis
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
