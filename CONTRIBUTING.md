# Developer Guide

## Getting Started

```bash
git clone https://github.com/fiducia-lang/fic.git
cd fic
```

Set up your environment using one of the options below, then verify with the demo.

### Setup with Nix (recommended)

Install [Nix](https://nixos.org/download/) only — the dev shell provides the Rust toolchain, Microkit SDK, cross compiler, and libclang automatically:

```bash
# macOS
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install)
# Linux
sh <(curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install) --daemon

# Enter the dev shell (downloads everything on first run, and builds
# pancake2viper once). It sets MICROKIT_SDK, GCC/LD, the Pancake toolchain
# (CAKE_ML, PANCAKE2VIPER_CAKE, PANCAKE2VIPER, VIPER_HOME, Z3_EXE) and Frama-C 33
# with the fic-acsl plugin (FRAMAC, FIC_ACSL_PLUGIN); only
# verifyta is yours to install. Systems: x86_64-linux, aarch64-darwin,
# aarch64-linux.
nix --extra-experimental-features 'nix-command flakes' develop
```

### Setup on a local machine

macOS (Apple Silicon):

```bash
# 1. Install Rust (more options: https://rust-lang.org/tools/install), with
#    the bare-metal target fic's build compiles filib, its PD runtime, for
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup target add aarch64-unknown-none

# 2. Microkit SDK (all releases: https://github.com/seL4/microkit/releases)
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.3.0/microkit-sdk-2.3.0-macos-aarch64.tar.gz
tar -xzf microkit-sdk.tar.gz
export MICROKIT_SDK=<path-to-microkit-sdk>

# 3. AArch64 cross-compiler (all downloads: https://developer.arm.com/downloads/-/arm-gnu-toolchain-downloads)
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/15.2.rel1/binrel/arm-gnu-toolchain-15.2.rel1-darwin-arm64-aarch64-none-elf.tar.xz
tar -xJf arm-gnu-toolchain.tar.xz
export GCC=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-gcc
export LD=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-ld

# 4. libclang (foreign/c.rs, #351 — loaded lazily, only when a
#    project imports a `.h`/`.c` file; not needed to build fic itself)
brew install llvm
export LIBCLANG_PATH="$(brew --prefix llvm)/lib"
```

Linux (x86-64):

```bash
# 1. Install Rust (more options: https://rust-lang.org/tools/install), with
#    the bare-metal target fic's build compiles filib, its PD runtime, for
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup target add aarch64-unknown-none

# 2. Microkit SDK (all releases: https://github.com/seL4/microkit/releases)
curl -fsSL -o microkit-sdk.tar.gz \
  https://github.com/seL4/microkit/releases/download/2.3.0/microkit-sdk-2.3.0-linux-x86-64.tar.gz
tar -xzf microkit-sdk.tar.gz
export MICROKIT_SDK=<path-to-microkit-sdk>

# 3. AArch64 cross-compiler (all downloads: https://developer.arm.com/downloads/-/arm-gnu-toolchain-downloads)
curl -fsSL -o arm-gnu-toolchain.tar.xz \
  https://developer.arm.com/-/media/Files/downloads/gnu/15.2.rel1/binrel/arm-gnu-toolchain-15.2.rel1-x86_64-aarch64-none-elf.tar.xz
tar -xJf arm-gnu-toolchain.tar.xz
export GCC=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-gcc
export LD=<path-to-arm-gnu-toolchain>/bin/aarch64-none-elf-ld

# 4. libclang (foreign/c.rs, #351 — loaded lazily, only when a
#    project imports a `.h`/`.c` file; not needed to build fic itself)
sudo apt install libclang-dev clang
export LIBCLANG_PATH=/usr/lib/llvm-<version>/lib   # find with: llvm-config --libdir
```

### Build and run a demo

```bash
cargo build
cargo install --path .       # fic
cargo install --path fire    # fire
cd demo
fic datadiode --board=qemu_virt_aarch64 --build-profile=debug
```

If the compiler runs without errors, your setup is working. See [CLAUDE.md](CLAUDE.md#compiler-architecture-src) for an overview of the codebase.

## Editor Support

See [`editors/vscode/README.md`](editors/vscode/README.md). If you change the language syntax or grammar, remember to update the TextMate grammars in `editors/vscode/syntaxes/` accordingly.

## Development Workflow

1. **Sync with main** — run `cargo test` on the latest `main` to confirm a clean baseline before starting.

2. **Pick or write an issue** — choose an existing issue or open a new one with at least a problem description and one or more expected goals. Create sub-issues if needed. Aim for a scope that is reviewable in one sitting (typically under ~400 lines changed, 5–10 commits) but meaningful enough to stand on its own. Apply the appropriate labels, link it to the relevant project board, assign it to a milestone, and assign yourself.

3. **Branch and draft PR** — create a branch following the naming convention below, then open a draft PR using the [PR template](.github/PULL_REQUEST_TEMPLATE.md).

   Branch names use the format `<prefix>/<short-description>` with lowercase words separated by `-` (hyphens only — no underscores, dots, or other special characters). Example: `feat/emit-img`.

   | Prefix      | Use for                                 |
   | ----------- | --------------------------------------- |
   | `feat/`     | New tooling or CLI features             |
   | `lang/`     | Language implementation changes         |
   | `fix/`      | Bug fixes                               |
   | `refactor/` | Refactoring with no behaviour change    |
   | `demo/`     | Examples and case studies               |
   | `docs/`     | Documentation-only changes              |
   | `chore/`    | Maintenance, dependencies, CI, config   |

4. **Make changes** — implement, build, and test using `cargo` commands (`cargo -h` for options). Commit after each logical step; keep commits small and reviewable. Rebase onto `main` if the branch starts to drift.

5. **Benchmark and record** — run the benchmarks and compare results against `main`. Document notable changes in the PR description and flag any unexpected performance regressions. CI does this for you once the PR is ready for review, posting its tables — checkpoints, image builds, verification — as a comment.

   ```bash
   # Compiler checkpoints (criterion: time + peak heap). Scope with
   # `--bench benchmark` — unscoped, cargo also runs a test harness,
   # which rejects `--save-baseline` and aborts the run. Commit first, and
   # don't bridge the checkout with `git stash` / `git stash pop`: on a clean
   # tree the stash saves nothing, and the pop applies whatever older stash
   # is on top instead.
   git checkout main && cargo bench -p benchmark --bench benchmark -- --save-baseline main
   git checkout - && cargo bench -p benchmark --bench benchmark -- --baseline main

   # The image and verification, as CI measures them, both on datadiode: the
   # image timed and sized, then `fire verify -o`, whose report ends in the
   # tools' own statistics (`verify contracts …`, `verify model …`). Needs
   # verifyta and Frama-C (see below); each line reads SKIPPED without its
   # tool. CI's comment is `cargo run -p benchmark -- comment`, run where the
   # bench left its outputs (see benchmark/src/main.rs).
   time fire build demo/datadiode/ && wc -c demo/datadiode/build/datadiode.img
   fire build demo/datadiode/ --target=xta && fire verify demo/datadiode/ -o report.txt; grep '^verify' report.txt
   ```

6. **Update documentation** — update any affected docs: `README.md` and `CHEATSHEET.md` for CLI changes, `CLAUDE.md`'s architecture table for structural changes, `editors/vscode/README.md` for editor-related changes, and the Fiducia Language Reference under `book/` for any `.fis` / `.fi` syntax or semantics changes (an `ast/` node's doc keeps its syntax and examples, kept in step with the parser, and links the book's page) (build locally with `mdbook build book/` — see [CHEATSHEET.md → Language Reference](CHEATSHEET.md#language-reference)).

7. **Submit for review** — run the full check locally, then mark the PR ready, confirm all CI checks pass, and request reviewers.

   ```bash
   # Nix
   nix flake check -L
   # Local machine
   cargo test && cargo clippy -p fic -p fire -p benchmark --all-targets -- -D warnings && cargo fmt --check
   ```

   Some integration tests are gated on optional environment variables:

   | Variable        | Used by                | Purpose |
   | --------------- | ---------------------- | ------- |
   | `MICROKIT_SDK`  | image-generation tests | Path to the extracted Microkit SDK |
   | `GCC` / `LD`    | image-generation tests | Cross-compiler binaries |
   | `LIBCLANG_PATH` | `foreign::c` (C reader) tests, and any test importing a `.h`/`.c` file | Directory containing `libclang`. Usually auto-detected (via `llvm-config`, default library paths, or Xcode's toolchain on macOS) without setting this — set it explicitly if `cargo test` reports libclang not found. |
   | `VERIFYTA`      | `--emit=xta` tests     | Path to the UPPAAL `verifyta` binary; `verifyta` on PATH also works (what `fire` reads too). When neither is found, the verdict tests print a notice and skip; the always-run snapshot tests don't depend on this. |

   ### Pancake toolchain (optional)

   `fic` itself needs no toolchain to read `.pnk` imports or their Viper
   contracts: `src/foreign/pnk/pnk.rs` is a plain scanner, and the
   `pancake2viper` *crate* parses the contracts — a git dependency with its
   Viper backend compiled out (no JVM), pinned to the revision
   `nix/pancake2viper.nix` builds the verifier from. Every `cargo test`
   above runs without the toolchain, and `fire`'s one prover test skips when
   it is absent. Proving the contracts is `fire verify`'s job, and it needs
   three external pieces; see [`demo/pingpongpan/`](demo/pingpongpan/).

   `pancake2viper` resolves all four variables below on *every* invocation
   and aborts if any is unset — `CAKE_ML` included, even for `verify`, which
   shells out to `cake --pancake --explore` to parse. Setting only the first
   three gets you a panic, not a diagnostic.

   The quickest route is `nix develop`, which provides all of it, pinned as
   CI uses it (`nix/`): CakeML 3440 and 2960, ViperTools 4.3.1, and a
   pancake2viper wrapped to find its JVM, `java`, `cpp` and cake 2960 by
   itself. On aarch64-linux, which ViperTools has no release for, the z3 is
   nixpkgs' rather than the 4.8.7 Silicon was released with — untested.

   Without nix, by hand:

   ```bash
   # 1. The Viper 4.3.1 toolchain. Pick the archive matching your machine:
   #    ViperToolsLinux.zip, ViperToolsMac.zip, or ViperToolsMacARM.zip on
   #    Apple Silicon (a native arm64 build — no Rosetta needed).
   curl -fsSLO https://github.com/viperproject/viper-ide/releases/download/v4.3.1/ViperToolsMacARM.zip
   unzip -q ViperToolsMacARM.zip -d ViperTools
   export VIPER_HOME=$PWD/ViperTools/backends
   export Z3_EXE=$PWD/ViperTools/z3/bin/z3   # chmod +x it if your unzip dropped the bit

   # 2. The CakeML compiler (verified Pancake backend), at two revisions —
   #    no one revision serves both tools. 3440 for images: 2960's export
   #    stub clobbers the callee-saved x19–x24/x29 of any C calling into
   #    Pancake. 2960 for pancake2viper: it cannot parse 3440's `--explore`
   #    output and silently verifies an empty program. On Linux x86-64 fetch
   #    cake-x64-64.tar.gz instead.
   for rev in 3440 2960; do
     mkdir -p cake-$rev
     curl -fsSL https://cakeml.org/regression/artefacts/$rev/cake-arm8-64.tar.gz | tar -xz -C cake-$rev
     make -s -C cake-$rev/cake-arm8-64 cake
   done
   export CAKE_ML=$PWD/cake-3440/cake-arm8-64/cake
   export PANCAKE2VIPER_CAKE=$PWD/cake-2960/cake-arm8-64/cake
   #    Any FFI a `.pnk` calls needs its `ffi<name>` shim in a sibling `.c`.

   # 3. pancake2viper itself, which proves the Viper contracts against the
   #    Pancake code. No binary releases exist and its CI is Ubuntu-only, so
   #    build from source. Needs a JDK (11–21; Viper 4.3.1 is Feb-2024 Scala)
   #    and network access — its build script fetches asm.jar from Maven.
   git clone --recurse-submodules https://github.com/au-ts/pancake-transpiler
   (cd pancake-transpiler && cargo build --release)
   export PANCAKE2VIPER=$PWD/pancake-transpiler/target/release/pancake2viper
   ```

   On macOS the build aborts with `Library not loaded: @rpath/libjli.dylib`:
   `pancake2viper` embeds the JVM in-process via `jni`, which records no
   rpath for it. Point the loader at the JDK — the macOS analogue of the
   `LD_LIBRARY_PATH` upstream's Dockerfile sets — and both the build and the
   binary work:

   ```bash
   export JAVA_HOME=/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home
   export DYLD_FALLBACK_LIBRARY_PATH=$JAVA_HOME/lib:$JAVA_HOME/lib/server:$JAVA_HOME/lib/jli
   ```

   With all of it set, `cargo test -p fire pancake2viper_proves` runs the
   prover against `demo/pingpongpan/`; without it, that test skips.

   **Kani** checks filib's ring (`filib/src/ring.rs`, `arithmetic.rs`): no access
   leaves the ring's region whatever its header holds, and the index
   arithmetic never overflows. It is not in nixpkgs, so it is not part of
   `nix flake check`; CI runs it on a PR that touches `filib/`. Locally:
   ```bash
   cargo install --locked kani-verifier && cargo kani setup   # once
   cargo kani -p filib
   ```

   **Aeneas** translates filib's index arithmetic (`filib/src/arithmetic.rs`)
   to Lean, where fidus proves it equal to its model of the ring
   (`CoreFi/Ring/Filib.lean`, the translation; `FilibArithmetic.lean`, the
   proofs). After changing `arithmetic.rs`, check that the two repositories
   still agree, with the Aeneas release `FilibArithmetic.lean` names unpacked
   in `<aeneas-dir>`:
   ```bash
   filib/aeneas.sh <aeneas-dir> <fidus>/CoreFi/Ring/Filib.lean
   ```
   If it reports a difference, replace the Lean file with the new translation
   and rebuild fidus. It is run by hand: no CI job runs it.

8. **Address review comments** — for each round of feedback, apply fixes and repeat steps 4–7. Keep the conversation respectful and constructive; once all comments are resolved, ask the reviewer for a final approval.

9. **Rebase and merge** — once approved, rebase-merge the PR into `main` (squash-merge is disabled on this repo — squashing breaks any stacked/descendant branches). Ensure the PR description includes `Closes #<issue>` so the issue is closed automatically.

Aim to open, iterate, and merge a PR within one week. PRs that stay open longer tend to accumulate merge conflicts and become harder to review.

## Code Style

### Parser combinators (winnow)

- **Prefer `seq!` for compound named-field parsers.** When a parser builds a
  struct or struct-shaped enum variant from several sub-parsers, use the
  [`seq!`](https://docs.rs/winnow/latest/winnow/combinator/macro.seq.html)
  macro with explicit field names. It mirrors the AST shape, threads
  `cut_err` and `StrContext` next to the field they belong to, and avoids the
  drift that hand-rolled `let _ = ...; let x = ...;` chains accumulate.

  ```rust
  // Preferred — fields and parsers line up with the AST.
  seq! {
      EventDecl {
          _: (ws, reserved(keyword::EVENT), ws),
          name: cut_err(identifier).context(StrContext::Label("event name")),
          params: carriers,
          _: cut_err((ws, ':', ws))
              .context(StrContext::Expected(StrContextValue::CharLiteral(':'))),
          body: repeat(0.., parse_statement(full_input)),
          _: cut_err((ws, reserved(keyword::END)))
              .context(StrContext::Expected(StrContextValue::StringLiteral("end"))),
      }
  }
  .parse_next(input)
  ```

  See `mapping_decl` in `src/parser/program.rs` and `parse` in
  `src/parser/event.rs` for canonical examples.

- **Use `delimited` / `separated` / `repeat` for list-shaped or
  bracket-shaped grammars.** `'(' items ')'` is `delimited(...)`, comma
  lists are `separated(1.., item, ',')`, repeated prefixes are
  `repeat(0.., preceded(...))`. `seq!` is overkill for these and reads
  worse.

- **One context per `cut_err`.** Attach `.context(StrContext::Label(...))`
  or `.context(StrContext::Expected(...))` directly to the parser that
  produced the error — keep it adjacent so good error messages flow from
  the grammar without a separate error-mapping pass.

## Glossary

Design vocabulary used across the fic issues, the papers and the compiler
source. Use these terms in new issues, PRs and docs.

**orchestration** — the generated per-PD code that owns the event loop
and all communication: the `init()`/`notified()` bodies, channel
dispatch, and every `microkit_*`/`seL4_*` call, lowered from the `.fi`
process algebra via the Ccfg. Matches the `Orchestration` IR type
(`src/ccfg/system.rs`, one per PD) and `src/ast/process.rs`'s own framing
("a process is the orchestration layer of a Fiducia protection
domain"). The orchestration communicates; foreign functions compute.

**foreign implementation** — one imported unit of non-Fiducia code (a
`.h`/`.c` or `.pnk` file, one per `import` declaration in a `.fi`
program; `.rs` has no reader yet). *Never abbreviate to "FI"* — it collides with the
`.fi` file extension, which names the orchestration source, i.e. the
opposite side of the boundary.

**foreign function** — an individual callable inside a foreign
implementation, reached from a computation event (`alias.fn(...)`).
Matches standard FFI ("foreign function interface") usage. Use
"foreign implementation" for the unit, "foreign function" for the
call.

**Ccfg** — Communicating Control-Flow Graph: the compiler IR between
the typed AST and all backends (`src/ccfg/`). One Ccfg per bound entry
point; locations are bare control points; transitions carry a guard
and an event, both the typed AST's nodes. All semantic lowering happens once, into the Ccfg; backends
are emitters over it.

**emitter** — any backend that walks the Ccfg and produces target text
(XTA, C). The second half of the *lower once / emit many*
split, matching `src/emit/` and the `--emit=` flags. The invariant
with teeth: emitters make syntax decisions only — if a backend needs
semantic information the Ccfg does not carry, fix the IR, not the
backend.

**extraction** — reserved for the *verified* emitter path: producing
executable code whose correspondence to the mechanised semantics is
anchored by proof (an eventual Pancake emitter, once the
`unfold(Ccfg) ≈ llts` correspondence exists). Do not use it for today's unverified C emission — the word's job is to
distinguish the path that carries a proof from the ones that don't.

**transpiling** — whole-language, source-to-source translation between
surface languages (Fiducia→Pancake as a standalone translation;
`pancake2viper`). Not the right word for Ccfg backends: emitting a
verification model isn't transpiling, and compiling direct to a binary
is precisely not source-to-source.

**llts** — Local Labelled Transition System: a concept from the CoreFi
paper, mechanised in `fidus/CoreFi/{Llts,Glts}.lean`, capturing CoreFi's
small-step semantics. The compiler has no llts of its own; its closest
counterpart is the Ccfg.

## GitHub Actions

- **Every merged PR** — a version tag is created automatically. All tags are visible in the [Tags history](https://github.com/fiducia-lang/fic/tags).
- **Every PR that touches `filib/`** — Kani checks the ring's harnesses (`kani.yml`).
- **Weekly** — Dependabot opens PRs to update Cargo crate and GitHub Actions dependencies. When merging a Dependabot cargo PR, `Cargo.lock` is updated automatically; the version-bump workflow runs immediately after and regenerates `Cargo.lock` via `cargo generate-lockfile` so the Nix build stays in sync. No manual action is needed.
- **Official releases** — manually triggered via Actions → Release → Run workflow. Builds binaries (linux, macOS) and the VSCode extension, then publishes to [GitHub Releases](https://github.com/fiducia-lang/fic/releases).
