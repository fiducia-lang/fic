# Demo: Ping-pong in C, with ACSL contracts

Two protection domains bounce a notification back and forth five times, then
stop. It is the smallest end-to-end exercise of the whole toolchain: the C
backend, the separate-driver import model, the UPPAAL model, and — since the
contracts landed — the C verifier.

The computation lives in C and carries **ACSL** contracts, the specification
language Frama-C checks. `fic` reads them through Frama-C (the `fic-acsl`
plugin hands over the typed contract) and declares one UPPAAL function per
contracted C function, so the model computes what the code computes rather
than duplicating it in Fiducia. `fire verify` proves those contracts with
Frama-C *before* checking the model that assumes them.

Its twin [`demo/pingpongpan`](../pingpongpan/) is the same system with the
computation in Pancake and its contracts in Viper — same idea, different
language and verifier.

## Files

| File | Role |
|---|---|
| `pingpong.fis` | System: the two PDs, the channel, and `const ROUNDS` |
| `ping.fi` | The serving side: counts with `io.tally`, serves while `io.keep_playing` holds |
| `pong.fi` | The returning side: logs and returns every ball |
| `rounds.c` | The computation, with its ACSL contracts on the definitions |
| `pingpong.h` / `pingpong.c` | Console output through Microkit: no contract, opaque in the model |
| `pingpong.q` | The queries `verifyta` checks |

### Why the C is split in two

`rounds.c` includes only `<stdint.h>` and the generated data-layer header,
so Frama-C can parse it and prove the bodies against their contracts;
`pingpong.c` talks to Microkit, whose headers Frama-C cannot preprocess for
a bare-metal target. `fire verify` sends only the files that carry an
annotation, so the code you want checked is kept free of the platform.

### Where the round bound lives

`const ROUNDS` is declared once, in `pingpong.fis`, and reaches the C
through the generated `pingpong_types.h`, as it reaches the Pancake twin
through `pingpongpan_types.pnk`:

```c
#include "pingpong_types.h"

/*@ requires 0 <= r;
  @ ensures \result == (r < ROUNDS ? 1 : 0);
  @ assigns \nothing;
  @*/
int64_t keep_playing(int64_t r) { return r < ROUNDS; }
```

`fic` writes that header to `build/gen/` before it reads the contracts, and
both Frama-C runs (`fic`'s read, `fire verify`'s proof) put `build/gen/` on
the include path. Frama-C expands macros inside ACSL, so under Frama-C the
header declares each constant as a named `static const`
(`static const int64_t ROUNDS = 5;`) rather than a `#define`; the contract
then reaches the model as `ROUNDS`, not `5`. The compiler still sees the
`#define`. So there is no second copy of `5` to drift.

## What reaches the model

| ACSL | Declared function | Fiducia use site | Call becomes |
|---|---|---|---|
| `requires 0 <= r && r < ROUNDS;`<br>`ensures \result == r + 1` | `int io_tally(int r) { assert(...); return (r) + (1); }` | `evt tally: rounds = io.tally(rounds);` | `rounds = io_tally(rounds);` |
| `requires 0 <= r;`<br>`ensures \result == (r < ROUNDS ? 1 : 0)` | `int io_keep_playing(int r) { ... }` | `[io.keep_playing(rounds)]` | `(io_keep_playing(rounds)) != (0)` |
| *(none)* | — | `evt say_ping: log.say_ping();` | `// log.say_ping();` |

The two contracted functions are the Pancake twin's, clause for clause, and
the model declares them identically; only the console calls differ (opaque
here, empty declared functions there).

A `requires` clause becomes an `assert` inside the declared function,
never a guard: turning a precondition into a guard would change which edges
are enabled and desynchronise the model from the `Ccfg` it mirrors. So
`tally`'s precondition is checked from both sides: Frama-C proves the body
free of overflow under it, and `verifyta` aborts if any reachable call in
the model ever violates it.

`assigns \nothing;` is what makes `keep_playing` usable in a guard. A
function with no `assigns` clause is treated as impure, because ACSL's own
default permits everything.

## Running it

```sh
fire verify demo/pingpong/   # Frama-C proves the ACSL, then verifyta checks the model
fire build   demo/pingpong/  # → build/pingpong.img
fire run     demo/pingpong/  # boots the image under QEMU
```

`fire verify` prints:

```text
  ✓ Read 2 C contract(s)
  ✓ Running frama-c: …/frama-c

  ACSL: rounds.c                                           PASS
  ✓ Running verifyta: …/verifyta

  Q1  A[] (deadlock imply ping.rounds == ROUNDS)           PASS
  Q2  E<> ping.rounds == ROUNDS                            PASS
  Q3  A[] ping.rounds <= ROUNDS                            PASS
  Q4  E<> pong.L3                                          PASS
  Q5  A<> ping.rounds == ROUNDS                            FAIL
```

Q5 fails on purpose, as in the Pancake twin: the UPPAAL channel translation
does not yet force a pending message to be delivered, so `verifyta` finds a
path with the ball in flight. It should pass once #355 lands.

and `fire run` prints `ping` / `pong` five times before both handlers park.

### Requirements

Frama-C and the `fic-acsl` plugin are needed only by the contract path.
Without them `fic` warns, the calls stay opaque in the model, and the build
and the image are unaffected — you lose precision, not the demo. Install
Frama-C (`opam install frama-c`), then the plugin
(`cd fic-acsl && dune build @install && dune install`, see
[`fic-acsl/`](../../fic-acsl/)); `fire` finds `frama-c` through
`[[verify.code_verifier]] path`, `$FRAMAC`, or `PATH`.

The demo's `[[verify.code_verifier]]` entry passes `-wp-rte -wp-prover qed`.
`-wp-rte` adds the runtime-error goals, so the proof covers the body — `r + 1`
cannot overflow under `tally`'s `requires` — and not only the contract.
These goals are discharged by WP's built-in simplifier, so no external
prover (Alt-Ergo) has to be installed.

`ping <-> pong` is a 2-cycle in the channel graph, which WF2 rejects; the
bounce is bounded by `ROUNDS`, so `fire.toml` sets `allow_wf2_cycles = true`
and deadlock-freedom is checked on the model instead.
