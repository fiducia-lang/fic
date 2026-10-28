# Fiducia — Developer Documentation

Design and reference material for the Fiducia language and its compiler, `fic`. Fiducia is a two-layer language: CoreFi, the communication-flow core, says which channel events occur and in what order; the implementation language (C, Rust, Pancake) holds the data flow. An information-flow type system over CoreFi rules out High→Low leaks through channels.

## In this directory

| File | What it is |
|---|---|
| [corefi.pdf](corefi.pdf) | The CoreFi paper: the core calculus, its syntax and semantics |
| [fiducia.pdf](fiducia.pdf) | *Fiducia: Formalisation* (January 2026): the language and its type system as first formalised |
| [fiducia_arc_current.png](fiducia_arc_current.png) | What `fic` implements today: the inputs, the passes, and the verification and image outputs |
| [glossary.md](glossary.md) | The design vocabulary used in issues, PRs, the tech report and the source |

![What fic implements today](fiducia_arc_current.png)

## Elsewhere

- The user-facing language reference is the mdBook under [../book/](../book/), published at [fiducia-lang.github.io/docs/](https://fiducia-lang.github.io/docs/).
- The compiler's design is in each module's opening `//!` block in [../src/](../src/); [../CLAUDE.md](../CLAUDE.md) maps the files.
- Building, testing and contributing: [../CONTRIBUTING.md](../CONTRIBUTING.md); commands: [../CHEATSHEET.md](../CHEATSHEET.md).
