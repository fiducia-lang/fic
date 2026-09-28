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
contracts with the signatures and derives a *summary* of each call from
them, and the UPPAAL model uses those summaries in place of the calls. This
demo is the Pancake instance of function summarisation. Proving the
contracts with `pancake2viper` under `fire verify`, and building the Pancake
object into the image, are the next steps.

## Files

| File | Role |
|---|---|
| `pingpongpan.fis` | System: the two PDs, the channel, and `const ROUNDS` |
| `ping.fi` | The serving side: counts with `io.tally`, serves while `io.keep_playing` |
| `pong.fi` | The returning side: logs and returns every ball |
| `pingpong.pnk` | Pancake device code — four `export fun`s, two with contracts |
| `pingpongpan.q` | The four `demo/pingpong` properties, now resting on the contracts |

## How a contract is read

`fic` scans the `.pnk` source — no toolchain is involved. It reads each
`export fun` header (word shapes only: the boundary an export may cross),
the leading run of `/@ … @/` annotations in its body (the position
`pancake2viper` reads `requires`/`ensures` from), the functions it calls,
and whether it has a side effect. A function's *summary* is the `E` of its
unique `ensures retval == E`, with the call site's arguments substituted for
the parameters.

| Pancake contract | Fiducia use site | Summary |
|---|---|---|
| `ensures retval == r + 1` | `evt tally: rounds = io.tally(rounds);` | `(rounds) + (1)` |
| `ensures retval == (r < ROUNDS ? 1 : 0)` | `[io.keep_playing(rounds)]` | `(rounds) < (ROUNDS)` |
| *(none — an FFI call)* | `evt say_ping: io.say_ping();` | *(no model state)* |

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
```

The front end reports the table before the model is written:

```
  ✓ Summarised 8 Pancake function(s)
```

and the model uses it: `evt tally` becomes `rounds = (rounds) + (1);`, the
guard becomes `(rounds) < (ROUNDS)`, and the console calls are recorded as
Pancake calls with no model state. The result is `demo/pingpong`'s model
line for line except for those comments
(`tests/uppaal/pingpongpan/expected.xml`), and its four queries hold under
`verifyta`.

## Design notes

**Why summarisation is easy here.** An exported Pancake function takes up to
four machine words, returns one, and cannot see the generated C's state. Its
entire effect on the model is therefore its return value, so the summary is
exactly the `ensures` on `retval` — no frame reasoning, no write set. That
is what makes summarisation tractable for Pancake specifically, where it is
hard for C.

**Why the C keeps the event loop.** Two shapes exist for Pancake under
Microkit. In micro-pan, Pancake owns `init`/`notified` on a Pancake
`libmicrokit`; that runtime is RISC-V-only today. In sDDF's components, C
owns the loop and calls Pancake `export fun`s as leaves; that runs on
AArch64 now, and it matches Fiducia's own division of labour — the process
algebra *is* the loop, and foreign code only computes. This demo assumes
the second shape.

## Limitations and next steps

- The contracts are assumed by the model, not yet proved by `fire verify`;
  and the C backend does not yet declare or link Pancake exports.
- Only deterministic contracts are summarised. A range (`ensures 0 <= retval
  && retval <= 1`) is rejected where the value is used; it should become a
  UPPAAL `select` over the range.
- `requires` clauses are not discharged at call sites.
- Pancake globals and heap state are outside the contract subset, so a
  stateful device driver is not yet summarisable this way.
- A shape spelled through a `#define` (`fun f(word x)`) is not read: the
  scanner never guesses, so such a function is not exported to fic.
