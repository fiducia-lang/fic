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
- **Mandatory before every push to a PR**: run `nix flake check -L` locally and let it finish green — also for nix-only changes. The one exception: a push whose diff is comment or doc text only (no code, no new or renamed files, so `flake.nix`'s source filter can't be involved) skips this gate and the verifyta checks below. It is the exact "Test PR" job (`.github/workflows/firs.yml`): `cargo clippy -p fic -p fire --all-targets -- -D warnings` (tests and benches included), `treefmt`, `cargo doc`, full `cargo test`. `cargo test` passing is not a substitute: the nix build sees only what `flake.nix`'s source filter admits, so a new file extension can pass locally and fail CI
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
- **Tests**: a module's unit tests stay inline (`#[cfg(test)] mod tests`); a test that runs the whole pipeline or an external tool (verifyta) is an integration test, `tests/*.rs`, sharing `tests/common/`

## Compiler Architecture (`src/`)
Pipeline: `discover → parse → pass → codegen → emit`; the pass order is `rast::build (resolution, the vaddr layout, the system rules) → tast::build (constants folded, structs laid out, every declaration and body typed) → infoflow → welltyped` (the last two in `tast/check/`), driven by `frontend.rs`'s `front_end()`, every pass after `rast::build` reading `tast`; the backends read `tast` and the Ccfg (the C backend also `rast`, for Microkit's ids)

