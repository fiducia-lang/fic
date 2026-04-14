# Developer Guide

## Prerequisites

Install Rust (refer to [Installing Rust](https://rust-lang.org/tools/install)):

```bash
# Install Rust and its tools
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Install Microkit SDK (refer to [Microkit Tutorial](https://docs.sel4.systems/projects/microkit/tutorial/part0.html))

### Nix Flake

There is a provided Nix flake and `.envrc` for Nix and NixOS users. The dev shell provides the Rust toolchain and Microkit SDK automatically — no manual setup required. Refer to the [Nix documentation](https://nixos.org/learn/) for background.

```bash
# Install Nix (if not already installed)
# macOS:
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install)
# Linux:
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install) --daemon

# Enter the dev shell (downloads toolchain + SDK on first run)
nix develop

# Build the fic binary (run inside nix develop, or use nix build)
cargo build
nix build

# Run all checks: build + clippy + fmt + integration tests
nix flake check -L
```

### `cargo build` vs `nix build`

| | `cargo build` | `nix build` |
|---|---|---|
| **What it builds** | `fic` Rust crate only | `fic` Rust crate only |
| **Microkit SDK** | Must be installed separately | Fetched and pinned automatically by Nix |
| **Reproducibility** | Depends on your local environment | Fully hermetic — same result on any machine |
| **When to use** | Day-to-day development | Releases, onboarding without manual SDK setup |

Neither command builds the Microkit SDK from source — Nix fetches a pinned pre-built binary and exposes it via `$MICROKIT_SDK`. See [issue #71](https://github.com/fiducia-lang/fiducia-lang/issues/71) for the plan to build from source when we fork Microkit.

### Nix Store and Caching

On first run, `nix develop` and `nix flake check` download dependencies (Rust toolchain, Microkit SDK, Cargo crates) into the [Nix store](https://nixos.org/manual/nix/stable/store/store-path.html) (`/nix/store/`). Subsequent runs reuse the cache and are fast.

The store is **content-addressed** — every path is named by a hash of its inputs, so stale cache is not possible. If any input changes, a new store path is built automatically.

Dependencies are pinned in `flake.lock` and only updated explicitly:

```bash
# Update all flake inputs (nixpkgs, rust-overlay, crane, etc.)
nix flake update

# Update a single input
nix flake update rust-overlay

# Free store paths no longer referenced by any profile or flake
nix store gc
```

Commit `flake.lock` after updating so all contributors build with the same versions.

## Development Workflow

1. **Make changes** to source code
2. **Format code**: `cargo fmt`
3. **Check compilation**: `cargo check` (faster than full build)
4. **Run tests**: `cargo test`
5. **Run lints**: `cargo clippy`
6. **Build release**: `cargo build --release`
7. **Submit the PR for review** tag the PR with [version convention](#versioning-convention) to trigger automatic version bump in CI — a pre-release binary is published to GitHub Releases automatically.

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

# Update dependencies
cargo update
```

Most Cargo crate and GitHub Actions updates are handled automatically by
Dependabot (weekly PRs). Two dependencies require a manual bump:

### Bumping `microkit-tool` (git dep)

`microkit-tool` is pinned to a commit hash in `Cargo.toml` until it is
published on crates.io. To update:

