# Fiducia Lang — Claude Code Instructions

## Workflow (all issues/tasks)

Follow this workflow for every issue or task:

### Phase 1: Explore
- Read the issue/task requirements thoroughly
- Explore the codebase to understand relevant files and patterns
- Use subagents for web search if external knowledge is needed (e.g., library APIs, best practices)
- Present findings and options to the user — **wait for approval** before proceeding

### Phase 2: Plan
- Enter plan mode (`EnterPlanMode`)
- Design an implementation plan with clear steps, files to modify, and rationale
- Exit plan mode (`ExitPlanMode`) — **wait for user review/approval** before building

### Phase 3: Build
- Implement the plan step by step
- **Commit after each logical step** — small, reviewable commits (e.g., "add Project type to ast.rs", "add project.rs module", "update CLI for directory input")

### Phase 4: Verify & Document
- Run `cargo test` — if tests fail, only show error messages to the user
- `cargo bench` locally is a fallback only; `benchmark.yml` auto-comments on the PR once it's ready for review
- Update `README.md`, `CONTRIBUTING.md`, and `CHEATSHEET.md` for any new or changed CLI options, usage, or project structure

### Phase 5: Deliver
- **Mandatory before every push to a PR**: run `nix flake check -L` locally and let it finish green — also for nix-only changes. The one exception: a push whose diff is comment or doc text only (no code, no new or renamed files, so `flake.nix`'s source filter can't be involved) skips this gate and the verifyta checks below. It is the exact "Test PR" job (`.github/workflows/firs.yml`): `cargo clippy -p fic -p fire -p benchmark --all-targets -- -D warnings` (tests and benches included), `cargo fmt --check`, `treefmt`, `cargo doc`, full `cargo test` (then `-p fire -p benchmark`), the `fic-acsl` build. `cargo test` passing is not a substitute: the nix build sees only what `flake.nix`'s source filter admits, so a new file extension can pass locally and fail CI
- **Also before every push: the verifyta checks**, which CI cannot run (no UPPAAL licence), so they run only here. With `VERIFYTA` set to the local verifyta: (1) host `cargo test` — without `VERIFYTA` the gated tests skip silently, and the nix sandbox never sees verifyta; (2) the benchmark's verification rows, `cargo build --release -p fic -p fire`, then `nix develop --command target/release/fire build --target=xta demo/pingpong` and `… fire verify demo/pingpong`, likewise for `demo/pingpongpan` and `demo/datadiode` (`fire verify` only verifies the model `fire build` wrote; delete `build/<name>.xta` first after changing fic, since `fire build` keeps a model newer than the sources) (built on the host: the dev shell's `CC` is the cross compiler). Every query passes in all three demos, and datadiode's eth.c contracts are proved
- Summarise what was built and any decisions made
- Send a PR (`gh pr create`) using `.github/PULL_REQUEST_TEMPLATE.md`; first body line: "Drafted by `<agent>`; reviewed and submitted by `@<submitter>`", with the submitter's GitHub handle
- Version tag: `[minor]` for any new feature or breaking/API change (no `[major]` tags pre-POC), no tag for bug fixes and docs
- Continue with any remaining plan steps or follow-up tasks

### PR Review Revisions
When asked to address PR review comments:
1. Fetch comments via `gh api`
2. Apply fixes (Phase 3: Build — commit after each logical step)
3. Run `cargo test` and update docs if needed (Phase 4: Verify & Document)
4. Push and update the PR description
- **No approval needed** between these steps — go straight through

## Issues
- **Milestones `fic v2` and `fic v3` hold implementable issues only**: v2 is today's architecture, v3 the redesign. `[Topic]` issues are project topics for students and contributors.
- **Research questions, planning and working notes are kept outside this repository.** Never refer to them by link or number from an issue, PR, commit message, code comment or doc here; state the open question in words.

## Tool Usage
- **`cargo test`**: Only show failure messages to the user; suppress passing output. Skip running it at all when the user can just as easily run it themselves.

## Code Preferences
- **Always import, never fully-qualify**: `use HashMap;` at the top, not `std::collections::HashMap` inline. Exception: `fmt::Result` stays qualified in `Display` impls (idiomatic Rust).
- **Use `seq!` macro**: Prefer winnow's `seq!` macro for struct-building parsers
- **`cut_err` after disambiguation**: Commit to a parse branch only after the disambiguating keyword
- **Short, meaningful names**: Descriptive function names (e.g., `reserved` over `res` or `token`)
- **Parser entry point**: Each parser submodule exposes its top-level entry as `pub fn parse`. `mod.rs` re-exports with a descriptive alias (e.g. `pub use event::parse as parse_event`).
- **PD-to-file binding**: Filename convention — `eth_outer.fi` implements PD `eth_outer`
- **Design prose lives in the module's opening doc**, not here: this table says what a file is for and names its entry points; the `//!` block says why it is shaped that way.

