# Fiducia Compilation Pipeline

## Pipeline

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

## Stage descriptions

| Tag | Stage | Key files |
|---|---|---|
| `[syntax]` | Surface syntax — lexer, parser, grammar | `parser/lexer.rs`, `parser/*.rs` |
| `[AST]` | Abstract syntax tree — node types, allocators | `parser/ast.rs`, `parser/allocator.rs` |
| `[Validation]` | Cross-ref checks, vaddr alignment/overlap, auto-allocation | `validate.rs` |
| `[TypeChecking]` | Information-flow typing — no High→Low leaks | `typecheck.rs` |
| `[VIR-LLTS]` | Low-level timed system IR | _(planned)_ |
| `[VIR-ALTS]` | Abstract-level timed system IR | _(planned)_ |
| `[Verification]` | Model checking backend — UPPAAL TA emit | _(planned)_ |
| `[EIR]` | Elaboration IR — variable binding, channel payload resolution, lifetime scoping | _(planned)_ |
| `[Runtime]` | Execution backend — seL4 binary emit, `Primitive.Channel` semantics | `lower.rs`, `xml.rs` |

## Emit targets

Invoked with `cargo run -- <input> --emit=<target>`.

| Target | Output | Purpose |
|---|---|---|
| _(none)_ | validates only | Runs parse → validate → typecheck; no file written. Used to check a project for errors. |
| `rawast` | JSON | Dumps the parsed AST before validation. Useful for debugging the parser. |
| `ast` | JSON | Dumps the AST after validation and typechecking. Useful for debugging the validator and type checker. |
| `ir` | SDF XML | Lowers the validated AST to the seL4 Microkit System Description Format. Primary output for deployment. |
| `dot` | Graphviz DOT | Emits a channel/PD topology graph. Used for visualisation and as the simulator target in the POC. |
| `img` | bootable image | Compiles C stubs, links against the seL4 Microkit SDK, and produces a runnable image. Requires `MICROKIT_SDK`, `--board`, and `--build-profile`. |

Planned targets (not yet implemented):

| Target | Purpose |
|---|---|
| `uppaal` | Emit UPPAAL timed automata XML for model checking (`[Verification]` branch) |

## Notes

- `[syntax]` through `[TypeChecking]` are shared by both branches — issues here affect all backends
- `[EIR]` is runtime-branch only — sits between `[TypeChecking]` and `[Runtime]`
- `[Verification]` and `[Runtime]` tags are intentionally coarse for now; subdivide when each backend accumulates enough issues to warrant it
- Simulator reuses `--emit=dot` in the POC and sits under `[Runtime]`
- Every GitHub issue should carry the tag of the pass it primarily affects (e.g. `[syntax]`, `[Runtime]`)
- `Primitive.Channel` runtime semantics: see issue #152
