# Fiducia Compiler (fic)

**Fiducia** is an orchestration language for building embedded systems on
the [seL4](https://sel4.systems/) kernel. It aims to guarantee systems that
are deadlock-free, deterministic and secure by design.

The compiler, `fic`, autoformalises a system written in Fiducia into a state
machine for model checking. With autoformalisation, the formal model and the
implementation evolve together, towards the goal of continuous verification.

The language and the compiler were developed together with a formalisation
in Lean 4, the [fidus](https://github.com/fiducia-lang/fidus) project. The
implementation is checked against the formalisation informally: no proof
connects the two yet.

Refer to our website, [fiducia-lang.github.io](https://fiducia-lang.github.io/),
for more details, such as walk-throughs of examples and the manual.

![What fic implements today](manual/src/architecture.png)

## Quick Start

Install the pre-built binaries from the
[releases page](https://fiducia-lang.github.io/releases/), following the
manual's [installation page](https://fiducia-lang.github.io/docs/manual/installation.html).
Then build a demo, and run or verify it:

```bash
# Build the image and the UPPAAL model of the data-diode demo
fire build demo/datadiode/

# Build and run it in QEMU
fire run demo/datadiode/

# Check the model `fire build` wrote, with verifyta
fire verify demo/datadiode/
```

[CHEATSHEET.md](CHEATSHEET.md) is the full command reference: every `fire`
subcommand, the `fire.toml` keys and each `fic --emit` output.

## Demos

Each demo under [demo/](demo/) has its own README with the walkthrough.

| Demo | What it shows |
|---|---|
| [`pingpong/`](demo/pingpong/) | Two PDs bounce a bounded notification; the C code carries ACSL contracts, and `fire verify` proves the rally only stops once it has finished |
| [`pingpongpan/`](demo/pingpongpan/) | The same rally with the device code in Pancake, carrying Viper contracts |
| [`datadiode/`](demo/datadiode/) | Information-flow types: one-way data flow, proved by the type checker |
| [`copier-pancake/`](demo/copier-pancake/) | sDDF's copier cut down, its queues Fiducia rings worked by four Pancake functions that `pancake2viper` proves against contracts `fic` writes; the model interleaves their loads and stores |
| [`ring/`](demo/ring/) | A buffered channel: one PD sends five values, the other receives them all from one wake-up |
| [`timer/`](demo/timer/) | A device driver: Microkit's `example/timer` on QEMU's Arm generic timer |
| [`ethernet/`](demo/ethernet/) | Four PDs: Microkit's `example/ethernet` on QEMU, with synchronous and buffered channels |
| [`echo-server/`](demo/echo-server/) | Under construction: sDDF's echo server |

## References

- [Fiducia Language Reference](https://fiducia-lang.github.io/docs/lang-spec):
  `.fis` system files, `.fi` program files and the expression grammar. Its
  source is the mdBook under [book/](book/).
- [User manual](https://fiducia-lang.github.io/docs/manual/): installing,
  configuring, building, running and verifying projects. Its source is the
  mdBook under [manual/](manual/).
- [API documentation](https://fiducia-lang.github.io/docs/api/fic/): the
  compiler's rustdoc, built from `main`. Each module's opening block says why
  it is shaped as it is.
- [*CoreFi: A Core Calculus for Embedded Systems with Bounded Shared-Memory
  Channels*](https://arxiv.org/abs/2611.40661), the paper on the core
  calculus.
- *Fiducia: The Program Is the Model*, the paper on the compiler. In preparation.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) covers the development setup, the tests
and the pull-request workflow. Each compiler module's opening `//!` block
says why it is shaped as it is.

## Licence

Fiducia is released under the [Apache License 2.0](LICENSE.md), as the
[fidus](https://github.com/fiducia-lang/fidus) project is. Release notes are
on the [GitHub Releases](https://github.com/fiducia-lang/fic/releases) page.

A file that carries its own `SPDX-License-Identifier` header keeps that
licence: `flake.nix`, and the models under `demo/echo-server/` that derive
from other projects.
