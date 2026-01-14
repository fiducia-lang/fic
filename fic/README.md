# Fiducia Compiler (Rust Implementation)

A Rust implementation of the Fiducia language compiler for embeded applications on seL4 Microkit systems. 

## For Users

### Installation
```bash
# Install from Source (Recommended) to `~/.cargo/bin/fic`
cd <path to fiducia compiler>/fic
cargo install --path .
```

This installs the `fic` binary to `~/.cargo/bin/fic`, which should be in your PATH.

Or the compiled binary is located at:
```
<path to fiducia compiler>/fic/target/release/fic
```

You can copy it to a directory in your PATH or run it directly.

### Usage

```bash
# codegen from FIducia program to sdf file
fic test_simple.fis --emit=sdf -o app.system

# help manual for fic compiler
fic -h
```
---

## For Developers

### Prerequisites
Install `rust` (refer to following [Installing Rust](https://rust-lang.org/tools/install/)), `java`, `maven` 
### macos 
```bash
# Install rust and its tools 
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# The following needed if you are working on Fiducia grammar
# Install java via brew
brew install openjdk
java -version

# Install maven via brew
brew install mvn
mvn -v
```

### Ubuntu/Debian
```bash
sudo apt install default-jdk
sudo apt install maven
```

### Development Workflow
1. **Make changes** to source code
2. **Format code**: `cargo fmt`
3. **Check compilation**: `cargo check` (faster than full build)
4. **Run tests**: `cargo test`
5. **Run lints**: `cargo clippy`
6. **Build release**: `cargo build --release`
7. **Test manually**: `./target/release/fic test_simple.fis`

### Build the compiler

**If there is no change to the grammar:**

```bash
cd <path-to-fiducia-lang>/fic

# clean previous build, removes target/
cargo clean

# build the binary
cargo build # binanry at `target/debug/fic`
cargo build --release # binanry at `target/release/fic`

# run tests
cargo test

# install fic system-wide
cargo install --path .

# Update Dependencies
cargo update
```

**If there is update to the grammar:**
**Note**: The standard ANTLR 4.13.2 **does not support Rust**. You need to build the `antlr4rust` tool from the source.

```bash
# check out the submodule antlr4rust 
git submodule update --init --recursive

# build antlr4rust with maven
cd antlt4
mvn clean package -DskipTests

# clean up the old generated files
setopt extendedglob
rm -f src/parser/^(*.g4|mod.rs)

# regenerate parser using build.rs
export ANTLR4RS_JAR_PATH="<path-to-fic>/antlr4/tool/target/antlr4-4.13.3-SNAPSHOT-complete.jar"
cargo build

# Or manually regenerate
# create a shortcut to the parser generator
nano ~/.zshrc
alias antlr4rs='java -jar <path-to-fic>/antlr4/tool/target/antlr4-4.13.3-SNAPSHOT-complete.jar'
source ~/.zshrc

antlr4rs -Dlanguage=Rust -visitor -listener Lexer.g4 Fiducia.g4
```

### Run the Compiler 

```bash
# Use `cargo run`
cargo run -- test_simple.fis
cargo run -- test_simple.fis --emit=sdf

# Or use `fic`
cargo install --path .
fic test_simple.fis --emit=sdf
```

### Testing
```bash
# Run all tests
cargo test
# Show println! output from tests
cargo test -- --nocapture
# Show test names as they run
cargo test -- --test-threads=1 --nocapture

# Run Specific Test Modules
cargo test parser_test
cargo test lower::tests
cargo test structures::tests
```

### Code Quality
```bash
# Check Code Formatting
cargo fmt --check

# Automatically format all code
cargo fmt

# Run clippy lints
cargo clippy

# Fail on any warnings
cargo clippy -- -D warnings

# Generate and open API documentation
cargo doc --open
```

### Project Structure

```
fic/
├── Cargo.toml              # Project configuration and dependencies
├── Cargo.lock              # Locked dependency versions
├── build.rs                # Build script for parser generation
├── .gitmodules             # Git submodules configuration
├── antlr4/                 # ANTLR4 with Rust support (submodule)
├── antlr4-*.jar            # Built ANTLR4 jar (generated from antlr4/ submodule)
├── src/
│   ├── main.rs             # CLI entry point
│   ├── lib.rs              # Library root
│   ├── parser/
│   │   ├── Lexer.g4        # ANTLR4 lexer grammar
│   │   ├── Fiducia.g4      # ANTLR4 parser grammar
│   │   ├── mod.rs          # Parser module exports (auto-generated)
│   │   ├── lexer.rs        # Generated lexer (auto-generated)
│   │   ├── fiducia.rs      # Generated parser (auto-generated)
│   │   ├── fiducialistener.rs  # Listener trait (auto-generated)
│   │   ├── fiduciavisitor.rs   # Visitor trait (auto-generated)
│   │   ├── *.tokens        # ANTLR token files (auto-generated)
│   │   └── *.interp        # ANTLR interpreter files (auto-generated)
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

**Note**: The `fiduciabaselistener.rs` and `fiduciabasevisitor.rs` files are generated by ANTLR but automatically removed by `build.rs` because they contain bugs (incorrect lowercase method names).

### Contributing

When contributing to the project:

1. Follow Rust naming conventions (snake_case for functions/variables)
2. Add tests for all new functionality
3. Document public APIs with `///` doc comments
4. Ensure `cargo fmt` and `cargo clippy` pass
5. Run `cargo test` before committing
6. Keep PRs focused on a single feature or fix

### Versioning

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

The version bump happens automatically when a PR is merged to `main`.

### Performance

The Rust implementation is significantly faster than the Python version:
- Compilation time: ~5-10x faster
- Memory usage: Lower and more predictable
- Binary size: ~2-3 MB (release build with optimizations)

### Version History

- **v0.3.0** - Full `.fis` file support with parser, lowering, and SDF XML generation
- Earlier versions focused on data structures and XML generation only
