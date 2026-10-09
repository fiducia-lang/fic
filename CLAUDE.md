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
- **Mandatory before every push to a PR, no exceptions**: run `nix flake check -L` locally and let it finish green — also for comment-only, doc-only and nix-only changes. It is the exact "Test PR" job (`.github/workflows/firs.yml`): `cargo clippy -p fic -p fire --all-targets -- -D warnings` (tests and benches included), `treefmt`, `cargo doc`, full `cargo test`. `cargo test` passing is not a substitute: the nix build sees only what `flake.nix`'s source filter admits, so a new file extension can pass locally and fail CI
- **Also before every push: the verifyta checks**, which CI cannot run (no UPPAAL licence, #389), so they run only here. With `VERIFYTA` set to the local verifyta: (1) host `cargo test` — without `VERIFYTA` the gated tests skip silently, and the nix sandbox never sees verifyta; (2) the benchmark's verification rows, `cargo build --release -p fic -p fire`, then `nix develop --command target/release/fire verify demo/pingpong` and `… demo/pingpongpan` (built on the host: the dev shell's `CC` is the cross compiler). Every query passes except Q5 in both demos, expected to fail until #355
- Summarise what was built and any decisions made
- Send a PR (`gh pr create`) using `.github/PULL_REQUEST_TEMPLATE.md`; first body line: "Drafted by `<agent>`; reviewed and submitted by @yanliu18"
- Version tag: `[minor]` for any new feature or breaking/API change (no `[major]` tags pre-POC), no tag for bug fixes and docs
- Continue with any remaining plan steps or follow-up tasks

### PR Review Revisions
When asked to address PR review comments:
1. Fetch comments via `gh api`
2. Apply fixes (Phase 3: Build — commit after each logical step)
3. Run `cargo test` and update docs if needed (Phase 4: Verify & Document)
4. Push and update the PR description
- **No approval needed** between these steps — go straight through

## Tool Usage
- **`cargo test`**: Only show failure messages to the user; suppress passing output. Skip running it at all when the user can just as easily run it themselves.

## Code Preferences
- **Always import, never fully-qualify**: `use HashMap;` at the top, not `std::collections::HashMap` inline. Exception: `fmt::Result` stays qualified in `Display` impls (idiomatic Rust).
- **Use `seq!` macro**: Prefer winnow's `seq!` macro for struct-building parsers
- **`cut_err` after disambiguation**: Commit to a parse branch only after the disambiguating keyword
- **Short, meaningful names**: Descriptive function names (e.g., `reserved` over `res` or `token`)
- **Parser entry point**: Each parser submodule exposes its top-level entry as `pub fn parse`. `mod.rs` re-exports with a descriptive alias (e.g. `pub use channel::parse as parse_channel`).
- **PD-to-file binding**: Filename convention — `eth_outer.fi` implements PD `eth_outer`
- **Design prose lives in the module's opening doc**, not here: this table says what a file is for and names its entry points; the `//!` block says why it is shaped that way.

## Repository Layout
- **Project root**: the git repo root (also the Cargo crate root)
- **CI workflows**: `.github/workflows/`
- **Working directory**: repo root for both `cargo` and `git` commands

## Compiler Architecture (`src/`)
Pipeline: `discover → parse → pass → codegen → emit`; the pass order is `symtab → resolve → const_eval → tyctx → layout → typecheck → welltyped`, driven by `main.rs`'s `front_end()`, which builds one `SymbolTable` and threads it to every pass and backend

| File/Dir | Role |
|----------|------|
| `main.rs` | CLI (`clap`); `front_end()` runs the passes and carries their results (`Front`) to the backends |
| `error.rs` | `Diagnostic` / `Diagnostics`, the compiler-wide diagnostics, each an error or a warning (`Severity`) |
| `config.rs` | Compiler configuration types |
| `platform.rs` | `@bind` → kernel entry points (`microkit::EntryPoints`); `init` + `notified` mandatory, resolved at parse time; `--platform` selection |
| `eval/fold.rs` | Compile-time constant evaluation over `ConstValue`: literals, const refs, `sizeof`, arithmetic/bitwise/logical ops. Pure library, driven by `pass/const_eval.rs`; `ConstValue` is also read by `emit/c.rs` and `uppaal/` |
| `ast/` | AST node types, one file per node family; `mod.rs` holds `System`/`Program`/`Fiducia` and flat-re-exports the rest. `parser/` depends on `ast/`, never the reverse |
| `foreign/` | What an `import "file" as alias;` makes callable: `ForeignModule`/`ForeignFn`/`ForeignType` with surface signatures, and per function a `ForeignContract` — its annotations as written (Pancake's `/@ … @/`, a C function's `/*@ … */`), lifted only at extraction; each module also records the file on disk and the include path it was read with; `ForeignModules` is the loaded-modules store beside the AST; these shared types are `module.rs`, and `mod.rs` holds only declarations, re-exports and the `parse` dispatch. `c/clang.rs` reads C with libclang, loaded lazily; `load.rs` is import loading: the `Reader` trait (`read` → the FFI spec), one per language in its directory, and `load`, called by `main`; `rs/rs.rs` is Rust's stub reader (an incomplete module, `complete == false`, until a reader exists); `extract.rs` is contract extraction: the `Lift` trait (one module's contracts → `FnContract`s, one per language in its directory) and `extract`, one per-PD loop over every import into the `ContractTable`, lifting each file once, then the call-site checks (a used value needs a deterministic retval, a guard needs purity; Pancake only for now); `calls.rs` finds every `alias.fn(..)` call in a fic program and how its value is used; `export.rs` is the other direction: the `.fis` data layer written as each language's header under `<project>/include/gen/` before any import is read (every tool gets `<project>/include` on its include path), through the `Header` trait (one per language: `c/header.rs` → `types.h`, `pnk/header.rs` → `types.pnk`); it owns the skeleton, the folded constants and the guarded atomic write; `pnk/` and `c/` are the contract readers. Self-contained, like `uppaal/` and `fir/` |
| `foreign/pnk/` | Pancake: `pnk.rs` scans `export fun` headers, annotations, callees and impurity, running no external tool; `annotation.rs` (named after `pancake2viper::annotation`) lifts the `pancake2viper` crate's annotation IR into `foreign/contract.rs` `Term`s — contract *extraction*, never summarisation; both `impl` the readers' traits (`Reader` in `pnk.rs`, `Lift` in `annotation.rs`). `pancake2viper` proves the contracts (`fire verify`); the model assumes them |
| `foreign/c/` | C: `clang.rs` the reader (above), keeping each function's ACSL comment as written (libclang with `-fparse-all-comments`; adjacent comments arrive merged); `header.rs` `types.h` and how C spells a fic type (`c_decl`, `render_struct`, …, also used by `emit/c.rs`); `mod.rs` only declares and re-exports. ACSL, read from Frama-C's *parsed object*, never from text: `framac.rs` runs `frama-c -fic-acsl-json` (the `fic-acsl/` plugin) at extraction, once per file with ACSL, with `<project>/include` on the include path (`gen/types.h`, each constant a `static const` under `__FRAMAC__` so a contract keeps its name); `acsl.rs` (`impl Lift`) lifts the `Cil_types` nodes to `foreign/contract.rs` `Term`s and takes purity from `assigns`. A failure loses the contracts, never the build; `fire verify` proves them with `frama-c -wp` |
| `foreign/contract.rs` | The language-neutral contract IR: `Term` over parameters, constants and `retval`; `FnContract` (`from_clauses` derives the deterministic retval from a unique `ensures retval == E`, rejects `requires` over the return value); `ContractTable` keyed by `(pd, alias, function)`, `functions(pd)` for the backend. No printer — `uppaal/contract.rs` renders |
| `fic-acsl/` | The Frama-C plugin (OCaml, dune): with `-fic-acsl-json` it prints every function specification as the `Cil_types` logic AST in JSON and decides nothing; inert without the flag. `nix/fic-acsl.nix` builds it against Frama-C 33 for the dev shell and CI (`FRAMAC`, `FIC_ACSL_PLUGIN`); by hand, `dune install` |
| `parser/` | winnow 0.7 grammar for `.fis` and `.fi`, grammar only: `lexer.rs` shared primitives, `system.rs` the `.fis` items, `program.rs` the `.fi`, `data.rs` struct/const fragments shared by both, `types.rs` type expressions and `SecurityLabel`, `expr.rs` expressions (guards are full `Expr`); `mod.rs` re-exports each `parse` under a descriptive alias |
| `symtab/` | The symbol table — *what does this name denote?* One `SystemScope` + one `ProgramScope` per `.fi`, a `Namespace<'s, T: Decl>` per declaration kind, `Scope` falling back program → system and alias → `ForeignScope`. Data only; built by `pass/symtab.rs` |
| `ty/` | Semantic types — *what type does this declaration have?* `Ty`, second-class `FnTy`, `Ty::from_surface` (`int`/`uint` are `int64`/`uint64`). `ty/foreign.rs`: the FFI lowering, one `ForeignTypes` per `ForeignLang`. `ty/context.rs`: `TypingContext` — Σ, Γ, event signatures, Φ — a projection of the symbol table. Data only; built by `pass/tyctx.rs` |
| `pass/symtab.rs` | `build()` → `SymbolTable`: the *declare* phase; the single home of every duplicate-declaration diagnostic and of the local-struct-shadows-system rule; indexes `ForeignModules` |
| `pass/const_eval.rs` | `eval()` → `ConstEnv`: folds every `const` in order, sizes every struct (system and program-local), checks values against declared types; consumed by `emit/c.rs` and `uppaal/` |
| `pass/resolve.rs` | Name resolution, the *define* phase: every reference-existence check, containment direction, struct recursion and duplicate fields, memory-region and IRQ exclusivity, channel declaration rules, call sites, process bodies. Returns `()` |
| `pass/layout.rs` | `layout()` → `VaddrLayout`: mapping vaddr alignment, allocation and overlap, plus the declaration-order PD/channel listing. Runs for every emit target; channel/IRQ ids are `codegen.rs`'s |
| `pass/tyctx.rs` | `build(&SymbolTable, &ConstEnv)` → `TypingContext`, lowering every declared type in one closed pass (unlowerable foreign signatures are absent) |
| `pass/typecheck.rs` | Information flow: no High→Low leak via mappings |
| `pass/welltyped.rs` | WF2 channel-graph acyclicity, and Lean4CoreFi's Ccfg preconditions: `check_tail_rec`, `check_default_recv_free`, `check_recv_headed` |
| `codegen.rs` | AST → `microkit_tool::SystemDescription` (`--emit=img`); owns channel/IRQ id allocation, shared with `emit/sdf.rs` |
| `filib/` | fic's PD runtime, `#![no_std]`: Microkit's scalar debug calls as the Pancake FFIs `ffimicrokit_dbg_*` (the names `foreign::pnk::MICROKIT_FFI` declares; no channel operations). Embedded in `fic` via `compile::FILIB_SOURCES` |
| `compile.rs` | C compilation and Microkit image generation: one Pancake object per distinct import set (`$GCC`, `$CAKE_ML`, rev ≥ 3440), `filib` built once per image and linked after it, `paired_driver_sources` for FFI shims |
| `emit/c.rs` | `--emit=c` and the image build: each PD's `fir::Orchestration` as one threaded state machine (`fic_run`), receive/IRQ-await locations as resume points dispatched from `notified()`, `init()` running the init graph; `.pnk` exports called directly. Interim and never trusted: the trace oracle for the LLVM backend |
| `emit/sdf.rs`, `emit/xml.rs`, `emit/dot.rs` | SDF IR + `lower()` (`--emit=sdf`), SDF → XML, Graphviz DOT (`--emit=dot`) |
| `emit/xta.rs` | `--emit=xta`'s entry point: textual XTA (`<project>.xta`, what verifyta reads) or, with `--layout`, the laid-out flat-system-1.5 XML the GUI opens (`<project>.xml`). Snapshots are the text; the XML is checked by shape |
| `uppaal/` | The UPPAAL model (`--emit=xta`, printed by `emit/xta.rs`): `lower.rs` prints each PD's `Orchestration` as one template (`init` committed, MK-Init; `notified`'s exit back to its head, MK-Restart; interleaving between PDs is UPPAAL's parallel composition); `contract.rs` renders bodies, guards and updates — the one place a foreign call becomes XTA: a contracted export (Viper or ACSL) is a declared function (`requires` as `assert`s, never a guard; the deterministic `ensures` as the `return`), an uncontracted call stays opaque; `testing.rs` is the test support. `fire verify` runs `verifyta` on the text |
| `uppaal/xta/` | The UPPAAL model in XTA, a syntax-level mirror of UTAP's grammar (its `parser.y` is ground truth, never the manual) that prints itself as text (`Display for Nta`; `KEYWORDS` is UTAP's reserved-word table, kept out of names), one file per node family: `nta.rs` (network, labels, `System`), `types.rs`, `expr.rs`, `stmt.rs`, `decl.rs`. One declaration enum per UTAP scope, the local grammars being strictly poorer |
| `fir/` | Fir, the IR between AST and backends: `ccfg.rs` — `Ccfg` and `Orchestration` (one PD's `init` and `notified` graphs), the object Lean4CoreFi's `Ccfg.lean` formalises; `flatten.rs` — `Process → Ccfg`, assuming `pass/welltyped.rs`'s checks |

Key libraries: **winnow 0.7** (parsing), **annotate-snippets 0.12** (error rendering), **anyhow** (CLI errors only), **microkit-tool** (git dep — `SystemDescription`, image generation)
