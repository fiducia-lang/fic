# Fiducia — Developer Documentation

This directory is the index for all design and reference material related to the Fiducia language and compiler.

---

## Language foundations

Fiducia is a two-layer language.

**Core syntax and semantics** are defined in the CoreFi paper ([corefi.pdf](corefi.pdf)). CoreFi is the communication-flow sublanguage: it models which channel events occur and in what order, leaving data-flow concerns to the implementation language (C, Rust, Pancake). A branch or operation belongs in CoreFi if and only if its outcome affects *which channel events occur, or in what order*.

**Security type system** is developed in the Fiducia POPL paper (in progress). It layers an information-flow type system on top of CoreFi, tracking High/Low security labels across channel sends to rule out covert-channel leaks. Together, CoreFi plus the type system constitute the complete Fiducia language.

### CoreFi design notes

A branch or operation belongs in CoreFi if and only if its outcome affects *which channel events occur, or in what order*. If it only affects what data is written to memory — but the channel topology is identical regardless — it belongs in the implementation language.

| Belongs in CoreFi | Belongs in C/Rust/Pancake |
|---|---|
| Conditional channel send (`[guard] c!pkt`) | Packet content construction |
| Choice between reply paths that use different channels | ARP vs ping dispatch (same channel fires either way) |
| Guard on whether a receive loop continues | Buffer index bookkeeping |
| IRQ re-arm sequencing | DMA descriptor management |

This is design guidance, not a parser constraint. Exposing a C-internal step in CoreFi is sometimes useful — for instance, `reset_buffer` is a pure buffer operation but is kept in CoreFi because it governs what the NIC sees in the packet buffer next, giving it indirect communication relevance.

---

## Language reference

The user-facing language reference is maintained as an mdBook under [../book/](../book/) and published at [fiducia-lang.github.io/docs/](https://fiducia-lang.github.io/docs/). It covers surface syntax, declarations, channels, processes, mappings, and the information-flow type rules as they are implemented in the compiler.

---

## Compilation pipeline

### Stages

<table><tr><td>

```
[syntax]
    │
  [AST]
    │
[Validation]
    │
[TypeChecking]
    │
    ├──────────────┐
    ▼              ▼
[Verification]  [Runtime]
```

</td><td>

![Fiducia architecture POC](fiducia_arc_poc.png)

</td></tr></table>

| Tag | Stage | Key files |
|---|---|---|
| `[syntax]` | Surface syntax — lexer, parser, grammar | `src/parser/lexer.rs`, `src/parser/*.rs` |
| `[AST]` | Abstract syntax tree — node types | `src/ast/*.rs` |
| `[Validation]` | Name resolution, vaddr layout (alignment/overlap), WF2 acyclicity | `src/pass/resolve.rs`, `src/pass/materialize.rs`, `src/pass/welltyped.rs` |
| `[TypeChecking]` | Information-flow typing — no High→Low leaks | `src/pass/typecheck.rs` |
| `[Verification]` | Model checking backend — UPPAAL TA emit + `fire verify` | `src/uppaal/{ir,lower,xml}.rs` |
| `[Runtime]` | Execution backend — seL4 Microkit codegen, C/SDF/DOT emit | `src/codegen.rs`, `src/emit/{c,sdf,xml,dot}.rs`, `src/compile.rs` |

See `CLAUDE.md`'s "Compiler Architecture" table for the full, actively-maintained file-by-file breakdown — this table only sketches which stage each tag maps to.

### Emit targets

Invoked with `fic <input> --emit=<target>` (or `cargo run -- <input> --emit=<target>` from the repo).

| Target | Output | Purpose |
|---|---|---|
| _(none)_ | bootable image | Default mode: runs the full pipeline (parse → resolve → materialize → typecheck → WF2 → codegen) and compiles/links a bootable Microkit image. Requires `MICROKIT_SDK`, `GCC`/`LD`, `--board`, and `--build-profile`. |
| `--check` | _(no file)_ | Front-end only — parse → resolve → materialize → typecheck → WF2, no codegen/image. Used to check a project for errors without building anything. |
| `rawast` | JSON | Dumps the parsed AST before name resolution. Useful for debugging the parser. |
| `ast` | JSON | Dumps the AST after name resolution and vaddr materialization. Useful for debugging resolution/layout. |
| `c` | C sources | Emits the generated per-PD C state machines (plus `<project>_types.h`/`<pd>_types.h`) without building an image. |
| `sdf` | XML | Lowers to the seL4 Microkit System Description Format. Primary deployment artifact besides the image itself. |
| `dot` | Graphviz DOT | Emits a channel/PD topology graph. |
| `xta` | XML | Emits a UPPAAL timed-automata model (`[Verification]` branch); pair with a hand-written `.q` query and `fire verify` to run `verifyta`. |

### Notes

- `[syntax]` through `[TypeChecking]` are shared by both branches — issues here affect all backends
- `[Verification]` and `[Runtime]` tags are intentionally coarse for now; subdivide when each backend accumulates enough issues to warrant it
- Every GitHub issue should carry the tag of the pass it primarily affects (e.g. `[syntax]`, `[Runtime]`)
