# UPPAAL hand-translation of the Fiducia echo-server model

This subfolder contains a hand-written UPPAAL model of the Fiducia
echo server in the parent directory. It is the artefact item §8 of
[../FIDUCIA-TODO.md](../FIDUCIA-TODO.md) calls a "shape spec" for an
eventual `fic --emit=uppaal` backend.

## Files

| File                | Purpose                                                                 |
|---------------------|-------------------------------------------------------------------------|
| `echo_server.xml`   | Full system: all six PDs composed. The artefact for verification.       |
| `echo_server.q`     | Query file for `verifyta` (deadlock-freedom + four other properties).   |
| `device.xml`        | Singleton: just the `Device` template (mirrors `device.fi`).            |
| `eth_driver.xml`    | Singleton: just `EthDriver`         (mirrors `eth_driver.fi`).          |
| `virt_rx.xml`       | Singleton: just `VirtRx`            (mirrors `virt_rx.fi`).             |
| `virt_tx.xml`       | Singleton: just `VirtTx`            (mirrors `virt_tx.fi`).             |
| `copy.xml`          | Singleton: just `Copy`              (mirrors `copy.fi`).                |
| `client.xml`        | Singleton: just `Client`            (mirrors `client.fi`).              |

The singleton files are for browsing / single-step simulation in the
GUI; they cannot prove deadlock-freedom (a PD in isolation has no one
feeding its inputs and will look "deadlocked"). All real verification
runs against `echo_server.xml`.

## Translation scheme

The Fiducia surface compiles to UPPAAL as follows:

| Fiducia                          | UPPAAL                                                |
|----------------------------------|-------------------------------------------------------|
| `ProtectionDomain p`             | one `<template>` named `P` instantiated as `p = P();` |
| `Chan c : N = p1 -> p2;`         | global `int[0,N] c_buf = 0;` shared variable          |
| `c!` (send)                      | guard `c_buf < N`, update `c_buf++`                   |
| `c?` (recv)                      | guard `c_buf > 0`, update `c_buf--`                   |
| `[b] ρ` external choice          | one outgoing edge per branch with guard `b`           |
| `[impl.foo] ρ` (opaque guard)    | edge with no guard (over-approximation)               |
| `loop ρ`                         | edges return to the `Loop` location                   |
| sequential composition `;`       | intermediate locations between sub-terms              |
| local state                      | template-local `int` declarations (none used here)    |

UPPAAL's native channels are pure rendezvous (capacity 0), so a
buffered Fiducia `Chan c : 2` has to be encoded as a shared counter
rather than a UPPAAL `chan`. This loses send/recv synchronisation
visualisation in the simulator but preserves bounded-asynchronous
semantics for verification.

Opaque internal guards (`impl.has_input`, `impl.dirty`, ...) are
modelled as non-determinism — every branch always fires. This is the
safe over-approximation: any real implementation behaviour is included
in the model, so a property that holds in UPPAAL holds for any
implementation choice.

## Installing UPPAAL

UPPAAL ships as a Java GUI plus the `verifyta` command-line model
checker. Both are in the same archive.

1. Register at <https://uppaal.org/> (free for academic use). After
   registration you'll get a download link for the latest 5.x release.
2. Extract the archive somewhere — say `~/uppaal/`.
3. Add it to your `PATH`:
   ```sh
   export PATH="$HOME/uppaal/bin-Linux:$PATH"     # or bin-Darwin / bin-Windows
   ```
4. Sanity check:
   ```sh
   verifyta --help
   ```

A Java runtime (JDK 17+) is required for the GUI.

## Running the GUI

```sh
uppaal echo_server.xml &
```

Three tabs along the top:

- **Editor.** Browse the six templates by clicking their names in the
  left sidebar (`Device`, `EthDriver`, `VirtRx`, `VirtTx`, `Copy`,
  `Client`). Locations and edges are laid out by hand; you can drag
  them.
- **Simulator.** Step the system one transition at a time. The
  "Process" pane shows each PD's current location; the "Variables"
  pane shows every channel buffer counter. Pick an enabled transition
  from the bottom panel to fire it. Useful for sanity-checking a
  trace: does an `irq_rx` arrival drain through the pipeline to a
  `client_tx` send?
