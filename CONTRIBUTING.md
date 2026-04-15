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

## Editor Support

The VSCode/Cursor extension lives in `editors/vscode/`. If you change the language syntax or grammar, remember to update the TextMate grammars in `editors/vscode/syntaxes/` accordingly.

## Development Workflow

1. **Sync with main** — pull the latest `main`, build, and run `cargo test` to confirm a clean baseline before starting.

2. **Pick or write an issue** — choose an existing issue or open a new one with at least a problem description and one or more expected goals. Create sub-issues if needed. Aim for a scope that is small enough to review in one sitting (typically under ~400 lines changed, 5–10 commits) but large enough to make a meaningful change. Apply the appropriate labels, link it to the relevant project board, assign it to a milestone, and assign yourself.

3. **Branch and draft PR** — create a branch following the naming convention below, then open a draft PR using the [PR template](.github/PULL_REQUEST_TEMPLATE.md).

   Branch names use the format `<prefix>/<short-description>` with lowercase words separated by `-` (hyphens only — no underscores, dots, or other special characters). Example: `feat/emit-img`.

   | Prefix       | Use for                                      |
   | ------------ | -------------------------------------------- |
   | `feat/`      | New tooling or CLI features                  |
   | `lang/`      | Language implementation changes              |
   | `fix/`       | Bug fixes                                    |
   | `refactor/`  | Refactoring with no behaviour change         |
   | `demo/`      | Examples and case studies                    |
   | `docs/`      | Documentation-only changes                   |
   | `chore/`     | Maintenance, dependencies, CI, config        |

4. **Make changes** — implement, build, and test following the environment-specific steps above. Commit after each logical step; keep commits small and reviewable. Rebase onto `main` if the branch starts to drift.

5. **Benchmark and record** — run `cargo bench` and compare results against `main`. Document notable changes in the PR description and flag any unexpected performance regressions.
   ```bash
   # On main
   git stash && git checkout main && cargo bench -- --save-baseline main
   # On your branch
   git checkout - && git stash pop && cargo bench -- --baseline main
   ```

6. **Submit for review** — mark the PR ready, confirm all CI checks pass, then request reviewers.

7. **Squash and merge** — once approved, squash-merge the PR into `main`. Ensure the PR description includes `Closes #<issue>` so the issue is closed automatically.

Aim to open, iterate, and merge a PR within one week. PRs that stay open longer tend to accumulate merge conflicts and become harder to review.

## GitHub Actions

- **Every merged PR** — a version tag is created automatically. All tags are visible in the [Tags history](https://github.com/fiducia-lang/fic/tags).
- **Weekly** — Dependabot opens PRs to update Cargo crate and GitHub Actions dependencies.
- **Official releases** — manually triggered via Actions → Release → Run workflow. Builds binaries (linux, macOS) and the VSCode extension, then publishes to [GitHub Releases](https://github.com/fiducia-lang/fic/releases).

## Performance

Run `cargo bench` to measure time and peak heap memory for each pipeline stage. Example results on the `tests/datadiode/` fixture (Apple Silicon):

| Stage               | Time   | Peak heap |
| ------------------- | ------ | --------- |
| parse .fis          | 3.8 µs | 2.7 KB    |
| parse .fi (3 files) | 3.6 µs | 0.8 KB    |
| validate            | 280 ns | 0.5 KB    |
| typecheck           | 179 ns | 0.3 KB    |
| lower               | 422 ns | 1.3 KB    |