1. Find the new commit hash on [sfulham/microkit](https://github.com/sfulham/microkit)
2. Update `Cargo.toml`:
   ```toml
   microkit-tool = { git = "https://github.com/sfulham/microkit", rev = "<new-hash>" }
   ```
3. Run `cargo test` with `MICROKIT_SDK` set and verify nothing breaks.

Once `microkit-tool` is published on crates.io, remove the `ignore` block in
`.github/dependabot.yml` and switch to a normal semver dep.

### Bumping the Microkit SDK version

The SDK version is pinned in two places:

| File | Line to update |
|------|---------------|
| `.github/workflows/firs.yml` | `curl` URL and `MICROKIT_SDK` path (`2.2.0` → new version) |

Steps:
1. Check the [seL4/microkit releases](https://github.com/seL4/microkit/releases) for the new version.
2. Update `.github/workflows/firs.yml` (the `curl` URL and `MICROKIT_SDK` path).
3. Re-download the local SDK and update your `MICROKIT_SDK` environment variable.
4. Run `cargo test` locally and verify CI passes.

## Run the Compiler

```bash
# Use cargo run
cargo run -- tests/datadiode/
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

Integration tests live in `tests/integration.rs`. All tests run with
`MICROKIT_SDK` set; `test_emit_img` is marked `#[ignore]` pending full
`--emit=img` implementation (issue #74).

```bash
# Run integration tests (requires MICROKIT_SDK)
MICROKIT_SDK=<path-to-microkit-sdk> cargo test --test integration
```

### Run everything

```bash
# All unit + integration + doctests (requires MICROKIT_SDK)
MICROKIT_SDK=<path-to-microkit-sdk> cargo test
```

### `nix flake check` vs `nix build`

`nix flake check` is the single command that validates everything — it is a
strict superset of `nix build`:

| | `nix flake check` | `nix build` |
|---|---|---|
| **clippy** | ✓ | ✗ |
| **rustfmt** | ✓ | ✗ |
| **doc** | ✓ | ✗ |
| **integration tests** | ✓ (with SDK) | ✗ |
| **produces `fic` binary** | ✓ | ✓ |

`packages.default` is included in `checks` (standard crane pattern), so the
binary is built and linked as part of `nix flake check`. Use `nix build` only
when you want just the artifact without running all checks.

### CI

CI runs on PRs targeting `main` only (not on every feature-branch push).

**`.github/workflows/firs.yml`** — runs on every PR to `main`:

| Job | Runs on | Command | SDK |
|-----|---------|---------|-----|
| `cargo` | ubuntu | `cargo test` + clippy + fmt | Downloaded + cached automatically |
| `nix` | ubuntu | `nix flake check` | Injected by Nix |

The nix job only starts if cargo passes. `test_emit_img` is skipped in both
jobs (`#[ignore]`) until #74 is implemented.

**`.github/workflows/prerelease.yml`** — runs on every `v*` tag push (i.e. every merged PR):

| Job | Runs on | Command |
|-----|---------|---------|
| `build` | ubuntu | `cargo build --release` (musl), publishes a pre-release to GitHub Releases |

**`.github/workflows/release.yml`** — manual dispatch only (Actions → "Release" → "Run workflow"):

| Job | Runs on | Command |
|-----|---------|---------|
| `build` | ubuntu + macOS | `cargo build --release` for both platforms |
| `publish` | ubuntu | Promotes the pre-release to a full release and attaches the macOS binary |

**`.github/workflows/release-check.yml`** — runs on `v*` tag push or manual
dispatch (Actions → "Release Check" → "Run workflow"):

| Job | Runs on | Command |
|-----|---------|---------|
| `nix` | ubuntu + macOS | `nix flake check` |

### Replicating CI locally

Before pushing, run the same checks CI runs:

```bash
# Set MICROKIT_SDK to your local SDK path (one-time — add to your shell profile)
export MICROKIT_SDK=<path-to-microkit-sdk>

# Replicate the cargo job (from fic/)
cargo test                  # full suite: lib + integration + doctests
cargo clippy -- -D warnings
cargo fmt --check

# Replicate the nix job (from fic/)
nix flake check -L
```


## Language Reference

The user-facing language reference lives in `book/` at the repo root and is built with
[mdBook](https://rust-lang.github.io/mdBook/) — the same tool used by the Rust Reference
and rustc-dev-guide.

### Install mdBook

```bash
cargo install mdbook
```

### Build the reference

```bash
# From the repo root
mdbook build book/

# Output is written to book/book/ (gitignored)
# Open book/book/index.html in a browser, or:
open book/book/index.html
```

### Live preview

```bash
mdbook serve book/
# Opens http://localhost:3000 and auto-reloads on changes
```

### Structure

```
book/
  book.toml          # mdBook configuration
  src/
    SUMMARY.md       # table of contents
    overview.md      # intro, project layout, comments, numeric literals
    fis-reference.md # .fis declarations (MemoryRegion, ProtectionDomain, Chan, System)
    fi-reference.md  # .fi items (import, Mapping, constructor block)
    types.md         # security labels, page sizes, permissions, variable types
    validation.md    # validation rules + information-flow rules
```

### Adding or updating spec content

Each reference page embeds real, parser-tested examples from `fic/tests/` using mdBook's
`{{#include}}` syntax with ANCHOR markers:

```fis
// ANCHOR: my-example
ProtectionDomain pd(100);
// ANCHOR_END: my-example
```

```markdown
{{#include ../../fic/tests/my_fixture.fis:my-example}}
```

To add a new example:
1. Add `// ANCHOR: name` / `// ANCHOR_END: name` comments to the fixture file in `fic/tests/`
2. Reference it in the appropriate `book/src/*.md` page with `{{#include}}`
3. Run `mdbook build book/` to verify it renders correctly
4. Run `cargo test` to confirm the fixture still parses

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
.github/
└── workflows/
    ├── firs.yml            # CI: cargo + nix (ubuntu) on PRs to main
    ├── prerelease.yml      # Auto pre-release (linux binary) on every v* tag
    ├── release.yml         # Manual full release (linux + macOS) via workflow_dispatch
    └── release-check.yml   # nix flake check (ubuntu + macOS) on v* tags or manual dispatch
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
│   ├── resolve.rs          # Name resolution pass (duplicate/clash detection)
│   ├── validate.rs         # Cross-reference and semantic validation
│   ├── typecheck.rs        # Information flow type checking pass
│   ├── sdf.rs              # Core data structures (System, MemoryRegion, etc.)
│   ├── lower.rs            # Lowering pass (AST → System IR)
│   ├── xml.rs              # SDF XML generation
│   ├── dot.rs              # Graphviz DOT graph generation (--emit=dot)
│   └── lsp.rs              # LSP server (feature-gated, --features lsp)
├── benches/
│   └── benchmark.rs        # Criterion benchmarks (time + memory)
├── tests/
│   ├── integration.rs      # Integration tests (parser, CLI, lower pass)
│   ├── system_1.fis        # Test fixture for .fis parser
│   ├── program_1.fi        # Test fixture for .fi parser
│   └── datadiode/          # Test fixture for project-level parsing
│       ├── datadiode.fis   # System specification (3 PDs, 6 memory regions)
│       ├── eth_outer.fi    # eth_outer PD implementation
│       ├── eth_inner.fi    # eth_inner PD implementation
│       └── dd.fi           # dd PD implementation
└── target/                 # Build artifacts (gitignored)
    ├── debug/              # Debug builds
    └── release/            # Release builds
```
