# Fiducia Compiler (Rust Implementation)

A Rust implementation of the Fiducia language compiler for seL4 Microkit systems. Converts `.fis` files to System Description Format (SDF) XML.

## For Users

### Installation

#### Option 1: Install from Source (Recommended)

```bash
cd <path to fiducia compiler>/rust
cargo install --path .
```

This installs the `fic` binary to `~/.cargo/bin/fic`, which should be in your PATH.

#### Option 2: Use Pre-built Binary

The compiled binary is located at:
```
<path to fiducia compiler>/rust/target/release/fic
```

You can copy it to a directory in your PATH or run it directly.

### Usage

#### Compile and Validate a Fiducia Program

```bash
fic my_program.fis
```

This parses and validates the program, displaying statistics about memory regions, protection domains, and channels.

#### Generate SDF XML Output

```bash
# Generate XML with default output name (input.system)
fic my_program.fis --emit=sdf

# Specify custom output file
fic my_program.fis --emit=sdf -o output.system
```

#### Get Help

```bash
# Show help (any of these work)
fic
fic --help

# Show version
fic --version
```

### Example

```bash
# Test with the included example
fic test_simple.fis --emit=sdf -o test_simple.system
```

Expected output:
```
Converting "test_simple.fis" to System Description File (SDF)...
✓ Generated SDF: "test_simple.system"
  - 4 memory regions
  - 3 protection domains
  - 2 channels
```

---

## For Developers

### Prerequisites

Install Rust and Cargo via [rustup](https://rust-lang.org/tools/install/):
!!Recommended to follow the standard documentation:[Installing Rust](https://rust-lang.org/tools/install/)

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Ensure `~/.cargo/bin` is in your PATH.

### Build the Project

#### Debug Build

```bash
cd <path to fiducia compiler>/rust
cargo build
```

Binary location: `target/debug/fic`

#### Release Build (Optimized)

```bash
cargo build --release
```

Binary location: `target/release/fic`

### Clean Previous Builds

Remove all build artifacts:

```bash
cargo clean
```

This deletes the entire `target/` directory, forcing a complete rebuild on next `cargo build`.

### Run the Compiler

#### Using Cargo (Debug Build)

```bash
# Run with arguments
cargo run -- test_simple.fis

# Generate SDF XML
cargo run -- test_simple.fis --emit=sdf
```

#### Using the Binary Directly

```bash
# Debug binary
./target/debug/fic test_simple.fis

# Release binary (faster)
./target/release/fic test_simple.fis --emit=sdf
```

### Testing

#### Run All Tests

```bash
cargo test
```

This runs:
- 19 unit tests (structures, allocators, XML generation, lowering)
- 5 parser tests
- All integration tests

#### Run Specific Test Modules

```bash
# Run only parser tests
cargo test parser_test

# Run only lowering tests
cargo test lower::tests

# Run only structure tests
cargo test structures::tests
```

#### Run Tests with Output

```bash
# Show println! output from tests
cargo test -- --nocapture

# Show test names as they run
cargo test -- --test-threads=1 --nocapture
```

### Code Quality

#### Check Code Formatting

```bash
# Check if code is formatted correctly
cargo fmt --check

# Automatically format all code
cargo fmt
```

#### Run Lints

```bash
# Run clippy lints
cargo clippy

# Fail on any warnings
cargo clippy -- -D warnings
```

#### Generate Documentation

```bash
# Generate and open API documentation
cargo doc --open
```

### Development Workflow

1. **Make changes** to source code
2. **Format code**: `cargo fmt`
3. **Check compilation**: `cargo check` (faster than full build)
4. **Run tests**: `cargo test`
5. **Run lints**: `cargo clippy`
6. **Build release**: `cargo build --release`
7. **Test manually**: `./target/release/fic test_simple.fis`

### Project Structure

```
rust/
├── Cargo.toml              # Project configuration and dependencies
├── Cargo.lock              # Locked dependency versions
├── grammar/
│   └── Fiducia.g4          # ANTLR4 grammar definition
├── src/
│   ├── main.rs             # CLI entry point
│   ├── lib.rs              # Library root
│   ├── parser/
│   │   └── mod.rs          # ANTLR-generated parser (auto-generated)
│   ├── structures/
│   │   └── mod.rs          # Core data structures (System, MemoryRegion, etc.)
│   ├── allocator/
│   │   └── mod.rs          # Virtual address and channel ID allocators
│   ├── xml/
│   │   └── mod.rs          # SDF XML generation
│   └── lower/
│       └── mod.rs          # Lowering pass (parse tree → System IR)
├── tests/
│   └── parser_test.rs      # Integration tests for parser
└── target/                 # Build artifacts (gitignored)
    ├── debug/              # Debug builds
    └── release/            # Release builds
```

### Parser Generation

The parser is generated from `grammar/Fiducia.g4` using ANTLR4Rust. The generated files are located in `src/parser/` and include:
- `fiducialexer.rs` - Lexer
- `fiduciaparser.rs` - Parser
- `fiducialistener.rs` - Listener trait
- `fiduciabaselistener.rs` - Base listener implementation

**Note**: These files are auto-generated and should not be manually edited.

### Key Dependencies

- **antlr4rust** (v0.5.0) - ANTLR runtime for Rust
- **clap** (v4.5) - Command-line argument parsing
- **quick-xml** (v0.31) - Fast XML generation
- **anyhow** (v1.0) - Error handling
- **thiserror** (v1.0) - Custom error types

### Troubleshooting

#### Parser Generation Issues

If you need to regenerate the parser:

1. Download ANTLR4 jar (version 4.13.3-SNAPSHOT):
   ```bash
   wget https://github.com/antlr4rust/antlr4/releases/download/v0.5.0/antlr4-4.13.3-SNAPSHOT-complete.jar
   ```

2. Generate parser:
   ```bash
   java -jar antlr4-4.13.3-SNAPSHOT-complete.jar -Dlanguage=Rust grammar/Fiducia.g4 -o src/parser -visitor -listener
   ```

#### Clean Rebuild

If you encounter strange build errors:

```bash
cargo clean
cargo build --release
```

#### Update Dependencies

```bash
cargo update
```

### Contributing

When contributing to the project:

1. Follow Rust naming conventions (snake_case for functions/variables)
2. Add tests for all new functionality
3. Document public APIs with `///` doc comments
4. Ensure `cargo fmt` and `cargo clippy` pass
5. Run `cargo test` before committing
6. Keep PRs focused on a single feature or fix

### Performance

The Rust implementation is significantly faster than the Python version:
- Compilation time: ~5-10x faster
- Memory usage: Lower and more predictable
- Binary size: ~2-3 MB (release build with optimizations)

### Version History

- **v0.3.0** - Full `.fis` file support with parser, lowering, and SDF XML generation
- Earlier versions focused on data structures and XML generation only
