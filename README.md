# Fiducia Compiler (fic)

**Fiducia** is a language for building embedded applications on
[seL4 Microkit](https://github.com/seL4/microkit) systems, secure and
deadlock-free by construction. It closes the trust gap between the formally
verified seL4 kernel and the applications built on top, and catches at
compile time whole classes of bugs that are invisible at run time.

- **Process-oriented programming.** A project describes a system of
  *protection domains* (PDs) connected by *channels*. Each PD is a CSP-style
  process that orchestrates channel communication and computation events,
  with guarded choice, and calls into C or Pancake.
- **Secure by design.** A two-level security type system (Low/High)
  statically enforces that sensitive data never leaks to a lower-security
  domain. No run-time checks are needed.
- **Deadlock-free by design.** Every well-formed system, with acyclic
  communication dependencies and guarded choices that partition the state
  space, is deadlock-free and deterministic.
- **Design by contract.** Computation stays in C or Pancake. Its ACSL or
  Viper contracts are proved with Frama-C or Viper, and each contract
  becomes the event's specification in the system model.
- **Continuous verification.** Every build is also a verification run: `fic`
  derives a UPPAAL model of the whole system from the program itself, so the
  model never drifts from the code that ships.

This repository holds the toolchain, written in Rust:

- `fic`, the compiler: it checks a project (name resolution, typing,
  information flow, well-formedness) and emits the image, the generated C
  or the UPPAAL model.
- `fire`, the project runner: `fire build`, `fire run` and `fire verify`,
  driven by a `fire.toml` manifest.
- `fic-lsp`, the language server behind the VS Code extension.

The language and the compiler were developed together with a
formalisation in Lean 4, described in the
[CoreFi paper](https://arxiv.org/abs/2611.40661). The implementation is checked against the
formalisation informally: no proof connects the two yet.

The project's website, [fiducia-lang.github.io](https://fiducia-lang.github.io/),
has a walk-through of an example and the releases.

![What fic implements today](manual/src/architecture.png)

## Installation

Pre-built binaries for Linux (x86-64) and macOS (Apple Silicon) are on the
[releases page](https://fiducia-lang.github.io/releases/). The
[installation page](https://fiducia-lang.github.io/docs/manual/installation.html)
of the user manual has the steps, the editor extension, building from
source, and the tools a project needs to build an image and to verify.

## Usage

```bash
# Build the image and the UPPAAL model of the data-diode demo
fire build demo/datadiode/

# Build and run it in QEMU
fire run demo/datadiode/

# Check the model `fire build` wrote, with verifyta
fire verify demo/datadiode/

# Front-end check only, no output (the `cargo check` of Fiducia)
fic demo/datadiode/ --check
```

[CHEATSHEET.md](CHEATSHEET.md) is the full command reference: every `fire`
subcommand, the `fire.toml` keys and each `fic --emit` output.

## Demos

Each demo under [demo/](demo/) has its own README with the walkthrough.

| Demo | What it shows |
|---|---|
| [`datadiode/`](demo/datadiode/) | Information-flow types: one-way data flow, proved by the type checker |
| [`pingpong/`](demo/pingpong/) | Two PDs bounce a bounded notification; the C code carries ACSL contracts, and `fire verify` proves the rally deadlock-free |
| [`pingpongpan/`](demo/pingpongpan/) | The same rally with the device code in Pancake, carrying Viper contracts |
| [`ring/`](demo/ring/) | A buffered channel: one PD sends five values, the other receives them all from one wake-up |
| [`timer/`](demo/timer/) | A device driver: Microkit's `example/timer` on QEMU's Arm generic timer |
| [`ethernet/`](demo/ethernet/) | Four PDs: Microkit's `example/ethernet` on QEMU, with synchronous and buffered channels |

## References

- [Fiducia Language Reference](https://fiducia-lang.github.io/docs/lang-spec):
  `.fis` system files, `.fi` program files and the expression grammar. Its
  source is the mdBook under [book/](book/).
- [User manual](https://fiducia-lang.github.io/docs/manual/): installing,
  configuring, building, running and verifying projects. Its source is the
  mdBook under [manual/](manual/).
- [*CoreFi: A Core Calculus for Embedded Systems with Bounded Shared-Memory
  Channels*](https://arxiv.org/abs/2611.40661), the paper on the core
  calculus.
- *Fiducia: The Program Is the Model*. arXiv link to follow.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) covers the development setup, the tests
and the pull-request workflow; the manual's
[glossary](https://fiducia-lang.github.io/docs/manual/glossary.html) has
the project's vocabulary. Each compiler
module's opening `//!` block says why it is shaped as it is.

## Licence

Fiducia is released under the [MIT licence](LICENSE.md). Release notes are
on the [GitHub Releases](https://github.com/fiducia-lang/fic/releases) page.
