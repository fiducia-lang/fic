# Fiducia Compiler (Rust Implementation)

A Rust implementation of the Fiducia language compiler for seL4 Microkit systems. Converts `.fis` files to System Description Format (SDF) XML.

**Parser Generation**: This project uses ANTLR4 with Rust support. Parser files are pre-generated and checked into git for convenience. See the [Parser Regeneration](#parser-regeneration) section if you need to modify the grammar.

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

### Quick Start for Development

**If you just cloned the repository:**

The parser files are already pre-generated and checked into git, so you can build immediately:

```bash
cd /path/to/fiducia-lang/fic
cargo build
```

**If you need to modify grammar files:**

You'll need the ANTLR jar with Rust support. See the [Parser Regeneration](#parser-regeneration) section below for instructions on building it from source.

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
fic/
├── Cargo.toml              # Project configuration and dependencies
├── Cargo.lock              # Locked dependency versions
├── build.rs                # Build script for parser generation
├── antlr4-*.jar            # ANTLR4 tool with Rust support (see setup below)
├── grammar/
│   ├── Lexer.g4            # ANTLR4 lexer grammar
│   └── Fiducia.g4          # ANTLR4 parser grammar
├── src/
│   ├── main.rs             # CLI entry point
│   ├── lib.rs              # Library root
│   ├── parser/
│   │   ├── mod.rs          # Parser module exports (auto-generated)
│   │   ├── lexer.rs        # Generated lexer (auto-generated)
│   │   ├── fiducia.rs      # Generated parser (auto-generated)
│   │   ├── fiducialistener.rs        # Listener trait (auto-generated)
│   │   ├── fiduciabaselistener.rs    # Base listener (auto-generated)
│   │   ├── fiduciavisitor.rs         # Visitor trait (auto-generated)
│   │   └── fiduciabasevisitor.rs     # Base visitor (auto-generated)
│   ├── sdf.rs              # Core data structures (System, MemoryRegion, etc.)
│   ├── allocator.rs        # Virtual address and channel ID allocators
│   ├── xml.rs              # SDF XML generation
│   └── lower.rs            # Lowering pass (parse tree → System IR)
├── tests/
│   └── parser_test.rs      # Integration tests for parser
└── target/                 # Build artifacts (gitignored)
    ├── debug/              # Debug builds
    └── release/            # Release builds
```

### Parser Generation

The parser is generated from grammar files (`grammar/Lexer.g4` and `grammar/Fiducia.g4`) using ANTLR4 with Rust support. The generated files are located in `src/parser/` and include:
- `lexer.rs` - Lexer implementation
- `fiducia.rs` - Parser implementation
- `fiducialistener.rs` - Listener trait for parse tree walking
- `fiduciabaselistener.rs` - Base listener implementation
- `fiduciavisitor.rs` - Visitor trait for parse tree traversal
- `fiduciabasevisitor.rs` - Base visitor implementation
- `mod.rs` - Module exports (re-exports types as FiduciaLexer, FiduciaParser, etc.)

**Note**: These files are auto-generated by `build.rs` and should not be manually edited. They are checked into git for convenience but will be regenerated automatically when missing or when grammar files change.

### Key Dependencies

- **antlr4rust** (v0.5.0) - ANTLR runtime for Rust
- **clap** (v4.5) - Command-line argument parsing
- **quick-xml** (v0.31) - Fast XML generation
- **anyhow** (v1.0) - Error handling
- **thiserror** (v1.0) - Custom error types

### Troubleshooting

#### Parser Regeneration

**When is the ANTLR jar needed?**

The ANTLR jar (`antlr4-*.jar`) is only needed if:
1. You modify the grammar files (`grammar/Lexer.g4` or `grammar/Fiducia.g4`)
2. The parser files in `src/parser/` are missing or corrupted
3. You want to regenerate the parser from scratch

**For normal development**: Parser files are already pre-generated and checked into git. You can build without the jar.

**Note**: The standard ANTLR 4.13.2 **does not support Rust**. You need to build the ANTLR tool from the antlr4rust project.

**To build ANTLR jar from scratch and regenerate the parser:**

1. **Install prerequisites**:
   ```bash
   # Java (for running ANTLR)
   # macOS:
   brew install openjdk

   # Ubuntu/Debian:
   sudo apt install default-jdk

   # Maven (for building ANTLR tool)
   # macOS:
   brew install maven

   # Ubuntu/Debian:
   sudo apt install maven
   ```

2. **Build ANTLR tool with Rust support from source**:
   ```bash
   # Clone the antlr4rust fork of ANTLR4
   cd /tmp
   git clone https://github.com/antlr4rust/antlr4.git
   cd antlr4

   # Checkout the version that matches antlr4rust runtime (v0.5.0)
   git checkout v0.5.0

   # Build the tool (this creates the jar file with Rust support)
   # This may take a few minutes
   mvn clean package -DskipTests

   # The jar will be created at: tool/target/antlr4-*-complete.jar
   # Copy it to your fic project root
   cp tool/target/antlr4-*-complete.jar /path/to/fiducia-lang/fic/
   ```

   **Important**: The jar file name should start with `antlr` and end with `.jar`. The build script will automatically find it. Common names:
   - `antlr4-rust.jar`
   - `antlr4-4.13.3-SNAPSHOT-complete.jar` (from the build)
   - `antlr4-complete.jar`

3. **Regenerate parser automatically**:
   ```bash
   cd /path/to/fiducia-lang/fic

   # Option A: Delete parser files and rebuild (recommended)
   rm -rf src/parser/*.rs src/parser/*.tokens src/parser/*.interp
   cargo build
   ```

   The `build.rs` script will:
   - Detect missing parser files
   - Find the ANTLR jar automatically
   - Generate both Lexer and Parser together (required for `tokenVocab`)
   - Move generated files to `src/parser/`
   - Fix naming conflicts automatically
   - Create `mod.rs` with proper exports

   ```bash
   # Option B: Force regeneration even if files exist
   FORCE_ANTLR_REGEN=1 cargo build
   ```

4. **Manual parser generation** (if you prefer):
   ```bash
   cd /path/to/fiducia-lang/fic

   # IMPORTANT: Generate both files together for tokenVocab to work
   java -jar antlr4-*.jar -Dlanguage=Rust -visitor -listener \
     grammar/Lexer.g4 grammar/Fiducia.g4

   # Move generated files to src/parser/
   mv grammar/*.rs grammar/*.tokens grammar/*.interp src/parser/

   # Fix the Lexer naming conflict
   sed -i '' 's/use antlr4rust::lexer::{BaseLexer, Lexer, LexerRecog};/use antlr4rust::lexer::{BaseLexer, Lexer as LexerTrait, LexerRecog};/' src/parser/lexer.rs

   # Build
   cargo build
   ```

**For most users**: Just use the pre-generated parser files checked into git. Only developers modifying the grammar need to regenerate.

**Build script behavior**:
- If parser files exist and `FORCE_ANTLR_REGEN` is not set → uses existing files
- If parser files are missing → automatically regenerates them
- If grammar files change → triggers rebuild (via `cargo:rerun-if-changed`)

#### Common Parser Generation Errors

**Error: "cannot find tokens file grammar/Lexer.tokens"**
- Cause: Trying to generate Parser before Lexer, or generating them separately
- Solution: Always generate both together: `java -jar antlr4-*.jar -Dlanguage=Rust -visitor -listener grammar/Lexer.g4 grammar/Fiducia.g4`

**Error: "the name `Lexer` is defined multiple times"**
- Cause: Naming conflict between ANTLR-generated struct and imported trait
- Solution: The build script fixes this automatically. If generating manually, apply the sed command shown above.

**Error: "ANTLR jar not found"**
- Cause: No ANTLR jar in project root
- Solution: Build and copy the jar as described in step 2 above, or use existing parser files

**Error: "Parser files not found in src/parser/"**
- Cause: Parser files were deleted or never generated
- Solution: Either copy them from git, or regenerate using the instructions above

#### Clean Rebuild

If you encounter strange build errors:

```bash
# Complete clean rebuild
cargo clean
rm -rf src/parser/*.rs src/parser/*.tokens src/parser/*.interp
cargo build

# Or for release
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
