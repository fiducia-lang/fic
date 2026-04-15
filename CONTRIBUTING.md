# Developer Guide

## Project Structure

See [STRUCTURE.md](STRUCTURE.md).

## Develop with Nix environment (recommended)

Install [Nix](https://nixos.org/download/) only — the dev shell provides the Rust toolchain, Microkit SDK, and cross compiler automatically:

```bash
# macOS
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install)
# Linux
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install) --daemon

# Enter the dev shell (downloads everything on first run)
nix develop
```

Once inside the dev shell, use `cargo` commands as normal for day-to-day work (`cargo -h` for options). Before submitting a PR, run `nix flake check -L` — it covers build, clippy, rustfmt, and all tests with the SDK injected.

```bash
nix flake check -L    # run before submitting a PR
```

## Develop in local machine

### Environment Setup

macOS (Apple Silicon):
```bash
# 1. Install Rust (more options: https://rust-lang.org/tools/install)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# 2. Microkit SDK (all releases: https://github.com/seL4/microkit/releases)
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.2.0/microkit-sdk-2.2.0-macos-aarch64.tar.gz
tar -xzf microkit-sdk.tar.gz
export MICROKIT_SDK=<path-to-microkit-sdk>

# 3. AArch64 cross-compiler (all downloads: https://developer.arm.com/downloads/-/arm-gnu-toolchain-downloads)
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/15.2.rel1/binrel/arm-gnu-toolchain-15.2.rel1-darwin-arm64-aarch64-none-elf.tar.xz
tar -xJf arm-gnu-toolchain.tar.xz
export GCC=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-gcc
export LD=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-ld
```

Linux (x86-64):
```bash
# 1. Install Rust (more options: https://rust-lang.org/tools/install)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# 2. Microkit SDK (all releases: https://github.com/seL4/microkit/releases)
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.2.0/microkit-sdk-2.2.0-linux-x86-64.tar.gz
tar -xzf microkit-sdk.tar.gz
export MICROKIT_SDK=<path-to-microkit-sdk>

# 3. AArch64 cross-compiler (all downloads: https://developer.arm.com/downloads/-/arm-gnu-toolchain-downloads)
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/15.2.rel1/binrel/arm-gnu-toolchain-15.2.rel1-x86_64-aarch64-none-elf.tar.xz
tar -xJf arm-gnu-toolchain.tar.xz
export GCC=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-gcc
export LD=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-ld
```

Use `cargo` commands for day-to-day work (`cargo -h` for options). Before submitting a PR:

```bash
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

## Testing

**Unit tests** live inline in each source module (`src/parser/`, `src/validate.rs`, etc.). **Integration tests** (`tests/integration.rs`) invoke the compiled `fic` binary via the CLI.

```bash
cargo test          # run everything
cargo test --lib    # unit tests only
cargo test --test integration  # integration tests only
```

## GitHub Actions

- **Every merged PR** — a version tag is created automatically (see [Versioning Convention](#versioning-convention)). All tags are visible in the [Tags history](https://github.com/fiducia-lang/fic/tags).
- **Weekly** — Dependabot opens PRs to update Cargo crate and GitHub Actions dependencies.
- **Official releases** — manually triggered via Actions → Release → Run workflow. Builds binaries (linux, macOS) and the VSCode extension, then publishes to [GitHub Releases](https://github.com/fiducia-lang/fic/releases).

## Editor Support

The VSCode/Cursor extension lives in `editors/vscode/`. If you change the language syntax or grammar, remember to update the TextMate grammars in `editors/vscode/syntaxes/` accordingly.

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