## Repository Layout
- **Project root**: the git repo root (also the Cargo crate root)
- **CI workflows**: `.github/workflows/`; `benchmark/`, the benchmark workflow's image timing, SLOC and reports
- **Working directory**: repo root for both `cargo` and `git` commands
- **Tests**: a module's unit tests stay inline (`#[cfg(test)] mod tests`); a test that runs the whole pipeline or an external tool (verifyta) is an integration test, `tests/*.rs`, sharing `tests/common/`

## Compiler Architecture (`src/`)
Pipeline: `parse → resolve → type → ccfg → backend → emit`, driven by `frontend.rs`'s `front_end()`: `resolve` (`rast`) `→ tast::build_programs → wfcheck (tailRec) →` the entry-point binding; `main.rs` then runs `infoflow` and `contracts` for the targets that need them; then `middle.rs`'s `middle()`: `ccfg::build → check_protected → check_graphs` (the notified and protected graphs), and for `--check` and the image WF2 (`check_wf2`), which reads the graphs; the backends read `tast` and the Ccfg. Layers: `ast → rast → tast → ccfg`. Read a module's opening `//!` block before changing it: it says why the module is shaped as it is, and the index below only says where things are.

| Dir/File | Role |
|---|---|
| `main.rs`, `frontend.rs`, `middle.rs` | CLI (`clap`); `parse_sources`, `parse`, `resolve`, `front_end`, `contracts`; `middle` |
| `ast/`, `parser/` | The `.fis`/`.fi` syntax tree and the winnow grammar (`parser/` depends on `ast/`, never the reverse) |
| `rast/` | The resolved AST: every name an id (`Env`, `Bodies`), the vaddr layout |
| `tast/` | The typed AST (`TyEnv`, `Tast`); `infoflow.rs`, the information-flow check |
| `ty/`, `base/` | What `tast`'s types are built from; the ids, `TypeRef` and `VarRef` every layer after resolution shares |
| `wfcheck/` | The `WellFormed.lean` checks, a file per check: on `tast` (`check_tail_rec`), on the Ccfg (`check_protected`, every graph; `check_graphs`, the notified and protected ones; `check_wf2`, the cycles, a carried cycle of rings accepted) |
| `ccfg/` | The IR every backend reads (`Ccfg`, `Orchestration`); `ready.rs`, what a `c.ready` in a guard promises (the takes); `steps.rs`, the one table of the loads and stores a ring's ends make |
| `foreign/` (`pnk/`, `c/`) | What `import "file" as alias;` makes callable: `load`, `extract`, `export`; the Pancake and C readers; `pnk/ring.rs`, a ring worked by a Pancake file (`by "ring.pnk"`): its rules, and the specification `export_ring` writes; `pnk/model.rs`, that specification rendered from `ccfg/steps.rs` |
| `fic-acsl/` | The Frama-C plugin (OCaml, dune) printing ACSL specifications as JSON |
| `c_backend/`, `filib/` | The C backend; the PD runtime (`#![no_std]`, embedded by `build.rs`), in `filib/c/` C's memory routines for a PD, proved by `tests/mem_proof.rs`, and in `filib/pnk/` the specification of a ring worked by Pancake as `foreign/pnk/model.rs` renders it, held equal by a test (`UPDATE_EXPECTED=1` rewrites it): its steps for Viper (`ring.vpr`) and the contracts over them (`spec.pnk`) |
| `xta_backend/` (`xta/`) | The UPPAAL model and its XTA syntax; `fire verify` runs `verifyta` on it; `steps.rs`, a ring worked by Pancake as one transition for each step of `ccfg/steps.rs` |
| `emit/` | The `--emit=c`, `dot` and `xta` writers |
| `microkit/`, `error.rs` | The one platform: `entrypoints.rs` (what a PD binds), `sdf.rs` (the SDF), `image.rs` (the image build), `runtime.rs` (filib and `filib/c/` in the link); `Diagnostic` |

Key libraries: **winnow 1.0** (parsing), **annotate-snippets 0.12** (error rendering), **anyhow** (CLI errors only), **microkit-tool** (git dep — `SystemDescription`, image generation)
