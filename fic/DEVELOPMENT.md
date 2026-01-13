# Fiducia Compiler - Developer Guide

## Development Environment Setup

### Prerequisites

1. **Rust toolchain** (stable, 1.70+):
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   rustup update
   ```

2. **Java** (for ANTLR parser generation, if needed):
   ```bash
   # macOS
   brew install openjdk

   # Linux
   sudo apt install default-jdk
   ```

3. **Optional Tools**:
   ```bash
   # Code formatter
   rustup component add rustfmt

   # Linter
   rustup component add clippy

   # Code coverage
   cargo install cargo-tarpaulin
   ```

## Building

### Debug Build (Fast compilation, slower runtime)

```bash
cargo build
```

- Binary: `target/debug/fic`
- Includes debug symbols
- No optimizations
- Use for development and debugging

### Release Build (Slow compilation, fast runtime)

```bash
cargo build --release
```

- Binary: `target/release/fic`
- Optimized for speed
- Stripped debug symbols
- Use for production and benchmarking

### Check Without Building

```bash
cargo check
```

Faster than `cargo build` - only checks if code compiles without generating binaries.

## Cleaning Builds

### Remove All Build Artifacts

```bash
cargo clean
```

This removes the entire `target/` directory (~500MB-1GB).

### Selective Cleaning

```bash
# Clean only release builds
rm -rf target/release

# Clean only debug builds
rm -rf target/debug

# Clean incremental builds (can fix weird compiler errors)
cargo clean -p fic
```

### When to Clean

- Strange compiler errors after changing dependencies
- After switching git branches with different code
- To free up disk space
- Before measuring build times from scratch

## Running

### Using Cargo (Recommended for Development)

```bash
# Run with arguments
cargo run -- test_simple.fis

# Pass options
cargo run -- test_simple.fis --emit=sdf -o output.system

# Run with environment variables
RUST_LOG=debug cargo run -- test_simple.fis
```

### Using Binary Directly

```bash
# Debug binary (faster to compile)
./target/debug/fic test_simple.fis

# Release binary (faster to run)
./target/release/fic test_simple.fis --emit=sdf
```

## Testing

### Run All Tests

```bash
cargo test
```

Expected output:
```
running 24 tests
test structures::tests::... - ok
test allocator::tests::... - ok
...
test result: ok. 24 passed; 0 failed
```

### Run Specific Tests

```bash
# By module
cargo test structures::tests
cargo test allocator::tests
cargo test lower::tests
cargo test parser_test

# By test name pattern
cargo test test_memory_region
cargo test channel

# Single test
cargo test structures::tests::test_page_size_validation
```

### Test with Output

```bash
# Show println! output
cargo test -- --nocapture

# Run tests sequentially (not in parallel)
cargo test -- --test-threads=1

# Both
cargo test -- --nocapture --test-threads=1
```

### Integration Tests

Located in `tests/`:

```bash
cargo test --test parser_test
```

### Test Coverage

```bash
# Install coverage tool
cargo install cargo-tarpaulin

# Generate HTML coverage report
cargo tarpaulin --out Html --output-dir coverage/

# Open report
open coverage/index.html  # macOS
xdg-open coverage/index.html  # Linux
```

### Continuous Testing

```bash
# Install cargo-watch
cargo install cargo-watch

# Auto-run tests on file changes
cargo watch -x test

# Auto-run specific test
cargo watch -x "test lower::tests"
```

## Code Quality

### Formatting

```bash
# Check formatting (CI)
cargo fmt --check

# Auto-format all code
cargo fmt

# Format specific file
rustfmt src/lower/mod.rs
```

Configuration is in `rustfmt.toml` (if it exists) or uses Rust defaults.

### Linting

```bash
# Run clippy
cargo clippy

# Treat warnings as errors (CI mode)
cargo clippy -- -D warnings

# Fix some issues automatically
cargo clippy --fix

# Check specific features/targets
cargo clippy --all-targets --all-features
```

### Documentation

```bash
# Build documentation
cargo doc

# Build and open in browser
cargo doc --open

# Include private items
cargo doc --document-private-items

# Check for broken links
cargo doc --no-deps
```

## Development Workflow

### Recommended Workflow

```bash
# 1. Make changes to source code
vim src/lower/mod.rs

# 2. Quick check compilation
cargo check

# 3. Run tests
cargo test

# 4. Format code
cargo fmt

# 5. Run linter
cargo clippy

# 6. Build release
cargo build --release

# 7. Manual test
./target/release/fic test_simple.fis --emit=sdf

