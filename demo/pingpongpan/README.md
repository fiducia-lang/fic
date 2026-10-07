# Demo: Ping-pong in Pancake, with contracts

Two protection domains bounce a notification back and forth five times. The
topology is [`demo/pingpong`](../pingpong/)'s exactly; what changes is where
the computation lives and what the compiler can find out about it.

In `demo/pingpong` the device code is C. C is opaque to the compiler, so the
generated UPPAAL model stubs every call out: an event call becomes a comment
and a call in a guard becomes the constant `0`. That demo works only because
its arithmetic — the round counter, the `rounds < ROUNDS` guard — is written
in Fiducia rather than in the driver.

Here the same arithmetic lives in **Pancake**, the verified systems language
of the CakeML project, and carries **Viper contracts**. `fic` reads those
contracts with the signatures and declares one UPPAAL function per Pancake
export: its `requires` become `assert`s, its `ensures` becomes the `return`,
and every call site — value, guard, or a discarded-value statement — calls
it. This is contract extraction, not summarisation: `fic` trusts and
mechanically translates the contract as written — it derives nothing by
its own analysis. `fire verify` proves the contracts with `pancake2viper`
before checking the model that assumes them, and `fire build` compiles the
same Pancake with CakeML into each PD's image, where the generated C calls
the exports directly.

## Files

| File | Role |
|---|---|
| `pingpongpan.fis` | System: the two PDs, the channel, and `const ROUNDS` |
| `ping.fi` | The serving side: counts with `io.tally`, serves while `io.keep_playing` |
| `pong.fi` | The returning side: logs and returns every ball |
| `pingpong.pnk` | Pancake device code — four `export fun`s, two with contracts |
| `pingpongpan.q` | The four `demo/pingpong` properties, now resting on the contracts |
| `fire.toml` | `fire verify`'s config — `[[verify.code_verifier]]` (`language = "pnk"`) is where `pancake2viper` is configured |

There is no C. `say_ping` and `say_pong` print through `@microkit_dbg_puts`, one of the Microkit debug calls fic's runtime library `filib` provides to every PD that imports Pancake, in one call per line: Pancake has no string literals, so `"ping\n"` is its five characters packed into one word. The image build compiles `filib` and links it in, and its declaration to the verifier is generated.

## How a contract is read

`fic` scans the `.pnk` source — no toolchain is involved. It reads each
`export fun` header (word shapes only: the boundary an export may cross),
the leading run of `/@ … @/` annotations in its body (the position
`pancake2viper` reads `requires`/`ensures` from), the functions it calls,
and whether it has a side effect. Each export becomes one declared UPPAAL
function: every `requires` clause an `assert`, and the `E` of its unique
`ensures retval == E` the `return`.

| Pancake contract | Declared function | Fiducia use site | Call becomes |
|---|---|---|---|
| `requires 0 <= r && r < ROUNDS`<br>`ensures retval == r + 1` | `int io_tally(int r) { assert(...); return (r) + (1); }` | `evt tally: rounds = io.tally(rounds);` | `rounds = io_tally(rounds);` |
| `requires 0 <= r`<br>`ensures retval == (r < ROUNDS ? 1 : 0)` | `int io_keep_playing(int r) { ... }` | `[io.keep_playing(rounds)]` | `(io_keep_playing(rounds)) != (0)` |
| *(none — an FFI call)* | `void io_say_ping() {}` | `evt say_ping: io.say_ping();` | `io_say_ping();` (behind a comment) |

`ROUNDS` stays symbolic: a contract may name a `.fis` constant besides the
function's parameters, and the model declares the constant under the same
name. (`cake` and `pancake2viper` see it through `pingpongpan_types.pnk`,
one `#define` per `.fis` constant, which the build writes.)

Rules `fic` enforces, so a contract can never silently go missing:

- the function exists and is declared `export fun` (name resolution);
- its arity matches (the typing context: every export takes and returns
  machine words);
