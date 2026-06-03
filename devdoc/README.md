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
[VIR-LLTS]      [EIR]
    │              │
[VIR-ALTS]    [Runtime]
    │
[Verification]
```

</td><td>

![Fiducia architecture POC](fiducia_arc_poc.png)

</td></tr></table>

| Tag | Stage | Key files |
|---|---|---|
| `[syntax]` | Surface syntax — lexer, parser, grammar | `parser/lexer.rs`, `parser/*.rs` |
| `[AST]` | Abstract syntax tree — node types, allocators | `parser/ast.rs`, `parser/allocator.rs` |
| `[Validation]` | Cross-ref checks, vaddr alignment/overlap, auto-allocation | `validate.rs` |
| `[TypeChecking]` | Information-flow typing — no High→Low leaks | `typecheck.rs` |
| `[VIR-LLTS]` | Low-level timed system IR | _(planned)_ |
| `[VIR-ALTS]` | Abstract-level timed system IR | _(planned)_ |
| `[Verification]` | Model checking backend — UPPAAL TA emit | _(planned)_ |
| `[EIR]` | Execution IR — intermediate language for execution binary generation (cf. VIR for verification) | _(planned)_ |
| `[Runtime]` | Execution backend — seL4 binary emit, `Primitive.Channel` semantics | `lower.rs`, `xml.rs` |

### Emit targets

Invoked with `cargo run -- <input> --emit=<target>`.

| Target | Output | Purpose |
|---|---|---|
| _(none)_ | validates only | Runs parse → validate → typecheck; no file written. Used to check a project for errors. |
| `rawast` | JSON | Dumps the parsed AST before validation. Useful for debugging the parser. |
| `ast` | JSON | Dumps the AST after validation and typechecking. Useful for debugging the validator and type checker. |
| `ir` | SDF XML | Lowers the validated AST to the seL4 Microkit System Description Format. Primary output for deployment. |
| `dot` | Graphviz DOT | Emits a channel/PD topology graph. Used for visualisation and as the simulator target in the POC. |
| `img` | bootable image | Compiles C stubs, links against the seL4 Microkit SDK, and produces a runnable image. Requires `MICROKIT_SDK`, `--board`, and `--build-profile`. |

Planned targets:

| Target | Purpose |
|---|---|
| `uppaal` | Emit UPPAAL timed automata XML for model checking (`[Verification]` branch) |

### Notes

- `[syntax]` through `[TypeChecking]` are shared by both branches — issues here affect all backends
- `[EIR]` is runtime-branch only — sits between `[TypeChecking]` and `[Runtime]`
- `[Verification]` and `[Runtime]` tags are intentionally coarse for now; subdivide when each backend accumulates enough issues to warrant it
- Simulator reuses `--emit=dot` in the POC and sits under `[Runtime]`
- Every GitHub issue should carry the tag of the pass it primarily affects (e.g. `[syntax]`, `[Runtime]`)
- `Primitive.Channel` runtime semantics: see issue #152
