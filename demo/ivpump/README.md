# Demo: the IV pump — a shared-memory handshake, verified over channels

A keypad tells a pump controller what to do: press 1 to degas the line,
press 2 to start the infusion. If the controller ever handled "1 then 2" as
"2", the pump would start with air in the line. So the safety property is
about *order*: the pump must handle commands in the order the keypad issued
them — never inventing, skipping or reordering one.

This is a port of micro-pan's `example/ivpump` (au-ts/microkit-private),
where two Pancake protection domains share a `command` word and a `control`
flag, synchronise by **spin-waiting on the flag**, and the ordering
property is proved by hand in 69 KB of Agda. Here the two channels *are* the
synchronisation, the shared word carries only the payload, and the ordering
property is something `fic --emit=xta` generates and `verifyta` checks. What
that trade buys, and what it costs, is the subject of this README.

## The system

```
              ready  (a command is in the word)
   ┌────────┐ ─────────────────────────────────▶ ┌────────┐
   │ keypad │          command word (rw / r)      │  pump  │
   │        │ ═════════════════════════════════▶ │        │
   └────────┘ ◀───────────────────────────────── └────────┘
              done   (consumed; the word is free)

   keypad:  Init:      read_key -> publish -> ready!0 -> Skip
            Notified:  done?x -> Skip;
                       [issued < MAX_CMDS] read_key -> publish -> ready!0 -> Notified()
                       default Skip
   pump:    Notified:  ready?x -> take -> act -> done!0 -> Notified()
```

| Event | Pancake call | Contract | In the model |
|---|---|---|---|
| `read_key` | `key = io.next_key(issued)` | `ensures retval == CMD_DEGAS \|\| retval == CMD_INFUSE` | `select sel_0 : int[1,2]`, `key = sel_0` |
| `publish` | `io.write_command(key)` | `requires k == CMD_DEGAS \|\| k == CMD_INFUSE` | no state; `issued = issued + 1` is Fiducia |
| `take` | `cmd = io.read_command()` | `ensures retval == CMD_DEGAS \|\| retval == CMD_INFUSE` | `select sel_0 : int[1,2]`, `cmd = sel_0` |
| `act` | `io.act(cmd)` | `requires c == CMD_DEGAS \|\| c == CMD_INFUSE` | no state |

Two things are new relative to [`pingpongpan`](../pingpongpan/):

**Non-deterministic contracts.** A key press is the environment's choice.
`next_key`'s contract says only what a keypad *could* return — either
button — and `fic` turns that into a UPPAAL `select` on the event's edge, so
the model explores every sequence of presses. (The implementation happens to
alternate; the contract deliberately does not say so.) The same encoding
gives the pump's `read_command` its value. A `select`-valued function may
not be used in a guard — the checker says so and points at the pattern that
works: assign in an event, guard on the variable.

**A shared-memory model for the verifier.** `write_command` and
`read_command` really do `!stw`/`!ldw` the mapped word. pancake2viper will
not verify a shared-memory access without knowing what it means, and its
`--allow-undefined-shared` escape hatch makes the proof vacuous. So
`ivpump.vpr` gives the word a meaning as a **rely/guarantee pair**:

```viper
method store_COMMAND(…, value: Int)   requires value == 1 || value == 2   // the keypad's GUARANTEE
method load_COMMAND(…) returns (retval: Int)  ensures retval == 1 || retval == 2   // the pump's RELIANCE
```

Viper *checks* the guarantee at every store (change `write_command`'s
`requires` to `k == 3` and the proof fails on `store_COMMAND`'s
precondition) and *assumes* the reliance at every load. `fire verify` passes
the file with `-m` (`fire.toml`: `[verify] pancake_model`).

## What is verified, by whom

```
   ivpump.pnk contracts ─┬──▶ pancake2viper (Silicon)   proves: each function meets its contract,
                         │                                     the store meets the word's guarantee
                         └──▶ fic --emit=xta ──▶ verifyta   checks: the six queries below, in a model
                                                             that ASSUMES the contracts
   ivpump.vpr ───────────────▶ both: the word's meaning (guarantee checked, reliance assumed)
```

`ivpump.q`, all of which `verifyta` must report satisfied:

1. **Counting prefix** — `A[] pump.handled <= keypad.issued`. The pump never
   handles a command that was not issued.
2. **One in flight** — `A[] keypad.issued - pump.handled <= 1`. The keypad
   never publishes over an unconsumed command.
3. **Ownership alternates** — the keypad is never between `done?` and
   `ready!` while the pump is between `ready?` and `done!`: the `!stw` and
   the `!ldw` on the word can never race.
4. **Deadlock-freedom modulo completion** — the only quiescent state is the
   finished run.
5. **Liveness** — `keypad.issued == MAX_CMDS --> pump.handled == MAX_CMDS`.
   The original's proof explicitly does not attempt liveness. This query is
   why every location `fic` emits is *urgent*: UPPAAL's `-->` ranges over
   runs that may delay forever in a non-urgent location, so an untimed model
   would fail every liveness property by idling. Urgency makes "eventually"
   mean "on every interleaving".
6. **The select bound** — the pump only ever holds a valid command.

### Against the original

