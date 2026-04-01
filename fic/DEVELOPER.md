# Developer Guide

## Prerequisites

Install Rust (refer to [Installing Rust](https://rust-lang.org/tools/install)):

```bash
# Install Rust and its tools
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Install Microkit SDK (refer to [Microkit Tutorial](https://docs.sel4.systems/projects/microkit/tutorial/part0.html))

### Nix Flake

There is a provided Nix flake and `.envrc` for Nix and NixOS users with the Rust toolchain and Microkit SDK:

```bash
# Open DevShell
nix develop

# Build
nix build
# OR
cargo build

# Run Linters and Formatters
nix flake check
```

### `cargo build` vs `nix build`

| | `cargo build` | `nix build` |
|---|---|---|
| **What it builds** | `fic` Rust crate only | `fic` Rust crate only |
| **Microkit SDK** | Must be installed separately | Fetched and pinned automatically by Nix |
| **Reproducibility** | Depends on your local environment | Fully hermetic — same result on any machine |
| **When to use** | Day-to-day development | CI, releases, onboarding without manual SDK setup |

Neither command builds the Microkit SDK from source — Nix fetches a pinned pre-built binary and exposes it via `$MICROKIT_SDK`. See [issue #71](https://github.com/fiducia-lang/fiducia-lang/issues/71) for the plan to build from source when we fork Microkit.

## Development Workflow

1. **Make changes** to source code
2. **Format code**: `cargo fmt`
3. **Check compilation**: `cargo check` (faster than full build)
4. **Run tests**: `cargo test`
5. **Run lints**: `cargo clippy`
6. **Build release**: `cargo build --release`
7. **Build the distribution package**: `tar -czf ../dist/fic-<version>.tar.gz -C target/release fic`
8. **Submit the PR for review** tag the PR with [version convention](#versioning-convention) to trigger automatic version bump in CI.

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
fic tests/datadiode/ --emit=img --board=qemu_virt_aarch64 --profile=debug -o datadiode.img
```

## Testing

Tests are split into two tiers depending on whether `MICROKIT_SDK` is available.

### Unit tests (no SDK required)

```bash
# Run all unit tests (excludes integration tests)
cargo test --lib

# Run a specific module
cargo test parser::program::tests
cargo test resolve::tests
cargo test validate::tests
```

### Integration tests

Integration tests live in `tests/integration.rs`. Most run without the SDK; the
5 lower-pass tests are marked `#[ignore]` and only run when the SDK is present.

```bash
# Run integration tests — lower tests shown as "ignored"
cargo test --test integration

# Run all integration tests including lower tests (requires MICROKIT_SDK)
MICROKIT_SDK=/path/to/sdk cargo test --test integration -- --include-ignored
```

### Run everything

```bash
# All unit + integration tests (lower tests skipped without SDK)
cargo test

# All tests including lower tests
MICROKIT_SDK=/path/to/sdk cargo test -- --include-ignored
```

### `nix flake check` vs `nix build`

These are distinct — `nix flake check` does **not** include `nix build`:

| | `nix flake check` | `nix build` |
|---|---|---|
| **clippy** | ✓ | ✗ |
| **rustfmt** | ✓ | ✗ |
| **doc** | ✓ | ✗ |
| **integration tests** | ✓ (with SDK) | ✗ |
| **produces `fic` binary** | ✓ | ✓ |

`packages.default` is included in `checks`, so `nix flake check` is the single
command that validates everything — linting, formatting, tests, and the final
binary. `nix build` is equivalent to just the binary step and is mainly useful
for producing the distributable artifact directly.

### CI

| Job | Command | SDK needed |
|-----|---------|-----------|
| `cargo` (fast, ~30s) | `cargo test --lib` + clippy + fmt | No |
| `nix` (full, ~5min) | `nix flake check` | Yes (injected by nix) |

The cargo job runs first; the nix job only starts if cargo passes. The nix
`integration-tests` check runs `cargo test --test integration -- --include-ignored`
with `MICROKIT_SDK` set, so the lower tests are always exercised in CI.

> `nix build` is equivalent to running just the binary-build portion of
> `nix flake check`. Use it when you only want the artifact without running all checks.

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

| Token                                              | Color                          |
| -------------------------------------------------- | ------------------------------ |
| `High`                                             | **bold red** — classified data |
| `Low`                                              | muted grey — public data       |
| `<->`, `-->`, `\|\|\|`                             | orange — semantic operators    |
| Keywords (`MemoryRegion`, `Chan`, `Mapping`, etc.) | blue                           |
| Protection domain identifiers                      | cyan                           |
| Memory region identifiers                          | green                          |
| Channel names                                      | purple                         |
| Mapping names                                      | yellow                         |

The extension source lives in `editors/vscode/`.

## Versioning Convention

This project uses [Semantic Versioning](https://semver.org/). Version bumps are automated based on PR title tags:

| Tag         | Bump              | When to use                                      |
| ----------- | ----------------- | ------------------------------------------------ |
| `[major]`   | `0.x.x` → `1.0.0` | Breaking changes, major milestones, API redesign |
| `[minor]`   | `0.1.x` → `0.2.0` | New features, backward compatible additions      |
| _(default)_ | `0.1.0` → `0.1.1` | Bug fixes, small improvements, documentation     |

**Examples:**

- `[major] Redesign parser API` → bumps major version
- `[minor] Add support for new channel types` → bumps minor version
- `Fix memory region allocation bug` → bumps patch version

The version bump happens automatically when a PR is merged to `main`. Uses `cargo-edit` (`cargo set-version --bump`) — no Python dependency required.

## Performance

Run `cargo bench` to measure time and peak heap memory for each pipeline stage. Example results on the `tests/datadiode/` fixture (Apple Silicon):

| Stage               | Time   | Peak heap |
| ------------------- | ------ | --------- |
| parse .fis          | 3.8 µs | 2.7 KB    |
| parse .fi (3 files) | 3.6 µs | 0.8 KB    |
| validate            | 280 ns | 0.5 KB    |
| typecheck           | 179 ns | 0.3 KB    |
| lower               | 422 ns | 1.3 KB    |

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
│   ├── config.rs           # sel4 kernel configuration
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
