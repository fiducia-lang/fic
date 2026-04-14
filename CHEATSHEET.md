# Fiducia Compiler - Cheatsheet

## Installation (for users)

```bash
# Download and extract the pre-built binary
tar -xzf dist/fic-<version>.tar.gz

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

## Environment Variables

```bash
RUST_LOG=debug cargo run -- path/to/project/  # Debug logging
RUST_BACKTRACE=1 cargo test             # Show backtraces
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