- **Verifier.** Holds the queries from `echo_server.q` (also embedded
  in the XML's `<queries>` block). Click each "Check" button.

## Running on the command line

```sh
cd uppaal/
verifyta -q echo_server.xml echo_server.q
```

Useful flags:

| Flag                  | What it does                                                  |
|-----------------------|---------------------------------------------------------------|
| `-q`                  | quiet — only print Q answers, not progress                    |
| `-t0` / `-t1` / `-t2` | trace level: shortest / fastest / no trace (default: -t2)     |
| `-s`                  | print verification statistics (states explored, time, memory) |
| `-u`                  | print summary of unique state space                           |
| `-o0`                 | depth-first search (default `-o1` is breadth-first)           |
| `-S0` / `-S1` / `-S2` | state-space reduction: none / conservative / aggressive       |
| `-X`                  | exhaustive even when a counter-example is found               |

For quick iteration:
```sh
verifyta -s -t0 echo_server.xml echo_server.q
```

## What you can check

The five queries in `echo_server.q` cover the full menu:

### Q1. Deadlock-freedom (the headline property)

```
A[] not deadlock
```

The Fiducia/CoreFi pitch: **the type-checker establishes this by Wf1 +
Wf2 + Wf3 alone, parametric in all program-level choices** (queue
sizes, branch guards, etc.). UPPAAL exhaustively re-checks it for the
*one* finite instance with `QUEUE_CAPACITY=2`. Both should answer "yes".

If you ever break the model — e.g. drop the `[else] skip` branch from
`eth_driver.xml`'s `irq_tx` handling so the dirty branch is mandatory
— this query will turn up a deadlock trace and the simulator's
"Concrete Trace" tab will replay it step by step. Try it.

### Q2. Reachability

```
E<> client_tx_buf > 0
```

A sanity check: the system can actually transmit. Without it Q1 is
suspicious — a model that does literally nothing is trivially
deadlock-free. Should answer "yes".

### Q3. Cycle-with-bounded-buffers (the Wf2 question)

```
E<> (eth_rx_active_buf == 2 && eth_rx_free_buf == 2)
```

`eth_rx_active` and `eth_rx_free` form a cycle in the channel
dependency graph (`virt_rx ← eth_driver` and `eth_driver ← virt_rx`).
CoreFi Wf2 as currently stated rejects this; the sDDF echo server has
many such pairs. This query shows that the cycle's two queues can
both be saturated *without* deadlock — that is the empirical
justification for FIDUCIA-TODO §3 resolution **R2** (relax Wf2 for
async-bounded cycles) or **R3** (treat each pair as one logical
channel). Should answer "yes".

### Q4. Buffer bounds

```
A[] (eth_rx_active_buf <= 2 && ... && irq_tx_buf <= 1)
```

Trivially true given UPPAAL's `int[0,N]` range types, so this is just
a smoke test: a green tick here proves the int-range guards are doing
their job. Should answer "yes".

### Q5. Liveness (expected to FAIL)

```
irq_rx_buf > 0 --> (eth_rx_active_buf > 0 || ...)
```

"Every RX interrupt eventually causes downstream traffic." UPPAAL has
no built-in process fairness, so it admits runs that starve any
individual PD — `eth_driver` could "never get scheduled" while
`device` keeps firing interrupts. **This is expected to fail.** It is
in the file to make the gap explicit: real liveness needs either
fairness encoded into the model (e.g. round-robin scheduler automaton)
or a different tool (e.g. PRISM with fairness, or NuSMV with LTL +
weak fairness).

## Expected `verifyta` output

For the unmodified model:

```
Verifying formula 1 at /.../echo_server.q:14
 -- Formula is satisfied.
Verifying formula 2 at /.../echo_server.q:19
 -- Formula is satisfied.
Verifying formula 3 at /.../echo_server.q:26
 -- Formula is satisfied.
Verifying formula 4 at /.../echo_server.q:31
 -- Formula is satisfied.
Verifying formula 5 at /.../echo_server.q:43
 -- Formula is NOT satisfied.
```

Q1–Q4 pass, Q5 fails (by design — see above).

State-space size with `-s` is small: roughly a few thousand states for
this model on a laptop, well under a second of wall time.

## Beyond this folder

When `fic --emit=uppaal` is implemented (FIDUCIA-TODO §5), it will
produce an `.xml` of this shape automatically from the `.fi` /
`.fis` sources. The hand-translation here is the acceptance test:
the generated XML for the same input should be functionally equivalent
to `echo_server.xml` (same templates, same guards, same answers from
`verifyta`).

## Cross-checking against SPIN

The same model can also be checked in SPIN by the upcoming
`fic --emit=promela`. The intended cross-check is structural overlap
with `~/GIT/GitHub/au-ts/sddf/examples/echo_server/models/*.pml`,
which verify the **suppression protocol** below the Chan abstraction
(`flag` + 1-bit notifications + queue head/tail bookkeeping). The
two layers compose:

- SPIN proves: *for every implementation of the suppression protocol
  on shared-memory queues, neighbour notifications never deadlock*.
- UPPAAL/Fiducia proves (via this XML): *given any deadlock-free
  channel primitive — including the one SPIN just verified — the
  application-layer composition of these six PDs has no deadlock*.

See [../FIDUCIA-TODO.md §7](../FIDUCIA-TODO.md) for the full layered
verification story.
