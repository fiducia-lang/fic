# Fiducia Compiler (fic)

A Rust implementation of the Fiducia language compiler for embedded applications on seL4 Microkit systems.

## For Users

### Installation

Download the pre-built binary from the `dist/` folder:

```bash
# Download and extract
tar -xzf dist/fic-<version>.tar.gz

# Move to a directory in your PATH
sudo mv fic /usr/local/bin/
# Or for user-local installation
mv fic ~/.local/bin/

# Verify installation
fic --version
```

### Usage

```bash
# Compile a project directory (one .fis + .fi files per PD)
fic path/to/project/

# Generate SDF (System Description File) XML from a project
fic path/to/project/ --emit=sdf -o app.system

# Dump the parsed AST as JSON
fic path/to/project/ --emit=ast
fic path/to/project/ --emit=ast -o ast.json

# Help manual
fic -h
```

The compiler takes a project directory as input. A project directory contains exactly one `.fis` file (system specification) and one `.fi` file per protection domain (filename = PD name).

| Input | Description |
|-------|-------------|
| `directory/` | Parse, validate, and typecheck a project (one `.fis` + `.fi` per PD) |

### Editor Support

**VSCode / Cursor** — syntax highlighting and real-time diagnostics for `.fis` and `.fi` files.

#### Setup

1. Build the compiler with LSP support:
   ```bash
   cd fic
   cargo install --path . --features lsp
   ```
2. Install the extension's dependencies and compile:
   ```bash
   cd editors/vscode
   npm install && npm run compile
   ```
3. Symlink the extension into your editor's extensions directory:
   ```bash
   # VSCode
   ln -s /path/to/fiducia-lang/editors/vscode ~/.vscode/extensions/fiducia

   # Cursor
   ln -s /path/to/fiducia-lang/editors/vscode ~/.cursor/extensions/fiducia
   ```
4. Reload the window (`Cmd+Shift+P` → `Developer: Reload Window`)
5. Open any `.fis` or `.fi` file — syntax highlighting and diagnostics apply automatically

#### LSP Server

The extension launches `fic --lsp` as a language server over stdio. On any file change the server re-runs the full project pipeline (parse, validate, typecheck) and reports errors as red squiggles.

If `fic` is not on your `PATH`, configure the binary location in settings:

```json
{ "fiducia.serverPath": "/path/to/fic" }
```

#### Color scheme (theme-independent)

| Token | Color |
|-------|-------|
| `High` | **bold red** — classified data |
| `Low` | muted grey — public data |
| `<->`, `-->`, `\|\|\|` | orange — semantic operators |
| Keywords (`MemoryRegion`, `Chan`, `Mapping`, etc.) | blue |
| Protection domain identifiers | cyan |
| Memory region identifiers | green |
| Channel names | purple |
| Mapping names | yellow |

The extension source lives in `editors/vscode/`.

---

## For Developers

### Prerequisites

Install Rust (refer to [Installing Rust](https://rust-lang.org/tools/install)):

```bash
# Install Rust and its tools
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

### Development Workflow

1. **Make changes** to source code
2. **Format code**: `cargo fmt`
3. **Check compilation**: `cargo check` (faster than full build)
4. **Run tests**: `cargo test`
5. **Run lints**: `cargo clippy`
6. **Build release**: `cargo build --release`
7. **Build the distribution package**: `tar -czf ../dist/fic-<version>.tar.gz -C target/release fic`

### Build the Compiler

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

### Run the Compiler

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

### Testing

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

### Benchmarking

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

### Code Quality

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

### Project Structure

```
editors/
└── vscode/                 # VSCode extension (syntax highlighting + LSP client)
    ├── package.json        # Extension manifest
    ├── src/extension.ts    # LSP client (launches fic --lsp)
    ├── tsconfig.json       # TypeScript config
    ├── language-configuration-fis.json
    ├── language-configuration-fi.json
    └── syntaxes/
        ├── fiducia-system.tmLanguage.json   # .fis grammar
        └── fiducia-program.tmLanguage.json  # .fi grammar
fic/
├── Cargo.toml              # Project configuration and dependencies
├── Cargo.lock              # Locked dependency versions
├── src/
│   ├── main.rs             # CLI entry point (project discovery, compilation pipeline)
│   ├── lib.rs              # Library root
│   ├── parser/             # Winnow-based parsers (modular structure)
│   │   ├── mod.rs          # Parser module entry point
│   │   ├── ast.rs          # AST type definitions (System, Program, Project)
│   │   ├── datatypes.rs    # Core types (Address, PageSize, Permission, Type)
│   │   ├── infoflow.rs     # Security labels for information flow control
│   │   ├── error.rs        # Parse error diagnostics (annotate-snippets)
│   │   ├── lexer.rs        # Shared lexer (keywords, tokens, comments)
│   │   ├── system.rs       # Grammar rules for .fis files
│   │   ├── program.rs      # Grammar rules for .fi files
│   │   └── allocator.rs    # Virtual address and channel ID allocators
│   ├── validate.rs         # Cross-reference and semantic validation
│   ├── typecheck.rs        # Information flow type checking pass
│   ├── sdf.rs              # Core data structures (System, MemoryRegion, etc.)
│   ├── lower.rs            # Lowering pass (AST → System IR)
│   ├── xml.rs              # SDF XML generation
│   └── lsp.rs              # LSP server (feature-gated, --features lsp)
├── benches/
│   └── benchmark.rs        # Criterion benchmarks (time + memory)
├── tests/
│   ├── integration.rs      # Parser integration tests
│   ├── system_1.fis        # Test fixture for .fis parser
│   ├── program_1.fi        # Test fixture for .fi parser
│   └── datadiode/          # Test fixture for project-level parsing
│       ├── datadiode.fis   # System specification (3 PDs)
│       ├── eth_outer.fi    # eth_outer PD implementation
│       ├── eth_inner.fi    # eth_inner PD implementation
│       └── dd.fi           # dd PD implementation
└── target/                 # Build artifacts (gitignored)
    ├── debug/              # Debug builds
    └── release/            # Release builds
```

### Editor Support Development

The VSCode extension lives in `editors/vscode/` at the repo root. It provides TextMate grammars for syntax highlighting — no build step required. To test changes, symlink the extension folder into `~/.vscode/extensions/` and reload VSCode.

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

The version bump happens automatically when a PR is merged to `main`. Uses `cargo-edit` (`cargo set-version --bump`) — no Python dependency required.

### Performance

Run `cargo bench` to measure time and peak heap memory for each pipeline stage. Example results on the `tests/datadiode/` fixture (Apple Silicon):

| Stage | Time | Peak heap |
|-------|------|-----------|
| parse .fis | 3.8 µs | 2.7 KB |
| parse .fi (3 files) | 3.6 µs | 0.8 KB |
| validate | 280 ns | 0.5 KB |
| typecheck | 179 ns | 0.3 KB |
| lower | 422 ns | 1.3 KB |

### Version History

- **v0.4.0** - Migrated to winnow parser (removed ANTLR4 dependency)
- **v0.3.0** - Full `.fis` file support with parser, lowering, and SDF XML generation
- Earlier versions focused on data structures and XML generation only