| | micro-pan `ivpump` | this demo |
|---|---|---|
| Synchronisation | spin-wait on a shared `control` flag | two channels |
| Local proof | Viper, on the Pancake entry points (ghost state, event guards) | Viper, on the Pancake leaf functions, plus the word's rely/guarantee |
| Global model | hand-written Agda over event traces | generated UPPAAL model |
| Link between them | Viper specs hand-exported to Agda | the `ensures` clause is the model |
| Safety property | value-level prefix: `Prefix pump.handled_cmds keypad.issued_cmds` | counting prefix + one-in-flight + ownership |
| Liveness | not attempted | proved (query 5) |
| Memory ordering | proof holds only under sequential trace consistency (their words) | not modelled — see below |

The honest loss is the **value-level** prefix. The model does not contain the
shared word (#328), so it cannot say the pump handled *the* command the keypad
issued, only that the counts and the ownership line up. What makes the
value-level property hold in reality is queries 2 and 3 together: exactly
one command is in the word and only its owner touches it. Adding the word to
the model as a UPPAAL variable, written by `publish` and read by `take`,
would close that gap; it is the natural next step for #328.

## Weak memory: what neither side proves

The original's protocol is the classic **message-passing litmus test**. The
keypad stores the command, then stores `control = 1`; the pump spins on
`control`, then loads the command. On a weakly ordered core — Arm, RISC-V —
those two stores may become visible in either order, and the two loads may
be satisfied in either order, unless a release fence sits before the flag
store and an acquire fence after the flag load. Nothing in the original
inserts one. Its authors say so: the Agda semantics is Sequential Trace
Consistency, and the source comments state that "the example does not
satisfy its spec under weak memory, since we do not have any barrier events".

This demo changes the handoff, not the theory. `ready!0` is a Microkit
notification — a kernel entry, a context switch, a kernel exit into the
pump, which then runs `read_command`. On a single core that syscall
boundary orders the keypad's store before the pump's load in practice, and
that is why the run in QEMU behaves. It is not something Fiducia proves:

- `fic` has **no notion of memory ordering**. Regions do not appear in the
  model (#328), the model composes PDs by interleaving over sequentially
  consistent variables, and UPPAAL cannot express a relaxed memory model.
- The local proof tolerates a stale read: `load_COMMAND` promises only *a*
  valid command, not the last one stored. Weakness in the reliance is what a
  weak-memory-aware model would exploit; the *system-level* ordering
  property is what would break.
- On several cores with the pump polling instead of waiting, this handoff
  would need the fences sDDF's queue library uses around every shared
  write and read.

What it would take: the word in the model (#328); barrier events in the
process algebra or the Pancake FFI so a store–release / load–acquire pair is
visible to `fic`; and either a relaxed composition in UPPAAL (per-PD views
with a store buffer) or a litmus-style side check. pancake2viper's
shared-memory model can already express "a load returns any value stored
since the last barrier" — that is how the PLOS'26 device-driver proofs
handle weak memory locally — so the local half has a path; the global half
is open.

## Files

| File | Role |
|---|---|
| `ivpump.fis` | System: the regions, the two PDs, the two channels, `CMD_*`, `MAX_CMDS`, `COMMAND_ADDR` |
| `keypad.fi`, `pump.fi` | The two processes; `Mapping cmd_word(command, 0x2_002_000, …)` |
| `ivpump.pnk` | Pancake device code — four `export fun`s with contracts, `/@ shared … @/` |
| `ivpump.vpr` | The command word's meaning for the verifier: the rely/guarantee pair |
| `ivpump_ffi.c` | `ffiact`: prints what the pump would do |
| `ivpump.q` | The six UPPAAL queries |
| `fire.toml` | Manifest; `pancake_model = "ivpump.vpr"`, `allow_wf2_cycles = true` |

The command word's address appears twice by necessity: as the pinned vaddr in
both `Mapping`s and as the `COMMAND_ADDR` constant the Pancake side addresses
it through. Pancake has no hex literals, so the generated
`ivpump_types.pnk` carries `#define COMMAND_ADDR 33562624`.

## Building, running, verifying

```bash
fire verify demo/ivpump/     # pancake2viper (with ivpump.vpr), then verifyta on ivpump.q
fire build  demo/ivpump/
fire run    demo/ivpump/     # Ctrl-A X to exit
```

`fire run` prints the four commands and parks:

```
pump: init
keypad: init
pump: degas line
pump: start infusion
pump: degas line
pump: start infusion
```

Toolchain as for [`pingpongpan`](../pingpongpan/README.md#toolchain). Two
Pancake-specific notes: write the code without `||` and `&`, which
pancake2viper encodes as bit-vectors the Viper 4.3.1 Z3 cannot handle
(`ubv_to_int`); and put addresses in the data layer, since Pancake source
cannot spell `0x2002000`.

## Limitations

- The shared word is not in the model, so the prefix property is proved on
  counts and ownership, not on values (#328).
- `requires` clauses (`next_key`'s `0 <= issued`, `act`'s valid command) are
  proved as assumptions of the Pancake bodies, not discharged at the Fiducia
  call sites; UPPAAL could.
- A `select`-valued function cannot guard a choice; assign first.
- No memory ordering, on either side — see above.
