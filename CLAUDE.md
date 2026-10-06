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
- **Commit after each logical step** (one discrete change per commit)
- Keep commits small and reviewable (e.g., "add Project type to ast.rs", "add project.rs module", "update CLI for directory input")

### Phase 4: Verify & Document
- Run `cargo test` — if tests fail, only show error messages to the user
- `cargo bench` locally is a fallback only; `benchmark.yml` auto-comments on the PR once it's ready for review
- Update `README.md`, `CONTRIBUTING.md`, and `CHEATSHEET.md` to reflect any new or changed CLI options, usage, or project structure

### Phase 5: Deliver
- Run CI locally with `nix flake check -L` — this is the exact "Test PR" job (`.github/workflows/firs.yml`): `cargo clippy -p fic -p fire --all-targets -- -D warnings` (tests and benches included), `treefmt`, `cargo doc`, full `cargo test`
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

## Repository Layout
- **Project root**: the git repo root (also the Cargo crate root)
- **CI workflows**: `.github/workflows/`
- **Working directory**: repo root for both `cargo` and `git` commands

## Compiler Architecture (`src/`)
Pipeline: `discover → parse → pass → codegen → emit`; the pass order is `symtab → resolve → const_eval → tyctx → layout → typecheck → welltyped`, driven by `main.rs`'s `front_end()`, which builds one `SymbolTable` and threads it to every pass and backend

