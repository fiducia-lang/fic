# Fiducia Compiler (fic)

**Fiducia** is an orchestration language for building embedded systems on
the [seL4](https://sel4.systems/) kernel. It aims to guarantee systems that
are deadlock-free, deterministic and secure by design.

The compiler, `fic`, autoformalises a system written in Fiducia into a state
machine for model checking. With autoformalisation, the formal model and the
implementation evolve together, towards the goal of continuous verification.

The language and the compiler were developed together with a formalisation
in Lean 4, the [fidus](https://github.com/fiducia-lang/fidus) project,
described in the [CoreFi paper](https://arxiv.org/abs/2611.40661).
The implementation is checked against the formalisation informally: no proof
connects the two yet.

This repository holds the toolchain: `fic`, the project runner `fire`, and
the language server `fic-lsp`. The project's website,
[fiducia-lang.github.io](https://fiducia-lang.github.io/), has the details
and a walk-through of an example.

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
