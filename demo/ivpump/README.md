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
| `publish` | `io.write_command(key)` | `requires k == CMD_DEGAS \|\| k == CMD_INFUSE`, `ensures gv.cmd_val == k` | `cmd_val = key;` then `issued = issued + 1`, `issued_seq = issued_seq * 3 + key` (Fiducia) |
| `take` | `cmd = io.read_command()` | `ensures retval == gv.cmd_val` | `cmd = cmd_val;` |
| `act` | `io.act(cmd)` | `requires c == CMD_DEGAS \|\| c == CMD_INFUSE`, `ensures gv.acted == c` | `acted = cmd;` then `handled = handled + 1`, `acted_seq = acted_seq * 3 + cmd` (Fiducia) |

Four things are new relative to [`pingpongpan`](../pingpongpan/):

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

**The word's value in the model — ghost fields.** The model file also
declares `field cmd_val: Int`, the word's abstract value: `store_COMMAND`
sets it, `load_COMMAND` returns it. That lets the Pancake contracts say
something about the *value*, not just its range —
`write_command` ensures `gv.cmd_val == k`, `read_command` ensures
`retval == gv.cmd_val` — and Viper proves both against the model. `fic`
mirrors every ghost field a contract mentions as a UPPAAL **global**
(shared memory is exactly what every template can see): an
`ensures gv.f == E` becomes the update `f = E` in the caller's event
function, an `ensures retval == gv.f` the read `f`. So `publish` writes
`cmd_val = key`, `take` reads `cmd = cmd_val`, and the command's value flows
through the model without the word itself being mapped into it. This is the
original's methodology — its `issued_cmds`/`handled_cmds` were ghost fields
too — with the export to the global model done by the compiler instead of by
hand.

**What the pump did, not only what it read.** The command leaves the system
through an FFI call, and FFI arguments are invisible to the model — so an
`act` that took one command and acted on another would have satisfied every
query about `cmd`. The FFI declaration therefore carries the one axiom the
demo makes about the C side, `method ffiact(…) ensures gv.acted == al` (the
actuator receives the value it is passed), and `act`'s own contract
`ensures gv.acted == c` is proved through it: an `act` that sent
`CMD_INFUSE` regardless fails on that postcondition in Viper. In the model
`acted` is a global written on the `act` edge, and query 8 compares it with
the key the keypad published. `handled` counts actuations, not reads, for
the same reason.

## What is verified, by whom

```
   ivpump.pnk contracts ─┬──▶ pancake2viper (Silicon)   proves: each function meets its contract,
                         │                                     the store meets the word's guarantee
                         └──▶ fic --emit=xta ──▶ verifyta   checks: the ten queries below, in a model
                                                             that ASSUMES the contracts
   ivpump.vpr ───────────────▶ both: the word's meaning (guarantee checked, reliance assumed)
```

`ivpump.q`, all ten of which `verifyta` must report satisfied:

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
6. **Valid commands only** — the pump only ever holds a valid command; with
   the value flow this follows from the keypad's guarantee.
7. **The value taken** — `A[] (pump.L1 imply pump.cmd == keypad.key)`. Every
   command the pump takes is the command the keypad last published.
8. **The value acted on** — `A[] (pump.L2 imply acted == keypad.key)`. What
   the pump hands to the actuator is that same command; `acted` is the ghost
   field `act`'s contract sets, proved by Viper from the FFI axiom. Queries 7
   and 8 with 2 and 3 give the original's prefix property by induction over
   the run: the keypad cannot publish again until `done`, so each actuation
   is of the command issued for it — nothing invented, skipped or reordered.
9. **The whole-run prefix, equal lengths** — `A[] (keypad.issued ==
   pump.handled imply keypad.issued_seq == pump.acted_seq)`.
10. **The whole-run prefix, one in flight** — `A[] (keypad.issued ==
    pump.handled + 1 imply keypad.issued_seq / 3 == pump.acted_seq)`.
    `issued_seq` and `acted_seq` are the two command sequences as base-3
    numerals — digits 1 and 2, most recent last, never 0, so equal numerals
    are equal sequences — kept by plain Fiducia arithmetic in `publish` and
    `act`. Fiducia has no arrays, so this is how the original's
    `Prefix pump.handled_cmds keypad.issued_cmds` is stated *inside* the
    model rather than by induction, checked on every reachable state of
    every run of `MAX_CMDS` commands.