| File/Dir | Role |
|----------|------|
| `main.rs` | CLI (`clap`): picks the target, then runs the front end and that target's backend |
| `frontend.rs` | `parse()`: a project directory → `Fiducia` + `ForeignModules`; `resolve()` builds the resolved AST (`rast`) and its bodies; `front_end()` runs the passes, typing the bodies by value, and carries their results (`Front`) to the backends; `contracts()` reads the imports' contracts from `rast`'s modules and `tast`, for `--emit=xta` and `--check` only |
| `error.rs` | `Diagnostic` / `Diagnostics`, the compiler-wide diagnostics, each an error or a warning (`Severity`) |
| `platform.rs` | `--platform` selection: the platforms fic can target (`SUPPORTED`) |
| `microkit.rs` | seL4 Microkit, the platform fic targets: `EntryPoints` (`@bind` → kernel entry points, `resolve` over a program's entries; `init` + `notified` mandatory) and `to_sdf`, `rast` as Microkit's SDF (a node tree Microkit's parser builds into its `SystemDescription`) for the image, with `rast`'s channel/IRQ ids |
| `ast/` | AST node types, one file per node family; `mod.rs` holds `System`/`Program`/`Fiducia` and flat-re-exports the rest. `parser/` depends on `ast/`, never the reverse |
| `foreign/` | What an `import "file" as alias;` makes callable. `module.rs`: the shared types — `ForeignModules` (`load`'s store, which `rast::build` takes over), `ForeignModule`, `ForeignFn`/`ForeignType` (surface signatures), `ForeignContract` (a contract's blocks as written). Three drivers, each over a trait every language implements in its own directory: `load.rs` (`Reader`, `load`: imports → modules), `extract.rs` (`Lift`, `extract`: contracts → `ContractTable` over `tast`, each file lifted once, then the call-site checks, Pancake only), `export.rs` (`Header`, `export`: the `.fis` data layer, typed by `rast` and `tast` with the programs set aside, → `<project>/include/gen/`). `calls.rs`: every `alias.fn(..)` call and how its value is used (`call_sites`, over `tast`). `mod.rs` declares and re-exports |
| `foreign/pnk/` | Pancake: `pnk.rs` (`Reader`) scans `export fun`s, their `/@ … @/` blocks, callees and impurity, running no external tool; `annotation.rs` (`Lift`) lifts the blocks through the `pancake2viper` crate; `header.rs` writes `types.pnk`. `pancake2viper` proves the contracts (`fire verify`); the model assumes them |
| `foreign/c/` | C: `clang.rs` (`Libclang`, the `Reader`) reads signatures and each function's `/*@ … */` with libclang, loaded once per `load`; `acsl.rs` (`Lift`) runs Frama-C with the `fic-acsl/` plugin once per file and lifts its parsed `Cil_types`, purity from `assigns` (a failure drops the contracts, never the build); `header.rs` writes `types.h`, sharing the scalars' C spelling (`c_prim`) and the struct declaration (`struct_decl`) with `c_backend/`. `fire verify` proves the contracts with `frama-c -wp` |
| `foreign/contract.rs` | The neutral contract IR: `Term` over parameters, constants and `retval`; `FnContract` (`from_clauses` derives the deterministic retval); `ContractTable` keyed by the foreign function (`ForeignFnRef`), built only for `--emit=xta` and `--check`; the alias a model names it by is the call site's. Rendered by `xta_backend/contract.rs` |
| `fic-acsl/` | The Frama-C plugin (OCaml, dune): with `-fic-acsl-json` it prints every function specification as the `Cil_types` logic AST in JSON and decides nothing; inert without the flag. `nix/fic-acsl.nix` builds it against Frama-C 33 for the dev shell and CI (`FRAMAC`, `FIC_ACSL_PLUGIN`); by hand, `dune install` |
| `parser/` | winnow 1.0 grammar for `.fis` and `.fi`, grammar only: `lexer.rs` shared primitives, `system.rs` the `.fis` items, `program.rs` the `.fi`, `data.rs` struct/const fragments shared by both, `types.rs` type expressions and `SecurityLabel`, `expr.rs` expressions (guards are full `Expr`); `mod.rs` re-exports each `parse` under a descriptive alias |
| `ty/` | What `tast`'s types are built from: `foreign.rs`, the FFI lowering, one `ForeignTypes` per `ForeignLang` (its scalar table and machine word); `width.rs`, `Width`, the Rust integer type of a fic width — a value enters it by `T::try_from` and computes in it with `checked_*`; `value.rs`, `ConstValue`, a constant's value as a Rust integer of its width (`int8` is an `i8`, `uint` a `u64`), read by `tast`, `xta_backend/` and `foreign/export.rs` |
| `tast/check/` | The checks over `tast` no typing rule makes: `infoflow.rs` — information flow, no High→Low leak via mappings; `welltyped.rs` — WF2 channel-graph acyclicity, and Lean4CoreFi's Ccfg preconditions `check_tail_rec`, `check_default_recv_free`, `check_recv_headed` (run by `front_end` after `tast::build`) |
| `c_backend/` | The C backend: `unit.rs` writes each PD's translation unit (headers, state, runtime, event functions, the Pancake section) from `tast` and the Ccfg (`generate(&Tast, &ccfg::System)`; no `rast`), a program's local structs at its top, before the inlined `.c` imports; `machine.rs` prints its `ccfg::Orchestration` as one threaded state machine (`fic_run`), receive/IRQ-await locations as resume points dispatched from `notified()`, `init()` running the init graph; `.pnk` exports called directly; `names.rs` spells each fic name for C (`CView`, over `tast::ProgramView`) and each `tast` type (`c_ty`, `c_decl`): a name C, the unit or its includes already has becomes `var_<name>`, a process local named like a global `loc_<name>`. Interim and never trusted: the trace oracle for the LLVM backend |
| `image.rs` | `Image` — `configure` sets up the Microkit target from board and profile, `build` generates each PD's C into `build/gen/`, compiles it and assembles the image; one Pancake object per distinct import set (`$GCC`, `$CAKE_ML`, rev ≥ 3440), `filib` built once per image and linked after it, `paired_driver_sources` for FFI shims; the driver and Pancake sources from `rast`'s imports |
| `filib/` | fic's PD runtime, `#![no_std]`: Microkit's scalar debug calls as the Pancake FFIs `ffimicrokit_dbg_*` (the names `foreign::pnk::MICROKIT_FFI` declares; no channel operations). Embedded in `fic` via `image::FILIB_SOURCES` |
| `emit/c.rs` | `--emit=c`: writes `c_backend/`'s sources to `<project>/build/gen/` (or `-o`), uncompiled |
| `emit/dot.rs` | Graphviz DOT (`--emit=dot`) of `rast`'s PDs, regions, channels and mappings |
| `emit/xta.rs` | `--emit=xta`'s entry point: textual XTA (`<project>.xta`, what verifyta reads) or, with `--layout`, the laid-out flat-system-1.5 XML the GUI opens (`<project>.xml`), written through quick-xml's `Writer`. Snapshots are the text; the XML is checked by shape |
| `xta_backend/` | The UPPAAL model (`--emit=xta`, printed by `emit/xta.rs`): `model.rs` transpiles `tast` and the Ccfg (`transpile(&Tast, &ccfg::System, &ContractTable)`) to the model: consts and channels as global declarations, each PD's variables and events, and its `Orchestration` as one template (`init` committed, MK-Init; `notified`'s exit back to its head, MK-Restart; interleaving between PDs is UPPAAL's parallel composition); `contract.rs` renders bodies, guards and updates — the one place a foreign call becomes XTA: a contracted export (Viper or ACSL) is a declared function (`requires` as `assert`s, never a guard; the deterministic `ensures` as the `return`), an uncontracted call stays opaque; `fire verify` runs `verifyta` on the text |
| `xta_backend/xta/` | The UPPAAL model in XTA, a syntax-level mirror of UTAP's grammar (its `parser.y` is ground truth, never the manual) that prints itself as text (`Display for Nta`; `KEYWORDS` is UTAP's reserved-word table, kept out of names), one file per node family: `nta.rs` (network, labels, `System`), `types.rs`, `expr.rs`, `stmt.rs`, `decl.rs`. One declaration enum per UTAP scope, the local grammars being strictly poorer |
| `rast/` | `rast`, the resolved AST (`ast → rast → tast → ccfg`): every name an id. `tree.rs` — `Env`, the environment: every declaration (system arenas, one `Program` per `.fi`, the imported files, moved in from `ForeignModules`), `TypeRef` and `build`, which rejects duplicate declarations of a kind (and a local struct named like a system struct), the first winning, and warns on a constant whose name is not upper case; `check.rs` — the system rules no name lookup catches (IRQ and memory-region exclusivity, channel self-loops, sync priority and array payloads, duplicate and recursive struct fields); `id.rs` — `IdVec` arenas and the id types; `system.rs`, `program.rs` — the declarations (a node only where resolution changes it: memory regions and PDs are the AST's nodes, cloned; every mapping is one node, `system.rs`'s `Mapping`, in `Env.mappings` with its PD (`MappingId` project-wide) in declaration order: a channel buffer's two, built with the channel (a `Buffer` naming them; `Buffer::PERMS`, their permissions), then each program's own; `expr.rs` — `Expr`, `VarRef`, `Callee` (the import and the read function every call resolves to, or the build fails); `body.rs` — `Rast` (each program's `EventBody`s and `ProcBody`s, apart from the declarations, which hold only the signatures), `Proc`, `Event` (a computation `Comp`, a channel `Comm`, or an `Irq`), `Stmt`, each body's `Local` table (a signature's parameters or carriers first, typed by it), and the walk that builds them with the scope rules (binder lifetime, read-only carriers and parameters, process and event arity, shadowing warnings); `scope.rs` — what a name in a body denotes (`BodyScope`: frames, then globals, then consts). `tree.rs`'s `build` runs first in `front_end`, through `resolve` (`Front.env`; `--emit=rast` prints the declarations and the bodies, untyped): a declaration's id is its AST position; `layout.rs` allocates each mapping's and channel buffer's vaddr first (pinned ones aligned, the rest bump-allocated per PD, overlaps rejected), then `ids.rs` each PD's IRQ and channel-end ids (one counter per PD, IRQ first, ids 0..=62), constants in the generated C — deprecated: Microkit's, not the language's, kept in `rast` for the C backend |
| `tast/` | `tast`, the typed AST (`rast → tast`): every declaration typed, the type on the node, references by id. `ty.rs` — `Ty` (`int`/`uint` sized, `Address` is `Addr(None)`, `m.vaddr` is `Addr(Some(region))`), folded `ArrayLen` keeping its written const, `FnSig`, the lowering of written and foreign types; `system.rs` — consts typed against their declared types and folded in declaration order, structs laid out once (`Layouts`), packed with field offsets, channel payload types; `fold.rs` — a typed constant expression folded in its types, each value a Rust integer of its width and each operation Rust's checked one (`ty/width.rs`), for a const and for every constant subexpression of a body, so a constant overflow is a compile error; `scope.rs` — where an expression is typed (`Site::System`, a `.fis` constant; `Site::Body`); `ops.rs` — the operators' rules; `program.rs` — a program's globals, locals (a receive binder typed as its channel's payload), Φ per import, and its PD's end of every channel (`ChanEnd`: the endpoint and its Microkit id), its IRQ's Microkit id, (the mappings are `Tast.mappings`, `rast`'s; `Tast::paddr_reads` is the mappings whose `.paddr` a body reads, for the loader's patches); `expr.rs` — typed expressions, bidirectional (`expr` the algorithm, `check` the one subsumption; strict widths, `e as T` the one explicit conversion, Rust's semantics); `body.rs` — typed statements and process terms (guards `bool`, sends of `Σ(c)` at an endpoint that may send, receives at one that may receive, carriers and process arguments by type, one type per receive binder name); `tree.rs` — `Tast` and `build` over `rast` and its bodies, taken by value, one closed pass, declarations first then bodies (`Front.tast`, `--emit=tast`). `byte` is `uint8`. `view.rs` — `ProgramView`, what one program's ids name: the accessors a backend reads `tast` through, and its PD's mappings (each channel buffer at its ends, then its own). Each import's Φ entry carries its function's name; a separately compiled `.h` driver's signature may not name a local struct. Both backends read `tast` |
| `ccfg/` | The IR every backend reads, its declarations `tast`'s (copied nothing; a backend reads `tast` beside it): `build.rs` — `build(&Tast)` → `System` (`--emit=ccfg`); `system.rs` — `System`, one `Orchestration` per program with processes (by `ProgId`), its `init`/`notified` graphs; `graph.rs` — `Ccfg`, `Edge` (guard beside at most one `Label`, `tast`'s `Event` or `Hang`, and the `ProcId` they were written in, whose locals they name), the object Lean4CoreFi's `Ccfg.lean` formalises; `flatten.rs` — `tast::Proc → Ccfg` (Lean's `Proc.lower`/`toCcfg`), assuming `tast/check/welltyped.rs`'s checks |

Key libraries: **winnow 1.0** (parsing), **annotate-snippets 0.12** (error rendering), **anyhow** (CLI errors only), **microkit-tool** (git dep — `SystemDescription`, image generation)
