# Demo: Ping-pong in Pancake, with contracts as the model

Two protection domains bounce a notification back and forth five times. The
topology is [`demo/pingpong`](../pingpong/)'s exactly; what changes is where
the computation lives and what the model checker knows about it.

In `demo/pingpong` the device code is C. C is opaque to the compiler, so the
generated UPPAAL model stubs every call out: an event call becomes a comment
and a call in a guard becomes the constant `0` (issue #262). That demo works
only because its arithmetic — the round counter, the `rounds < ROUNDS`
guard — is written in Fiducia rather than in the driver.

Here the same arithmetic lives in **Pancake**, the verified systems language
of the CakeML project, and carries **Viper contracts**. `fic` reads those
contracts and uses them as the model's summary of each call. Two tools then
split the work:

| Tool | Proves | About |
|---|---|---|
| `pancake2viper` (Viper/Silicon) | each Pancake function meets its own contract | the compiled device code |
| `verifyta` (UPPAAL) | the system properties, *assuming* the contracts | the orchestration |

`fire verify` runs both, in that order. This is the assume/guarantee split
that makes an external call tractable for a model checker, and it is the
Pancake instance of the function-summarisation problem tracked in #149.

## Architecture

```
  pingpongpan.fis          ping.fi / pong.fi              pingpong.pnk
  ┌───────────────┐        ┌──────────────────┐        ┌──────────────────────┐
  │ ROUNDS = 5    │        │ evt tally:       │        │ export fun 1 tally   │
  │ Chan ball     │        │   rounds =       │        │   (1 r) {            │
  │ ping <-> pong │        │   io.tally(rounds)│       │ /@ ensures retval    │
  └───────┬───────┘        │ [io.keep_playing │        │      == r + 1 @/     │
          │                │  (rounds)] ball!0│        │   return r + 1; }    │
          │                └─────────┬────────┘        └──────────┬───────────┘
          │ #define ROUNDS 5                                      │
          ├──────────────────────────────────────────┐            │ cpp -P
          │                                          ▼            ▼
          │                             build/gen/<pd>_pancake.pnk (one program per PD)
          │                                          │
          │                             cake --pancake --explore
          │                                          ▼
          │                             contracts:  tally ↦ r + 1
          │                                         keep_playing ↦ (r < 5 ? 1 : 0)
          ▼                                          │
      fic --emit=xta ◀────────────────────────────────┘
          │                                          │
          ▼                                          ▼
   pingpongpan.xml                        pancake2viper verify
   rounds = (rounds) + (1);               Silicon: contracts hold
   guard  (rounds) < (5)                          │
          │                                       │
          ▼                                       │
      verifyta ── 4/4 PASS ◀─── assumes ──────────┘

   image:  cake --pancake --target=arm8  →  <pd>_pnk.S  →  <pd>_pnk.o  ┐
           fic --emit=c  →  <pd>.c (init calls cml_main once)  ────────┼─► <pd>.elf
           pingpong_ffi.c (ffidbg)  ───────────────────────────────────┘   -lmicrokit
```

```mermaid
flowchart TB
  FIS["pingpongpan.fis<br/><i>ROUNDS, channel, PDs</i>"]
  FI["ping.fi / pong.fi<br/><i>process algebra</i>"]
  PNK["pingpong.pnk<br/><i>export fun + Viper contracts</i>"]
  FFI["pingpong_ffi.c<br/><i>ffidbg shim</i>"]

  TYPES["build/gen/pingpongpan_types.pnk<br/><i>#define ROUNDS 5</i>"]
  PP["build/gen/&lt;pd&gt;_pancake.pnk<br/><i>preprocessed, one per PD</i>"]
  CONTRACTS(["contract table<br/><i>tally ↦ r+1</i>"])

  XML["pingpongpan.xml<br/><i>UPPAAL model</i>"]
  GENC["build/gen/&lt;pd&gt;.c<br/><i>state machine + runtime glue</i>"]
  OBJ["build/&lt;pd&gt;_pnk.o"]
  ELF["&lt;pd&gt;.elf → pingpongpan.img"]

  P2V{{"pancake2viper<br/>Silicon"}}
  VTA{{"verifyta"}}

  FIS -->|fic| TYPES
  FIS --> XML
  FI --> XML
  PNK --> PP
  TYPES -->|cpp -P| PP
  PP -->|"cake --explore"| CONTRACTS
  CONTRACTS -->|substitute summaries| XML
  PP --> P2V
  P2V -->|proves contracts| VTA
  XML --> VTA
  VTA -->|4/4 PASS| DONE([system properties hold])

  FI --> GENC
  CONTRACTS -.->|prototypes, arity| GENC
  PP -->|"cake --target=arm8"| OBJ
  GENC --> ELF
  OBJ --> ELF
  FFI --> ELF

  classDef src fill:#dff5dd,stroke:#4a8,stroke-width:1px;
  classDef gen fill:#eef2ff,stroke:#88a,stroke-width:1px;
  classDef tool fill:#fff,stroke:#a86,stroke-width:1px;
  class FIS,FI,PNK,FFI src;
  class TYPES,PP,CONTRACTS,XML,GENC,OBJ,ELF gen;
  class P2V,VTA tool;
```

## Files

| File | Role |
|---|---|
| `pingpongpan.fis` | System: the two PDs, the channel, and `const ROUNDS` |
| `ping.fi` | The serving side: counts with `io.tally`, serves while `io.keep_playing` |
| `pong.fi` | The returning side: logs and returns every ball |
| `pingpong.pnk` | Pancake device code — four `export fun`s, two with contracts |
| `pingpong_ffi.c` | The `ffidbg` shim console output goes through |
| `pingpongpan.q` | User-authored UPPAAL queries |
| `fire.toml` | Project manifest: board, QEMU arguments, tool paths |

Generated into `build/` (not committed): `gen/<pd>.c`, `gen/<pd>_pancake.pnk`,
`gen/pingpongpan_types.{h,pnk}`, `<pd>_pnk.{S,o}`, `<pd>.elf`,
`pingpongpan.xml`, `pingpongpan.img`.

## How a contract becomes the model

`fic` never parses Pancake. It preprocesses the PD's `.pnk` imports, runs
`cake --pancake --explore` — the verified compiler's own AST listing, the
same one `pancake2viper` consumes — and reads the `/@ … @/` annotations out
of it. A function's *summary* is the `E` of its unique `ensures retval == E`.

| Pancake contract | Fiducia use site | UPPAAL |
|---|---|---|
| `ensures retval == r + 1` | `evt tally: rounds = io.tally(rounds);` | `rounds = (rounds) + (1);` |
| `ensures retval == (r < ROUNDS ? 1 : 0)` | `[io.keep_playing(rounds)]` | guard `(rounds) < (5)` |
| *(none — an FFI call)* | `evt say_ping: io.say_ping();` | `// io.say_ping(): Pancake call, no model state` |

The emitted model is byte-identical to `demo/pingpong`'s committed snapshot
except for those three lines: the two comments, and `(rounds) < (5)` where
the C demo has `(rounds) < (ROUNDS)`. The constant is folded because
contracts pass through the C preprocessor before `cake` sees them, which is
also how `ROUNDS` reaches Pancake in the first place. The `.fis` constant is
still declared in the model's globals, so the queries can name `ROUNDS`.

Rules `fic` enforces at every call site, so a contract can never silently go
missing:

- the function exists in the PD's Pancake program and is declared `export fun`;
- its arity matches (Pancake exports take at most four machine words);
- if the call's **value** is used, it has a deterministic `ensures retval == …`;
- if the call appears in a **guard**, it is also pure — no FFI, no memory or
  shared-memory store, no global write, transitively through its callees.
  The generated C may evaluate a guard more than once, and a UPPAAL guard
  must be side-effect free.

A contract outside the supported subset (quantifiers, `acc`, `heap`,
implication, calls) is a compile error naming the construct, never a silent
fallback.

## Building, running, verifying

```bash
# Verify: prove the Pancake contracts, then check the model that assumes them
fire verify demo/pingpongpan/

# Build a bootable image
fire build demo/pingpongpan/

# Build and run under QEMU (Ctrl-A X to exit)
fire run demo/pingpongpan/
```

`fire verify` prints:

```
  ✓ Summarised 10 Pancake function(s) in 2 PD(s) via cake --explore
  ✓ UPPAAL model written to …/build/pingpongpan.xml
  ✓ Running pancake2viper: …
  Pancake  ping                                            PASS
  Pancake  pong                                            PASS
  ✓ Running verifyta: …
  Q1  A[] (deadlock imply ping.rounds == ROUNDS)           PASS
  Q2  E<> ping.rounds == ROUNDS                            PASS
  Q3  A[] ping.rounds <= ROUNDS                            PASS
  Q4  E<> pong.L1                                          PASS
```

`fire run` prints five rounds and then parks — `keep_playing` is false at
`ROUNDS`, so ping stops serving and pong stops being notified:

```
pong: init
ping: init
pong
ping
…                       (five pairs)
```

### Toolchain

Beyond the usual `MICROKIT_SDK` / `GCC` / `LD` (see
[CONTRIBUTING.md](../../CONTRIBUTING.md)):

| Variable | Needed for | What |
|---|---|---|
| `CAKE_ML` | `--emit=xta`, image | The CakeML compiler binary (`cake`). Releases at [cakeml.org](https://cakeml.org/download) include a native arm64 build. |
| `PANCAKE2VIPER` | `fire verify` | The [pancake2viper](https://github.com/au-ts/pancake-transpiler) transpiler/verifier. Needs a JDK and Viper 4.3.1. |
| `VERIFYTA` | `fire verify` | UPPAAL's `verifyta`. |

Each also has a `fire.toml` key (`[run.target] cake`, `[verify]
pancake2viper`, `[verify] path`). A missing `pancake2viper` is an **error**,
not a skip: the model assumes the contracts it proves, so a run without it
would report a verified system over unverified code.

## What is proved, and what is trusted

Proved:

- **Viper/Silicon**: each Pancake function satisfies its own `requires`/
  `ensures`, with overflow and memory-alignment checks.
- **UPPAAL**: the four properties hold of a model in which every call is
  replaced by its contract.
- **CakeML**: the Pancake compiler is verified in HOL4, so the machine code
  for these functions refines the Pancake source.

Trusted (the gap worth being explicit about):

- `fic`'s translation from an `ensures` clause to a model update — the new
  piece this demo introduces, and the natural target for the HOL4 work in
  #326.
- `pancake2viper` itself, Viper, and Z3.
- The FFI shim: `ffidbg` is plain C outside every proof.
- `requires` clauses are **not** checked at Fiducia call sites yet. UPPAAL
  can discharge them — `A[] ping.rounds <= ROUNDS` is exactly `tally`'s
  precondition — but nothing links the two automatically.
- CakeML's compiler theorem covers entry through `main`; re-entry through an
  `export fun`, which is how the generated C calls these, sits outside it
  (noted in *Verifying Device Drivers with Pancake*, arXiv:2501.08249).
- The generated C orchestration is untrusted by construction (#104); the
  verified-orchestration path is Pancake-from-Ccfg in HOL4 (#326, #332).

## Design notes

**Why the C keeps the event loop.** Two shapes exist for Pancake under
Microkit. In micro-pan, Pancake owns `init`/`notified` on a Pancake
`libmicrokit`; that runtime is RISC-V-only today. In sDDF's components, C
owns the loop, calls `cml_main()` once, and calls Pancake `export fun`s as
leaves; that runs on AArch64 now, and it matches Fiducia's own division of
labour — the process algebra *is* the loop, and foreign code only computes.
This demo uses the second shape.

**Why summarisation is easy here.** An exported Pancake function takes up to
four machine words, returns one, and cannot see the generated C's state. Its
entire effect on the model is therefore its return value, so the summary is
exactly the `ensures` on `retval` — no frame reasoning, no write set. That
is what makes #149 tractable for Pancake specifically, where it is hard for
C.

**One program per PD.** A PD's `.pnk` imports are concatenated in import
order and preprocessed together (the sDDF `cat … | cpp -P` convention), so
they form one Pancake program; the Fiducia alias is a naming prefix only.
Both PDs here import the same file and each links its own object.

## Limitations and next steps

- Only deterministic contracts are summarised. A range (`ensures 0 <= retval
  && retval <= 1`) is rejected where the value is used; it should become a
  UPPAAL `select` over the range.
- `requires` clauses are not discharged at call sites (see above).
- Pancake globals and heap state are outside the contract subset, so a
  stateful device driver is not yet summarisable this way — it needs the
  shared-memory model pancake2viper already supports, mapped onto #328's
  memory-mapping work.
- The model still has no channel-buffer semantics (#327, #328), so this
  demo stays on an unbuffered channel.
