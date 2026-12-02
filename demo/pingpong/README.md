# Demo: Ping-pong in C, with ACSL contracts

Two protection domains bounce a notification back and forth five times, then
stop. It is the smallest end-to-end exercise of the whole toolchain: the C
backend, a contracted C import, debug output, the UPPAAL model, and the C
verifier.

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
| `ping.fi` | The serving side: prints and counts each round with `io.tally`, serves while `io.keep_playing` holds |
| `pong.fi` | The returning side: returns every ball |
| `pingpong.c` | The computation, with its ACSL contracts on the definitions |
| `spec/pingpong.q` | The queries `verifyta` checks |

### Debug output

`ping` prints each round with `dbg`, inside the event that counts it:

```text
evt tally: {
    dbg("ping ", rounds);
    rounds = io.tally(rounds);
}
```

`fic` lowers `dbg` to calls into its runtime, `filib`, and the model leaves
it out. So no C file talks to Microkit: `pingpong.c` includes only `<stdint.h>` and
the generated data-layer header, and Frama-C, which cannot preprocess
Microkit's headers, parses it and proves it.

### Where the round bound lives

`const ROUNDS` is declared once, in `pingpong.fis`, and reaches the C
through the generated `include/gen/types.h`, as it reaches the Pancake twin
through `include/gen/types.pnk`:

```c
#include "gen/types.h"

/*@ requires 0 <= r;
  @ ensures \result == (r < ROUNDS ? 1 : 0);
  @ assigns \nothing;
  @*/
int64_t keep_playing(int64_t r) { return r < ROUNDS; }
```

Frama-C expands macros inside ACSL, so under Frama-C the header declares
each constant as a named `static const` (`static const int64_t ROUNDS = 5;`)
instead of a `#define`: the contract reaches the model as `ROUNDS`, not `5`.

## What reaches the model

| ACSL | Declared function | Fiducia use site | Call becomes |
|---|---|---|---|
| `requires 0 <= r && r < ROUNDS;`<br>`ensures \result == r + 1` | `int ffi_tally(int r) { assert(...); return (r) + (1); }` | `rounds = io.tally(rounds);` in `evt tally` | `rounds = ffi_tally(rounds);` |
| `requires 0 <= r;`<br>`ensures \result == (r < ROUNDS ? 1 : 0)` | `int ffi_keep_playing(int r) { ... }` | `[io.keep_playing(rounds) != 0]` | `(ffi_keep_playing(rounds)) != (0)` |

The two contracted functions are the Pancake twin's, clause for clause, and
the model declares them identically.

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
fire build   demo/pingpong/  # → build/pingpong.img and the model build/pingpong.xta
fire verify  demo/pingpong/  # Frama-C proves the ACSL, then verifyta checks the model
fire run     demo/pingpong/  # boots the image under QEMU
```

`fire verify` prints:

```text
fire: verifying pingpong
  ✓ Running frama-c: …/frama-c

  ACSL: pingpong.c                                         PASS
  ✓ Running verifyta: …/verifyta
  ✓ Query file: …/spec/pingpong.q

  Q1  A[] (deadlock imply ping.rounds == ROUNDS)           PASS
  Q2  E<> ping.rounds == ROUNDS                            PASS
  Q3  A[] ping.rounds <= ROUNDS                            PASS
  Q4  E<> pong.L2                                          PASS
  Q5  A<> ping.rounds == ROUNDS                            PASS
```

and `fire run` prints `pong: init` and `ping: init`, then `ping: ping 0` to `ping: ping 4` (each line after the PD
that printed it) before both handlers park.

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

`ping <-> pong` is a 2-cycle in the channel graph, which WF2 warns about; the
bounce is bounded by `ROUNDS`, so `fire.toml` sets `allow_wf2_cycles = true`,
which skips the check, and deadlock-freedom is checked on the model instead.

## Verification results

Measured as in the evaluation table of *Fiducia: The Program Is the Model*, on an Apple M4 Pro
(48 GB), fic 2.80.0, Frama-C 33.0 (WP, Qed), UPPAAL 5.0.0; times are medians of five runs.

| | |
|---|---|
| Components / channels | 2 PDs; 1 bidirectional |
| SLOC | 29 CoreFi (`pingpong.fis`, `ping.fi`, `pong.fi`) + 4 C (`pingpong.c`) |
| Goals proved | 9/9, with `-wp-rte`, over 2 contracted functions |
| Proof time | 0.33 s (Frama-C on `pingpong.c` as `fire verify` runs it, WP cache off) |
| Queries | 5/5 satisfied |
| States explored | 35 |
| Model-checking time | 0.09 s, `verifyta -u` on all of `spec/pingpong.q` |

SLOC counts code lines (`scc` for the C, non-blank non-comment lines for the
CoreFi): all the foreign code the case study runs, drivers included, with
comments, contracts and the code fic generates left out, as the paper's table
counts every case study. States explored is the count of `A[] (deadlock imply ping.rounds == ROUNDS)`, the deadlock query of a rally that ends, which holds, so
it visited the whole reachable state space.
