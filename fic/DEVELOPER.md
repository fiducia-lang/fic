# Developer Guide

## Prerequisites

Install Rust (refer to [Installing Rust](https://rust-lang.org/tools/install)):

```bash
# Install Rust and its tools
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

## Development Workflow

1. **Make changes** to source code
2. **Format code**: `cargo fmt`
3. **Check compilation**: `cargo check` (faster than full build)
4. **Run tests**: `cargo test`
5. **Run lints**: `cargo clippy`
6. **Build release**: `cargo build --release`
7. **Build the distribution package**: `tar -czf ../dist/fic-<version>.tar.gz -C target/release fic`

## Build the Compiler

```bash
cd <path-to-fiducia-lang>/fic

# Clean previous build
cargo clean

# Build the binary
cargo build           # Debug build at target/debug/fic
cargo build --release # Release build at target/release/fic

# Run tests
cargo test

# Install fic system-wide
cargo install --path .

# Create distribution tarball
tar -czf ../dist/fic-<version>.tar.gz -C target/release fic

# Update dependencies
cargo update
```

## Run the Compiler

```bash
# Use cargo run
cargo run -- tests/datadiode/
cargo run -- tests/datadiode/ --emit=sdf
cargo run -- tests/datadiode/ --emit=ast

# Or use fic after installing
cargo install --path .
fic tests/datadiode/
fic tests/datadiode/ --emit=sdf -o hello.system
```

## Testing

```bash
# Run all tests
cargo test

# Show println! output from tests
cargo test -- --nocapture

# Show test names as they run
cargo test -- --test-threads=1 --nocapture

# Run specific test modules
cargo test --test integration      # Integration tests
cargo test lower::tests            # Lowering tests
cargo test sdf::tests              # SDF tests
cargo test parser::program::tests  # Parser unit tests
```

## Benchmarking

```bash
# Run all benchmarks (time + peak heap memory)
cargo bench

# Run a specific benchmark
cargo bench -- "parse .fis"
cargo bench -- "validate"

# Compare against a previous run (criterion tracks history automatically)
cargo bench
```

Benchmarks use [criterion](https://docs.rs/criterion) for statistical timing and a tracking global allocator for peak heap measurement. Results are printed to stdout and HTML reports are saved to `target/criterion/`.

## Code Quality

```bash
# Check code formatting (uses rustfmt.toml)
cargo fmt --check

# Automatically format all code
cargo fmt

# Run clippy lints (uses [lints.clippy] in Cargo.toml)
cargo clippy

# Fail on any warnings
cargo clippy -- -D warnings

# Generate and open API documentation
cargo doc --open

# Run only doc tests
cargo test --doc
```

## Editor Support Development

The VSCode extension lives in `editors/vscode/` at the repo root. It provides TextMate grammars for syntax highlighting — no build step required. To test changes, symlink the extension folder into `~/.vscode/extensions/` and reload VSCode.

## Contributing

When contributing to the project:

1. Follow Rust naming conventions (snake_case for functions/variables)
2. Add tests for all new functionality
3. Document public APIs with `///` doc comments
4. Ensure `cargo fmt` and `cargo clippy` pass
5. Run `cargo test` before committing
6. Keep PRs focused on a single feature or fix

## Versioning

This project uses [Semantic Versioning](https://semver.org/). Version bumps are automated based on PR title tags:

| Tag | Bump | When to use |
|-----|------|-------------|
| `[major]` | `0.x.x` → `1.0.0` | Breaking changes, major milestones, API redesign |
| `[minor]` | `0.1.x` → `0.2.0` | New features, backward compatible additions |
| *(default)* | `0.1.0` → `0.1.1` | Bug fixes, small improvements, documentation |

**Examples:**
- `[major] Redesign parser API` → bumps major version
- `[minor] Add support for new channel types` → bumps minor version
- `Fix memory region allocation bug` → bumps patch version

The version bump happens automatically when a PR is merged to `main`. Uses `cargo-edit` (`cargo set-version --bump`) — no Python dependency required.

## Performance

Run `cargo bench` to measure time and peak heap memory for each pipeline stage. Example results on the `tests/datadiode/` fixture (Apple Silicon):

| Stage | Time | Peak heap |
|-------|------|-----------|
| parse .fis | 3.8 µs | 2.7 KB |
| parse .fi (3 files) | 3.6 µs | 0.8 KB |
| validate | 280 ns | 0.5 KB |
| typecheck | 179 ns | 0.3 KB |
| lower | 422 ns | 1.3 KB |