| File/Dir | Role |
|----------|------|
| `main.rs` | CLI (`clap`), pipeline orchestration |
| `error.rs` | `Diagnostic` / `Diagnostics` — compiler-wide error types |
| `config.rs` | Compiler configuration types |
| `platform.rs` | `@bind` → kernel entry points (`microkit::EntryPoints`); `init`+`notified` mandatory, resolved at parse time; `--platform` selection |
| `eval/fold.rs` | Expression *evaluation* library — the compile-time const subset: literals, const refs, `sizeof`, arithmetic/bitwise/logical ops over `ConstValue`. Pure functions, no pass logic, no runtime: the same data/logic split as `symtab/` and `ty/`. Driven by `pass/const_eval.rs`; `ConstValue` is also read by `emit/c.rs` and `uppaal/` |
| `ast/` | AST node type definitions, one file per node family (`channel.rs`, `data.rs`, `event.rs`, `expr.rs`, `process.rs`, `program.rs`, `statement.rs`, `system.rs`, `types.rs`, `infoflow.rs`); `mod.rs` holds the top-level `System`/`Program`/`Fiducia` nodes and flat-re-exports the rest — mirrors rustc's `rustc_ast`/`rustc_parse` split, so `parser/` depends on `ast/`, never the reverse |
| `foreign/` | The functions a program can call through an `import "file" as alias;` (#349), and the readers that produce them — a self-contained module (no dependency on the rest of fic beyond its own types), the same shape as `uppaal/`/`fir/`, rather than split across `ast/`/`parser/`. `ForeignModule`/`ForeignFn`/`ForeignType`, the exported functions of imported `.h`/`.c`/`.rs`/`.pnk` files with *surface* signatures (rustc `ForeignMod` precedent) plus each function's verifier `annotations` and `impurity` as the reader found them; `ForeignModules`, the loaded-modules store keyed by normalised project-relative path — a session-level value *beside* the AST, not a field of `Fiducia`, as rustc's `CStore` sits beside `ast::Crate` and Swift's loaded modules beside its `SourceFile`s. `c.rs` embeds libclang (`clang`/`clang-sys`, `runtime` feature — loaded lazily, only when a project actually imports a `.h`/`.c` file), exported ⇔ non-`static` non-`inline`; `rust.rs` is a later slice — its modules are `complete == false`; `pnk/` is the Pancake reader and its contracts, see below |
| `foreign/pnk/` | Pancake: reader and contracts together, since a `.pnk` import's whole point is the contract its annotations give. `pnk.rs` is a scanner over the source text, no toolchain — `export fun` headers with word shapes, each body's leading `/@ … @/` annotations verbatim, its callees and why it is impure (FFI call, store, shared memory, `raise`, a global written), transitively. `contract.rs` parses the Viper subset (`requires`/`ensures` over parameters and `.fis` constants; `retval`, `old`, arithmetic, comparisons, `! && \|\|`, `? :`) into `Term`s and derives one deterministic retval per function (`ensures retval == E`) — contract extraction, not summarisation: fic trusts and mechanically translates the contract as written, deriving nothing by its own analysis; `calls.rs` finds every foreign call site of a program with how its value is used; `mod.rs`'s `ContractTable::build(&SymbolTable)` builds the table from the read `.pnk` modules and checks the call sites (a used value needs a deterministic retval, a guard needs purity), and `functions(pd)` lists every `(alias, contract)` pair for `uppaal/lower.rs` to declare. No toolchain: `pancake2viper` proves the contracts (`fire verify`), the model assumes them |
| `parser/` | winnow 0.7 parsers for `.fis` and `.fi` files — grammar only; node types live in `ast/` |
| `parser/mod.rs` | Re-exports; public API for the parser subsystem |
| `parser/expr.rs` | Expression grammar: literals, arithmetic/bitwise ops, calls; guards are full `Expr` |
| `parser/lexer.rs` | Shared primitives: `identifier`, `keyword`, `reserved`, `symbol`, `ws` |
| `parser/program.rs` | Grammar for `.fi` files |
| `parser/system.rs` | Grammar for `.fis` files — all top-level items (memory regions, protection domains, channels, system composition) in one file; data-layer grammar lives in `parser/data.rs` |
| `parser/data.rs` | Data-layer grammar (struct/const declarations) — shared fragments used by both the `.fis` and `.fi` surfaces (#239) |
| `parser/types.rs` | Type expression grammar (`Address`, `PageSize`, `Permission`, language types) plus `SecurityLabel` keyword grammar (High/Low) |
| `symtab/` | The symbol table — *what does this name denote?* Name-keyed `SymbolTable` over a parsed `Fiducia` and its `ForeignModules`: one `SystemScope` (`.fis`) + one `ProgramScope` per `.fi`, names grouped by declaration kind — one generic `Namespace<'s, T: Decl>` (name → `&'s T`, source-order iteration) per kind, `Scope` view falls back program → system for structs and walks alias → imported file → `ForeignFn` (`Scope::foreign`); one `ForeignScope` per imported path, shared across PDs. Data structures only; built by `pass/symtab.rs`, read by every later pass and backend via `main`'s `Front`. Borrows, not `Rc`, until a consumer needs a table that outlives the AST |
| `ty/` | Semantic types — *what type does this declaration have?* `Ty` (`Prim`, `AddrIn(region)` provenance with `Addr(m) <: Addr`, nominal `Struct`, `Array`), second-class `FnTy` (the paper's system types σ need no enum — Σ stores each channel's/mapping's τ directly); `Ty::from_surface` (fic surface types, array lengths folded through `ConstEnv`). `ty/foreign.rs`: the FFI-boundary lowering, one `ForeignTypes` implementation per `ForeignLang` (`C`, `Rust`, `Pancake`; `lowering(lang)` dispatches) — the type-system mirror of the backend's per-target ABI (#338); widths are `AArch64` LP64/AAPCS64 (plain C `char` is unsigned). `ty/context.rs`: `TypingContext` — the declaration-level environments as a *projection of the symbol table* (same two scopes, name-keyed): Σ (channel/mapping element types, IRQs) at system level; Γ (globals), event carrier signatures, and Φ (import alias → `ForeignFn` → `FnTy`) per program. Data structures only; built by `pass/tyctx.rs` |
| `pass/symtab.rs` | `build()` → `SymbolTable` — the *declare* phase, first pass after parsing; the single home of every duplicate-declaration diagnostic (all kinds, both scopes, import aliases included) and of the local-struct-shadows-system rule; indexes the `ForeignModules` store that `main::load_imports` filled after parsing (an `Import` resolves to a module by its normalised path) |
| `pass/const_eval.rs` | `eval()` → `ConstEnv` — mandatory closed pass after `resolve`: folds every `const` in declaration order (`sizeof` re-entering sizing), sizes every struct (system + program-local #239), checks folded values against declared types; consumed by `emit/c.rs` (`<project>_types.h`, `<pd>_types.h`) and `uppaal/`. Unknown/recursive structs are skipped, never re-reported |
| `pass/resolve.rs` | Name resolution — the *define* phase over the `SymbolTable`: every reference-existence check (channel/system-composition PD refs, channel-buffer and mapping MR refs, struct field types, channel payload structs), containment direction (local structs may name system structs, never the reverse), struct recursion, duplicate fields, memory-region exclusivity, channel declarations (distinct endpoints, sync sender-priority < receiver-priority, payload a struct or scalar), IRQ exclusivity across PDs, call sites (`alias.fn(..)`: the alias is an import of the program; the function is exported by the imported file, when read), and process bodies (#321: `Name(args)` → declared process + argument count, `evt.x` → declared event + carrier count, `c?x`/`c!e` → declared channel; variables of every kind are the scope-chain check's business, #135). Returns `()` |
| `pass/layout.rs` | `layout()` → `VaddrLayout` — every check about a mapping's vaddr (alignment, allocation, overlap; `VAddrAllocator`, crate-private), plus the declaration-order PD/channel listing replacing `SystemTopology` (#151). Runs universally for every emit target (#233). Channel/IRQ id allocation lives in `codegen.rs` instead — only SDF-shaped backends need ids |
| `pass/tyctx.rs` | `build(&SymbolTable, &ConstEnv)` → `TypingContext` lowers every declared type (channel payloads, mappings, IRQs, variables, event carriers, Φ from each complete foreign module via `ty/foreign.rs` — unlowerable foreign signatures are absent). One closed function (rustc `collect`, CompCert `build_composite_env`); declaration facts that need no types are `pass/resolve.rs`'s; a predicate over the built context returns when a premise needs Σ/Γ. Carried in `main`'s `Front`; consumed by `emit/c.rs` (statics, binders, event parameters) and, later, the judgement pass over bodies |
| `pass/typecheck.rs` | Information-flow: no High→Low leaks via mappings (reads the `SymbolTable`) |
| `pass/welltyped.rs` | WF2 acyclicity check on the channel dependency graph; the process-body conditions the Ccfg lowering relies on, from Lean4CoreFi's `WellFormed.lean` — `check_tail_rec` (a process being lowered is referenced only in tail position) and `check_default_recv_free` (no receive heads a branch under a `default`), and from `Microkit.lean` `check_recv_headed` (the `microkit.notified` process is receive-headed, so a handler always waits for a message); all run in `front_end` after `resolve` |
| `codegen.rs` | AST → `microkit_tool::SystemDescription` (drives `--emit=img`); also owns channel/IRQ id allocation (`allocate_channel_and_irq_ids`, `ChannelIdAllocator`), shared with `emit/sdf.rs` |
| `filib/` | fic's runtime — the code linked into a PD beside what fic generates. `#![no_std]`, a panic handler only on `target_os = "none"`, so it builds as a host `rlib` (workspace, clippy) and as the bare-metal `staticlib` `compile.rs` links. `microkit_ffi.rs`: Microkit's scalar debug calls as Pancake FFIs, `ffimicrokit_dbg_{putc,put8,put32,puts}`, argument in `alen` (`puts`: up to eight characters packed into the word, low byte first — Pancake has no string literals) — the names `foreign::pnk::MICROKIT_FFI` declares to the verifier, held equal by a test; `ffimicrokit_` is reserved, and channel operations are absent on purpose (an event performed from Pancake is invisible to the model). Its sources are embedded in `fic` (`compile::FILIB_SOURCES`) |
| `compile.rs` | C file compilation + Microkit image generation. Per distinct Pancake import set, `compile_pancake` concatenates it (one Pancake object per ELF — `cml_*` symbols are global; PDs importing the same set share one object, named after its sources' stems, `build/pingpong.pnk.o`), preprocesses with `$GCC`, compiles with `$CAKE_ML --pancake --target=arm8 --main_return=true` (rev ≥ 3440: older revisions clobber callee-saved x19–x24/x29 on export entry; pancake2viper meanwhile needs 2960, as `PANCAKE2VIPER_CAKE`, and `fire verify` fails unless every export reaches its Viper program; `nix develop` sets both, from `nix/`) and links `build/<pd>.pnk.o`; `paired_driver_sources` pairs `x.h`→`x.c` and `x.pnk`→`x.c` (shims for FFIs beyond `filib`'s); `compile_filib` builds `filib` once per image as an `aarch64-unknown-none` staticlib with `$RUSTC` and links it after each Pancake object |
| `emit/c.rs` | `SymbolTable` + `ConstEnv` + `TypingContext` → C per PD (`--emit=c`, and the default image build): each PD's `fir::Orchestration` (`flatten_pd`) as one threaded state machine — `fic_run` is a `for (;;) switch` over the locations of both graphs, non-blocking edges as guard chains, receive/IRQ-await locations are *resume points* parked in `fic_loc` and dispatched in `notified()`, an exit re-arms the `notified` head (Lean's handler loop); `init()` runs the init graph. Types from the typing context (Γ, Σ(c), event signatures). A `.pnk` import (#390) is called directly: prototypes for the called exports from Φ (`foreign/pnk/calls.rs`'s `collect_calls`), a static Pancake heap+stack handed to `cml_main()` at the top of `init()`, and non-returning `cml_exit`/`cml_err`; rejected on the image path: an export with >4 params (a CakeML limit) or named after a Microkit entry point. Interim and never trusted: the trace oracle and the worked reference for the LLVM backend's resume-point rule |
| `emit/sdf.rs` | SDF IR types + `lower()` (AST → SDF IR, used by `--emit=sdf`) |
| `emit/xml.rs` | SDF IR → XML output (`--emit=sdf`) |
| `emit/dot.rs` | Graphviz DOT graph generation (`--emit=dot`) |
| `uppaal/` | UPPAAL XTA model emit (`--emit=xta`, from `SymbolTable` + `ConstEnv` + the Pancake `ContractTable`: one declared function per `.pnk` export — `requires` clauses as `assert`s, the deterministic `ensures` as the `return` — called uniformly from every position: `x = io.f(a)` → `x = io_f(a);`, a guard `[io.p(a)]` → `(io_p(a)) != (0)`, a statement call → a real call behind a traceability comment; C calls stay opaque. `requires` is never a guard — that would desynchronise the XTA from the `Ccfg` it mirrors; an `assert` leaves enabledness untouched and only aborts `verifyta` on a genuinely reachable violation); `fire verify` runs `verifyta` on the result. `lower.rs` prints each PD's `fir::Orchestration` (`flatten_pd`) as one template — Lean4CoreFi's handler loop (`handler`): `init` once with committed locations, then `notified` whose exit rejoins its head; interleaving between PDs is UPPAAL's parallel composition. The compilation backend never composes. Interrupts as env-sourced async channels and buffered channels are follow-ups. `contract.rs` is the contract side: `Contracts` renders a PD's event bodies, guards and updates — the one place a foreign call becomes XTA (`declared_call`) — and `pancake_function` turns a `.pnk` export's contract into the `FnDecl` the template declares; `testing.rs` holds the test fixtures and the verifyta loader |
| `uppaal/xta/` | The UPPAAL model in XTA, the language UPPAAL reads (UTAP is its parser), a syntax-level mirror (verifyta resolves names and types), what `lower.rs` builds from each PD's Ccfg and `xml.rs` prints; split as UTAP splits its own headers and as `ast/` is, one file per node family, flat re-exports from `mod.rs`. `nta.rs` is the network (`Nta` → `Template` with `params` → `Location` with `invariant`/`kind`, `Transition`; the labels `Select`, `Sync`; `System` with priority groups, `system a, b < c;`); `types.rs`, `expr.rs` (assignment and `++`/`--` are expressions, as in UTAP; a `Comma` list is an update label), `stmt.rs` and `decl.rs` are the declaration language — one type per UTAP start symbol the XML reader uses, with UTAP's own parser (`UPPAALModelChecker/utap`, `src/parser.y`) as ground truth, never the manual. One enum per *scope*, because UTAP has three declaration grammars and the local ones are strictly poorer: `GlobalDecl` (`Declarations`, :494), `ProcLocalDecl` (`ProcLocalDeclList`, :786 — variables, typedefs, functions, nothing else) and `BlockLocalDecl` (`BlockLocalDeclList`, :1008 — no nested functions); `Display` prints UTAP surface syntax as its `PrettyPrinter.cpp` does. Two traps the types close: `TypePrefix` is one slot, not a set (`urgent broadcast` is its own production, `const urgent` does not parse), and array dimensions hang off the *declarator*, not the type (`int a[4], b;`). Left out: `ProcDecl` and the LSC forms (fic emits XML, where a template is a `<template>` element), queries, clock rates, the probabilistic forms, and `**`, which verifyta cannot build |
| `fir/` | Fir, the IR between the AST and the backends. `fir/ccfg.rs`: the communicating control-flow graph of one entry point, `Ccfg { init, exits, edges }` with `Edge { src, guard, evt, target }` — the object Lean4CoreFi's `Ccfg.lean` formalises (anonymous numbered locations, at most one event per edge, event-less guarded edges to exits, one invocation per graph); `Orchestration` = one PD's `init` and `notified` graphs. `fir/flatten.rs`: the `Process → Ccfg` flattening (Lean4CoreFi's `Proc.lower`/`toCcfg`) on fic's AST, one edge per event, head `0`, exit `1`; a first reference to a helper lowers its body in place (μ), a reference while it is being lowered is a back-edge (X), a reference to the entry process ends the invocation; assumes `pass/welltyped.rs`'s tail-reference and default-head checks |

Key libraries: **winnow 0.7** (parsing), **annotate-snippets 0.12** (error rendering), **anyhow** (CLI errors only), **microkit-tool** (git dep — `SystemDescription`, image generation)
