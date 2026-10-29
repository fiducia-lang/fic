# Introduction

This is the reference for **Fiducia**, the source language consumed by the
[`fic`](https://github.com/fiducia-lang/fic) compiler. A Fiducia source tree
describes a [`seL4 Microkit`](https://github.com/seL4/microkit) system: its
memory regions, protection domains, channels, the per-PD program logic, and
the communication / computation events those programs orchestrate.

The reference is organised after the [Rust Reference]: each chapter pairs a
formal grammar production with the prose semantics that surround it, then
expands per syntactic feature with focused subsections and short examples.
Where the surface syntax is still in flight, the chapter calls out the
incomplete forms with a 🚧 marker so the reference stays honest about what
the parser actually accepts today.

[Rust Reference]: https://doc.rust-lang.org/reference/

## Source surfaces

A Fiducia project is two parallel surfaces that the compiler reads together:

- **System description (`.fis`)** — the static topology: the data layer
  (`struct` and `const` items), memory regions, protection domains,
  channels, the system composition. One per project; it is the project.
- **Program implementations (`.fi`)** — per-PD logic: imports of external
  C / Pancake files, memory mappings, program variable declarations,
  `evt` declarations, and `proc` definitions. One per protection domain.

The two are linked by name. Each protection domain `p` declared in the
`.fis` is implemented by `p.fi` beside it: a PD without that file is an
error at its declaration, and so is a PD declared twice; a `.fi` that no
PD names is a warning and is never read. Within a program, a `Mapping`
refers to a `MemoryRegion` declared in the `.fis`; a channel reference in a
process expression resolves against the `.fis` channel declarations; a
computation event referenced by name from a process is declared in the
same `.fi` with `evt`.

## Scope of this revision

The chapters so far cover the `.fis` items, the `.fi` items and the
expression language:

- [**System items**](system/data-layer.md) — the data layer, memory
  regions, protection domains and channels declared in the `.fis`.
- [**Imports and Mappings**](items/imports-and-mappings.md), [**Boot
  Initialisation**](items/init-process.md) and [**Variable
  Declarations**](items/variable-declarations.md) — what a `.fi` brings in
  and declares before its events and processes.

- [**Event Declarations**](items/event-blocks.md) — `evt` declarations
  for computation events, plus the inline channel and IRQ events used
  on the left of a process prefix.
- [**Process Definitions**](items/process-blocks.md) — `proc` definitions
  for CSP-style processes composed from events, guards, choices, and
  sequential composition.
- [**Expressions**](expressions.md) — the expression language available to
  carriers, guards, and send payloads.

The lexical structure, the types and the project layout have their own
chapters ([Lexical Structure](lexical-structure.md), [Types](types.md),
[Project Layout](system/project-layout.md)), as do [debug
output](items/debug-output.md) and the platform [entry
points](semantics/entry-points.md). Not yet covered here:
foreign-function contracts and the well-formedness and information-flow
checks beyond what the items above state. Until those chapters land, the
inline `///` doc comments in `src/parser/` and `src/tast/` are the
reference for them.

## Conventions

- Production blocks use the BNF dialect documented in [Notation](notation.md)
  — the same conventions as the Rust Reference.
- Examples render in `text` blocks; Fiducia is not Rust, and `text` keeps
  mdBook's syntax-highlight neutral.
- Keywords and identifiers are written with backticks in prose (`Event`,
  `eth.send_frame`) and as bare tokens inside grammar productions.
- An em-dash (—) separates parenthetical asides, matching the existing
  module-doc style.
- Cross-references to the parser source use repository-relative paths
  (`src/parser/event.rs`); cross-references to other chapters use plain
  Markdown links (e.g. [Event Declarations](items/event-blocks.md)).