Each value query was checked against a deliberately broken model, so that it
is known to discriminate: an `act` event that overwrites `cmd` before acting
passes 1–7 and fails 8; a pump that logs `CMD_INFUSE` whatever it acted on
passes 1–8 and fails 9 and 10; an `act` that ignores its argument never
reaches `verifyta` — Viper rejects `gv.acted == c` first.

### Against the original

| | micro-pan `ivpump` | this demo |
|---|---|---|
| Synchronisation | spin-wait on a shared `control` flag | two channels |
| Local proof | Viper, on the Pancake entry points (ghost state, event guards) | Viper, on the Pancake leaf functions, plus the word's rely/guarantee |
| Global model | hand-written Agda over event traces | generated UPPAAL model |
| Link between them | Viper specs hand-exported to Agda | the `ensures` clause is the model |
| Safety property | value-level prefix: `Prefix pump.handled_cmds keypad.issued_cmds` | the same, stated directly over runs of `MAX_CMDS` (queries 9–10), plus the per-step equalities that carry the unbounded induction (7–8) |
| What is compared | ghost sequences appended by the Viper specs | the value taken (`cmd_val`), the value handed to the actuator (`acted`, from the FFI axiom), and the two sequences as base-3 numerals |
| Shared word in the global model | a `Store64`/`Load64` event trace | the ghost field `cmd_val`, mirrored as a global (#328's first slice) |
| Liveness | not attempted | proved (query 5) |
| Memory ordering | proof holds only under sequential trace consistency (their words) | not modelled — see below |

What remains different is the *form* of the sequence property. The Agda
proof keeps both sequences as ghost `Seq[Int]` fields and compares them for
runs of any length; UPPAAL explores runs of `MAX_CMDS` commands and Fiducia
has no arrays, so the two sequences are base-3 numerals in one word each and
the prefix is checked on every reachable state (queries 9–10), while the
per-step equalities (7–8) are the induction step of the unbounded argument.
A future Fiducia with ghost variables and arrays could carry the two logs as
spec-only state and state `Prefix` verbatim.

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
- The local proof would tolerate a stale read only if the reliance were
  weakened: `load_COMMAND` promises the word's *ghost* value, the last one
  stored under sequential trace consistency. A weak-memory-aware model would
  make that promise "some value stored since the last barrier" — and then
  query 7 is exactly the property that breaks without a fence.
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
| `keypad.fi`, `pump.fi` | The two processes; `Mapping cmd_word(command, 0x2_002_000, …)`; the counts and the sequence numerals |
| `ivpump.pnk` | Pancake device code — four `export fun`s with contracts, `/@ shared … @/`, the FFI declaration with its `gv.acted` axiom |
| `ivpump.vpr` | The command word's meaning for the verifier: the rely/guarantee pair and the ghost fields `cmd_val`, `acted` |
| `ivpump_ffi.c` | `ffiact`: prints what the pump would do |
| `ivpump.q` | The ten UPPAAL queries |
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

- The shared word enters the model only through its ghost value, one
  field per cell; the mapping itself (addresses, sizes, permissions) is still
  outside the model (#328).
- `requires` clauses (`next_key`'s `0 <= issued`, `act`'s valid command) are
  proved as assumptions of the Pancake bodies, not discharged at the Fiducia
  call sites; UPPAAL could.
- A `select`-valued function cannot guard a choice; assign first.
- `issued_seq` and `acted_seq` are spec state that also exists at runtime
  (one word each): Fiducia has no ghost variables, and the base-3 numeral
  stands in for the arrays its expressions do not have.
- `ffiact`'s postcondition `gv.acted == al` is an axiom about the C side,
  as the load/store methods are about memory; Viper checks what Pancake
  does with it, not the FFI itself.
- No memory ordering, on either side — see above.