# 8. Commit
git add -A
git commit -m "feat: add new feature"
```

### Pre-Commit Checklist

- [ ] `cargo test` passes
- [ ] `cargo fmt` applied
- [ ] `cargo clippy` has no warnings
- [ ] Added tests for new functionality
- [ ] Updated documentation
- [ ] Manual testing completed

## Parser Development

### Grammar Changes

If you modify the grammar files (`grammar/Lexer.g4` or `grammar/Fiducia.g4`), you need to regenerate the parser.

**IMPORTANT**: The standard ANTLR 4.13.2 does NOT support Rust. You must build the ANTLR tool from antlr4rust.

1. **Install prerequisites**:
   ```bash
   # Java and Maven
   # macOS
   brew install openjdk maven

   # Ubuntu/Debian
   sudo apt install default-jdk maven
   ```

2. **Build ANTLR tool** (only needed once):
   ```bash
   # Clone and build antlr4rust
   cd /tmp
   git clone https://github.com/antlr4rust/antlr4.git
   cd antlr4
   git checkout v0.5.0
   mvn clean package -DskipTests

   # Copy jar to project
   cp tool/target/antlr4-*-complete.jar <path to fiducia compiler>/fic/antlr4-rust.jar
   ```

3. **Regenerate parser automatically**:
   ```bash
   cd <path to fiducia compiler>/fic
   FORCE_ANTLR_REGEN=1 cargo build
   ```

   The `build.rs` script will detect the jar and regenerate parser files.

4. **Verify changes**:
   ```bash
   cargo clean
   cargo build --release
   cargo test
   ```

### Testing Grammar Changes

```bash
# Test that parser accepts valid input
cargo test parser_test

# Test lowering with new grammar
cargo test lower::tests
```

## Debugging

### Using `println!` Debugging

```rust
println!("Debug: value = {:?}", value);
eprintln!("Error: {}", error_msg);
```

Run with:
```bash
cargo run -- test_simple.fis 2>&1 | less
```

### Using `dbg!` Macro

```rust
let result = dbg!(some_expression);
```

### Using Rust Debugger (lldb on macOS)

```bash
# Build with debug symbols
cargo build

# Run with debugger
rust-lldb target/debug/fic
(lldb) run test_simple.fis
(lldb) breakpoint set --name exit_memoryRegionDecl
(lldb) continue
```

### Environment Variables

```bash
# Enable debug logging
RUST_LOG=debug cargo run -- test_simple.fis

# Show backtraces on panic
RUST_BACKTRACE=1 cargo run -- test_simple.fis

# Full backtrace
RUST_BACKTRACE=full cargo run -- test_simple.fis
```

## Performance Profiling

### Build Timing

```bash
# Show build timing
cargo build --release --timings

# Open HTML report
open target/cargo-timings/cargo-timing.html
```

### Runtime Profiling (macOS)

```bash
# Build with symbols
cargo build --release

# Profile with Instruments
instruments -t "Time Profiler" target/release/fic test_simple.fis
```

### Benchmarking

```bash
# Time execution
time ./target/release/fic test_simple.fis --emit=sdf

# Multiple runs
for i in {1..10}; do
  time ./target/release/fic test_simple.fis --emit=sdf
done
```

## Common Tasks

### Adding a New Feature

1. Write failing tests
2. Implement feature
3. Make tests pass
4. Add documentation
5. Run full test suite

### Fixing a Bug

1. Write a test that reproduces the bug
2. Fix the bug
3. Verify test passes
4. Run full test suite
5. Add regression test

### Updating Dependencies

```bash
# Check for outdated dependencies
cargo outdated

# Update to latest compatible versions
cargo update

# Update to latest versions (may break)
cargo upgrade  # requires cargo-edit
cargo build
cargo test
```

## Project Architecture

### Module Organization

```
src/
├── main.rs              # CLI entry point
├── lib.rs               # Library exports
├── structures/          # Data types (System, MemoryRegion, etc.)
├── parser/              # ANTLR-generated (don't edit)
├── allocator/           # Virtual address & channel ID allocation
├── lower/               # Parse tree → System IR transformation
└── xml/                 # SDF XML generation
```

### Data Flow

```
.fis file
  ↓ (Parser - ANTLR generated)
Parse Tree
  ↓ (Lowering Pass - src/lower/)
System IR
  ↓ (XML Generator - src/xml/)
.system XML file
```

### Key Types

- **`System`** - Complete system specification
- **`ProtectionDomain`** - Isolated execution context
- **`MemoryRegion`** - Physical memory allocation
- **`Channel`** - Communication between PDs
- **`VAddrAllocator`** - Virtual address management
- **`ChannelIdAllocator`** - Channel ID assignment

## Tips and Tricks

### Fast Compile Times

```bash
# Use incremental compilation (default in debug)
export CARGO_INCREMENTAL=1

# Use faster linker (macOS)
# Add to ~/.cargo/config.toml:
[target.aarch64-apple-darwin]
rustflags = ["-C", "link-arg=-fuse-ld=lld"]
```

### Working with Large Files

```bash
# Pipe output through less
cargo run -- large_file.fis 2>&1 | less

# Save output to file
cargo run -- large_file.fis > output.log 2>&1
```

### Testing Specific Scenarios

```bash
# Create test files
cat > test_case_1.fis << 'EOF'
Low MemoryRegion mr = new MemoryRegion(10);
ProtectionDomain pd = new ProtectionDomain(100);
EOF

./target/release/fic test_case_1.fis
```

## Resources

- [Rust Book](https://doc.rust-lang.org/book/)
- [Rust by Example](https://doc.rust-lang.org/rust-by-example/)
- [Clippy Lints](https://rust-lang.github.io/rust-clippy/)
- [ANTLR4Rust](https://github.com/antlr4rust/antlr4)
- [Cargo Book](https://doc.rust-lang.org/cargo/)