- if the call's **value** is used, it has a deterministic `ensures retval == …`;
- if the call appears in a **guard**, it is also pure — no FFI, no memory or
  shared-memory access, no global write, no `raise`, transitively through
  its callees. A UPPAAL guard must be side-effect free.

A contract outside the supported subset (quantifiers, `acc`, `heap`,
implication, calls) is a compile error naming the construct, never a silent
fallback.

## Running

```bash
# No Pancake toolchain is needed for either.
fic demo/pingpongpan/ --check --allow-wf2-cycles
fic demo/pingpongpan/ --emit=xta

# Proves the contracts with pancake2viper, then checks the model against
# pingpongpan.q — needs the Pancake toolchain, including PANCAKE2VIPER_CAKE
# at rev 2960 (see CONTRIBUTING.md).
fire verify demo/pingpongpan/

# Builds the image — each PD links a CakeML-compiled object beside its
# generated C, so this needs CAKE_ML (rev 3440 or later) and the cross
# toolchain — and boots it in QEMU.
fire build demo/pingpongpan/
fire run demo/pingpongpan/
```

Booted, both PDs initialise and the Pancake code prints the rally through
`@dbg`, five rounds of it (`ROUNDS`), then goes quiet:

```
pong: init
ping: init
pong
ping
…
```

The front end reports the table before the model is written, one line per
language it read contracts from (a project with annotated C gets a `C
contract(s)` line beside this one):

```
  ✓ Read 8 Pancake contract(s)
```

and the model declares `io_tally`/`io_keep_playing`/`io_say_ping`/`io_say_pong`
in each template, calling them from `evt tally`, the serve guard, and the
console events respectively (`tests/uppaal/pingpongpan/expected.xml`), and
its four queries hold under `verifyta` — which also means none of them ever
call `tally`/`keep_playing` outside the precondition its `assert` checks.

## Design notes

**Why contract extraction is easy here.** An exported Pancake function takes
up to four machine words, returns one, and cannot see the generated C's
state. Its entire effect on the model is therefore its return value,
exactly the `ensures` on `retval` — no frame reasoning, no write set. That
is what makes this tractable for Pancake specifically, where it is hard
for C.

**Why `requires` is an `assert`, not a guard.** A guard changes which edges
are enabled — a `requires` guard would desynchronise the model from the
`Ccfg` it mirrors (the same edge unconditional there, sometimes-disabled
here). An `assert` inside the declared function leaves enabledness alone: it
only runs when a reachable call actually reaches it, and only aborts
`verifyta` if it's false there (confirmed empirically against `verifyta
5.0.0` — an `assert` behind an unreachable guard is never evaluated). If you
ever see `-- Aborted.` with `[error] Assertion failure.` and a `file:line`
pointer, that's a Pancake precondition genuinely violated by the model, not
an ordinary property counterexample — and it aborts the whole verification
run, not just the query that found it; there is no execution trace, only the
pointer to the violated clause.

**Why the C keeps the event loop.** Two shapes exist for Pancake under
Microkit. In micro-pan, Pancake owns `init`/`notified` on a Pancake
`libmicrokit`; that runtime is RISC-V-only today. In sDDF's components, C
owns the loop and calls Pancake `export fun`s as leaves; that runs on
AArch64 now, and it matches Fiducia's own division of labour — the process
algebra *is* the loop, and foreign code only computes. This demo assumes
the second shape.

## Limitations and next steps

- Only a deterministic `ensures retval == E` gives a value fic can extract.
  A range (`ensures 0 <= retval && retval <= 1`) is rejected where the value
  is used; it should become a UPPAAL `select` over the range.
- Pancake globals and heap state are outside the contract subset, so a
  stateful device driver is not yet expressible this way — a later slice
  (ghost fields mirroring shared memory as model globals) can generalise the
  same `assert`/`return` scheme beyond `retval`.
- A shape spelled through a `#define` (`fun f(word x)`) is not read: the
  scanner never guesses, so such a function is not exported to fic.
