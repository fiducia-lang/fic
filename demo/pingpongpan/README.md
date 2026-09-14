# Demo: Ping-pong in Pancake, with contracts

Two protection domains bounce a notification back and forth five times. The
topology is [`demo/pingpong`](../pingpong/)'s exactly; what changes is where
the computation lives and what the compiler can find out about it.

In `demo/pingpong` the device code is C. C is opaque to the compiler, so the
generated UPPAAL model stubs every call out: an event call becomes a comment
and a call in a guard becomes the constant `0` (issue #262). That demo works
only because its arithmetic — the round counter, the `rounds < ROUNDS`
guard — is written in Fiducia rather than in the driver.

Here the same arithmetic lives in **Pancake**, the verified systems language
of the CakeML project, and carries **Viper contracts**. `fic` reads those
contracts out of the compiler's own listing and derives a *summary* of each
call from them. This demo is the Pancake instance of the
function-summarisation problem tracked in #149. Today `fic` does the
extraction; substituting the summaries into the model, the C runtime glue,
and the image build are the next steps.

## Files

| File | Role |
|---|---|
| `pingpongpan.fis` | System: the two PDs, the channel, and `const ROUNDS` |
| `ping.fi` | The serving side: counts with `io.tally`, serves while `io.keep_playing` |
| `pong.fi` | The returning side: logs and returns every ball |
| `pingpong.pnk` | Pancake device code — four `export fun`s, two with contracts |

Generated into `build/gen/` (not committed) by `fic --emit=xta`:
`pingpongpan_types.pnk` and `<pd>_pancake.pnk`.

## How a contract is read

`fic` never parses Pancake. It preprocesses the PD's `.pnk` imports, runs
`cake --pancake --explore` — the verified compiler's own AST listing, the
same one `pancake2viper` consumes — and reads the `/@ … @/` annotations out
of it. A function's *summary* is the `E` of its unique `ensures retval == E`,
with the call site's arguments substituted for the parameters.

| Pancake contract | Fiducia use site | Summary |
|---|---|---|
| `ensures retval == r + 1` | `evt tally: rounds = io.tally(rounds);` | `(rounds) + (1)` |
| `ensures retval == (r < ROUNDS ? 1 : 0)` | `[io.keep_playing(rounds)]` | `(rounds) < (5)` |
| *(none — an FFI call)* | `evt say_ping: io.say_ping();` | *(no model state)* |

`ROUNDS` is folded to `5` because contracts pass through the C preprocessor
before `cake` sees them, which is also how `ROUNDS` reaches Pancake in the
first place: `fic` writes `build/gen/pingpongpan_types.pnk` with one
`#define` per `.fis` constant, and the `.pnk` includes it.

Rules `fic` enforces at every call site, so a contract can never silently go
missing:

- the function exists in the PD's Pancake program and is declared `export fun`;
- its arity matches (Pancake exports take at most four machine words);
- if the call's **value** is used, it has a deterministic `ensures retval == …`;
- if the call appears in a **guard**, it is also pure — no FFI, no memory or
  shared-memory store, no global write, transitively through its callees.
  A UPPAAL guard must be side-effect free.

A contract outside the supported subset (quantifiers, `acc`, `heap`,
implication, calls) is a compile error naming the construct, never a silent
fallback.

## Running

```bash
# The front end needs no Pancake toolchain.
fic demo/pingpongpan/ --check --allow-wf2-cycles

# --emit=xta reads the contracts (needs cake) and reports what it found.
CAKE_ML=/path/to/cake fic demo/pingpongpan/ --emit=xta
```

The second prints, before the model is written:

```
  ✓ Summarised 10 Pancake function(s) in 2 PD(s) via cake --explore
```

The model itself does not use the summaries yet; its calls are still the
opaque stubs of `demo/pingpong`.

### Toolchain

| Variable | Needed for | What |
|---|---|---|
| `CAKE_ML` | `--emit=xta` on a project with `.pnk` imports | The CakeML compiler binary (`cake`). Releases at [cakeml.org](https://cakeml.org/download) include a native arm64 build. |

A project without `.pnk` imports never invokes `cake`.

## Design notes

**Why summarisation is easy here.** An exported Pancake function takes up to
four machine words, returns one, and cannot see the generated C's state. Its
entire effect on the model is therefore its return value, so the summary is
exactly the `ensures` on `retval` — no frame reasoning, no write set. That
is what makes #149 tractable for Pancake specifically, where it is hard for
C.

**One program per PD.** A PD's `.pnk` imports are concatenated in import
order and preprocessed together (the sDDF `cat … | cpp -P` convention), so
they form one Pancake program; the Fiducia alias is a naming prefix only.
Both PDs here import the same file.

**Why the C keeps the event loop.** Two shapes exist for Pancake under
Microkit. In micro-pan, Pancake owns `init`/`notified` on a Pancake
`libmicrokit`; that runtime is RISC-V-only today. In sDDF's components, C
owns the loop and calls Pancake `export fun`s as leaves; that runs on
AArch64 now, and it matches Fiducia's own division of labour — the process
algebra *is* the loop, and foreign code only computes. This demo assumes
the second shape.

## Limitations and next steps

- The summaries are extracted but not yet substituted into the UPPAAL model
  (#262), and the C backend does not yet declare or link Pancake exports.
- Only deterministic contracts are summarised. A range (`ensures 0 <= retval
  && retval <= 1`) is rejected where the value is used; it should become a
  UPPAAL `select` over the range.
- `requires` clauses are not discharged at call sites.
- Pancake globals and heap state are outside the contract subset, so a
  stateful device driver is not yet summarisable this way.
