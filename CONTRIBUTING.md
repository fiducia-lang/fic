# Developer Guide

## Prerequisites

### Setting up Local development environment
1. Install Rust ([more options](https://rust-lang.org/tools/install))
```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

2. Download and extract the Microkit SDK ([all releases](https://github.com/seL4/microkit/releases))
- macOS (Apple Silicon):
```bash
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.2.0/microkit-sdk-2.2.0-macos-aarch64.tar.gz
  ```
- Linux (x86-64):
```bash
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.2.0/microkit-sdk-2.2.0-linux-x86-64.tar.gz
```
```bash
tar -xzf microkit-sdk.tar.gz
```

3. Download and extract the AArch64 bare-metal cross-compiler ([all downloads](https://developer.arm.com/downloads/-/arm-gnu-toolchain-downloads))
- macOS (Apple Silicon):
```bash
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/15.2.rel1/binrel/arm-gnu-toolchain-15.2.rel1-darwin-arm64-aarch64-none-elf.tar.xz
```
- Linux (x86-64):
```bash
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/15.2.rel1/binrel/arm-gnu-toolchain-15.2.rel1-x86_64-aarch64-none-elf.tar.xz
```
```bash
tar -xJf arm-gnu-toolchain.tar.xz
```

### Nix environment (recommended)

Install [Nix](https://nixos.org/download/) only — the dev shell provides the Rust toolchain, Microkit SDK, and cross compiler automatically:

```bash
# macOS
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install)
# Linux
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install) --daemon

# Enter the dev shell (downloads everything on first run)
nix develop
```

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

See [STRUCTURE.md](../STRUCTURE.md).
