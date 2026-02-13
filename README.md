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

## Project Structure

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

## More

- [Developer Guide](fic/DEVELOPER.md) — build, test, benchmark, contribute
- [Version History](VERSIONS.md) — changelog
