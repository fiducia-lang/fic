# UPPAAL model

See the [parent README](../README.md) for what this model is and where it
fits, and [mc_cheatsheet.md](../mc_cheatsheet.md) for installing and
running UPPAAL (GUI and command line).

## File

One file, [`echo_server.xml`](echo_server.xml) — a single, growing model
built up template by template, all composed together in one `system`
line. Templates so far: `Client`, `Copy`, `Tx_virt`, `Driver`, `Rx_virt`,
`Device`, plus the shared `Notify(id)` relay every inter-PD channel goes
through.

Narrowing scope (which components are checked, queue capacity, client
count) means editing the file directly rather than passing a flag — see
each experiment below for the exact `system` line and `N`/`CAP` values it
used.

**A note on the GUI**: opening/saving `echo_server.xml` in the UPPAAL
desktop app can rewrite unrelated parts of the file (line endings,
location/transition `id` numbers) even for a purely cosmetic edit. Run
`sed -i '' 's/\r$//' echo_server.xml` to normalize line endings before
diffing or editing by hand if the file was touched by the GUI, and
identify locations/transitions by name/content rather than a remembered
`id`, since those can shift.

## Running this model: "plain options" made explicit

Confirmed (see the tx-path experiment below): no special `verifyta` flag
beats the plain defaults for this model, at least up to N=1 scale. Rather
than leave "plain options" vague, here's every default actually in play
for a deadlock-freedom check, pulled directly from `verifyta --help` and
cross-checked against a run's own reported header where possible:

| Setting | Default | What it means here |
|---|---|---|
| `-o`/search order | 0, breadth-first | confirmed directly in output: "Search order is breadth first" |
| `--exploration` | 0, exhaustive/symbolic | not the randomized-heuristics mode |
| `--state-representation` | 1, compact DBM | exact, not bitstate (2) or convex-hull (3) |
| `--discrete-representation` | 0, hashmap with compression | confirmed in output: "Using HashMap + Compress integers" |
| `-S`/statespace-consumption | 1, conservative | 0/2/3 all tested worse or aborted, see below |
| `-n`/extrapolation | 0, automatic | |
| sweep-line, optimiser, symmetry reduction | all **on** | no `UPPAAL_DISABLE_*` env var set |
| `-T`/reuse-statespace | off | irrelevant for a single one-shot check (see the GUI note below for what this is for) |
| `-u`/summary | off | **turn this on explicitly** — it's what gives a clean final state count instead of just a live fluctuating "Load" number; caveated by UPPAAL itself as "incorrect for liveness properties" (fine here — `A[] not deadlock` is a safety property) |

So "plain options" for this model's tx-path deadlock check is literally
just: `verifyta -u echo_server.xml` — nothing else needed, and every
special-cased alternative tried below did worse on at least one axis
(time, memory, or soundness).

## Experiments

### tx path, `N=1` `CAP=2` — deadlock-freedom

**Configuration** — in `echo_server.xml` (the file's active `system` line
is currently the rx path; to reproduce this experiment, activate the
`//Tx Path` line instead):
- Global `<declaration>`, top of the file: `const int N = 1;` /
  `const int CAP = 2;`.
- `<system>` line, just above `<queries>`:
  ```
  system Notifications, Clients, Tx_virt, Driver, Device;
  ```
  (drops both `Rx_virt` and `Copiers` from the full composition — scopes
  the check to the tx path only: `Client` ↔ `Tx_virt` ↔ `Driver` ↔
  `Device`.)
- Every template's initial location is `committed` — forces the init
  sequence to run atomically before any other process can interleave,
  the UPPAAL-native equivalent of what Promela's `priority` was being
  used for elsewhere in this project (see `../PINS/known_issues.md` for
  why that Promela idiom turned out to be risky with SpinS — UPPAAL's
  `committed` has no such tooling gap that we've found).
- Query: `A[] not deadlock` (the first query in [`tx_path.q`](tx_path.q)).

Result: **passes**, exact and sound (`verifyta -u`, default settings —
compact DBM, no approximation):

| Config | Flags | States explored | Time (real) | Resident memory |
|---|---|---|---|---|
| **Exact (default)** | *(none)* | **7,779,188** | 69.07 s | 619.6 MB |
| Bitstate, default table | `--state-representation 2` | 7,511,598 (~3.4% short — real collisions) | 81.74 s | 329 MB |
| Bitstate, 512M table | `--state-representation 2 -H 32` | 7,762,802 (~0.2% short — still incomplete) | 84.79 s | 1.32 GB |

`-u`/`--summary` is what gives the clean `States explored` figure —
without it, `verifyta`'s only progress output is a live, fluctuating
"Load" number (states currently held in memory, not a running total),
not directly usable as a final count.

**Bitstate hashing is not a win here, on any axis.** Both bitstate rows
report `Formula MAY be satisfied` (not `is satisfied` — UPPAAL's own
explicit hedge for an approximate technique) rather than a sound proof,
are slower than the exact run, and the 512M table even uses *more*
resident memory than doing it exactly. Same lesson this project already
learned the hard way with Spin's `-DBITSTATE`: an approximate
state-storage technique only pays off once the exact method is
genuinely intractable, which isn't the case at this scale (~7.8M states
is comfortably within reach of exact verification, unlike e.g. `spin`'s
`MODEL_DRIVER`, see `../spin/README.md`).

Separately tried, against an earlier version of this file (before the
`Copiers`-removal/`committed`-locations changes above, so not directly
comparable to the table): `-S 0/2/3` (memory-reduction level), discrete
vs. compact-DBM representation, depth-first search order, and disabling
symmetry/sweep-line/the general optimiser one at a time. Headline
findings, still true qualitatively: the default optimiser matters a lot
(disabling it cost 8x the time), `-S`/symmetry/sweep-line/search-order
made little difference except depth-first order (`-o 1`), which used
over 3x the peak memory of every other variant for no speed benefit —
worth avoiding, not worth reaching for. `-S 3` ("extreme" memory
reduction) was aborted after 57 minutes, still climbing — clearly the
wrong direction for a model this size.

### tx path, `N=1` `CAP=2` — buffer conservation

A second property, added to check that the tx path never creates or loses
buffers: at every reachable state (once the system has actually started
up), the total number of buffers across every tx-path queue — both
client-owned (`free[2+c]`/`active[2+c]`) and shared (`free[drv_tx]`/
`active[drv_tx]`, plus the modelled hardware TX ring `hw_tx`/`hw_tx_used`)
— equals `N*CAP`, matching the informal claim already in `Tx_virt`'s own
declaration comment ("total system buffers are conserved at CAP\*N"). Four
queries, in [`tx_path.q`](tx_path.q), in order:

1. `A[] not deadlock` — unchanged, see above.
2. Conservation, guarded by `!Tx_virt.Init && !Driver.Init && (forall c)
   !Clients(c).Init` — every relevant process has left its own `Init`
   location. **Passes** (`Formula is satisfied`, all 7,779,188 states).
3. Conservation, same target, guard simplified to just `(forall c)
   !Clients(c).Init` — the `Tx_virt.Init`/`Driver.Init` conjuncts turned
   out to be unnecessary and are dropped here. Also **passes**, identical
   state count. This simplification is good enough to use going forward;
   query 2 is kept alongside it as a cross-check, not because it's a
   better formula.
4. A deliberate counterexample, kept for the lesson it documents rather
   than as a candidate formula: guard is "every relevant queue's
   `capacity != 0`" instead of an `Init`-location check. **Fails**
   (`Formula is NOT satisfied`, violated one transition in). See "A
   queue's capacity going non-zero doesn't mean its owning process is
   done" below for why, and why it looked like a reasonable
   simplification at first.

Getting from a first draft to query 3 took three real bugs, each caught by
either an engine error or a witness trace, not by inspection:

- **A stray, previously-mid-edit array-index bug crashed every query,
  including trivial ones.** `init_tx_virt()`'s loop had briefly become
  `for (c : int[1, N])` instead of `for (c : int[0, N-1])` — at `N=1` that
  writes `tx_cli[1]`/`cli2tx[1]`/`tx2cli[1]` into arrays declared with
  exactly one valid index (`0`), an out-of-bounds write. Because
  `Tx_virt`'s `Init` location is `committed`, `verifyta` has to run this
  code just to compute the very first legal state, before evaluating *any*
  query — so even `A[] true` crashed with `template[1]/declaration:18:
  Index value 1 is out of range`, which briefly looked like a GUI/file-race
  or an engine limitation on querying array-instantiated templates'
  locations (`Clients(c).Init`) before the real cause was found and fixed.
  Once fixed, `Clients(c).Init`-style queries turned out to work fine —
  that suspicion was a red herring caused by this bug's corrupted state,
  not a real `verifyta` restriction.
- **Material implication runs the opposite direction from "skip the check
  before init."** A first draft used *"some queue still uninitialised"* as
  the guard, expecting `guard imply target` to be vacuously true whenever
  the guard held. That's backwards: `P imply Q` is vacuously true when `P`
  is **false**, not when it's true — with `P` = "not yet initialised" true
  at startup and `Q` = "conserved" false there (nothing's been enqueued
  yet), `P imply Q` evaluates to **false**, not true. Fixed by inverting
  the guard to its natural reading, *"everything is initialised"*, as the
  antecedent — see query 2/3 above.
- **A queue's capacity going non-zero doesn't mean its owning process is
  done.** The natural next simplification — check `queue.capacity != 0`
  instead of an `Init`-location predicate — looked equivalent but isn't:
  `init_tx_virt()` (`Tx_virt`'s own, single, atomic `Init` transition)
  redundantly sets not just its own `free[drv_tx]`/`active[drv_tx]`
  capacities but every client's `free[tx_cli[c]]`/`active[tx_cli[c]]`
  capacities too, duplicating what `Client`'s own `init_client()` does.
  So the instant `Tx_virt` alone finishes its `Init`, every capacity this
  guard checks is already non-zero, while `Client(0)` is still sitting at
  `Init` and hasn't called `initQ()` to seed its queue with real content
  yet — the guard reads "done", reality says "not started". Confirmed with
  a witness trace (`verifyta -t 1 -y`): first violation is exactly one
  transition in, `Tx_virt.Init -> Tx_virt.Tx_provide`, before any `Client`
  transition fires. Kept in the file as query 4, specifically so this
  doesn't get rediscovered the hard way twice.

Also fixed along the way: the target sum initially only counted
`free[]`/`active[]` queues and was found incomplete via the same
witness-trace process — once `Driver.Tx_provide` hands a buffer to the
device (draining `active[drv_tx]` into `hw_tx`), that buffer is neither in
any `free[]`/`active[]` queue nor lost, just held by the modelled hardware
until the device returns it via `hw_tx_used`. The target sum now includes
both.

External `.q` files (`verifyta model.xml queries.q`) work fine for ad-hoc
probing once the model itself is valid — the crashes seen earlier in this
investigation were entirely down to the array-index bug above, not a
restriction on external query files.

## GUI memory readings don't match the CLI — architecture, not a bug

The desktop app doesn't invoke the `verifyta` CLI binary at all — it
talks to a separate, persistent `server` process
(`Contents/Resources/uppaal/bin/server`) over local pipes (confirmed: no
network sockets open, `lsof -i` shows nothing for it). That process is
designed to stay alive for the whole GUI session and **reuse the
explored state space across multiple queries** (the same feature
`verifyta -T`/`--reuse-statespace` exposes on the CLI side) — check one
query, tweak something, check another, without re-exploring from
scratch. That's a deliberate, sensible tradeoff for an interactive
session, but it means the GUI's reported memory figure reflects whatever
got cached from earlier queries in the session, not an isolated
measurement of the specific settings just changed — e.g. switching the
bitstate hash-table size from 16M to 512M showed almost no difference in
the GUI (1.58 GB vs 1.556 GB) despite the CLI showing a clear, expected
scaling difference (329 MB vs 1.32 GB) when measured as one-shot,
independent `verifyta` invocations. **Use the CLI for any measurement
meant to isolate one setting's actual cost — the GUI number answers a
different question** ("how much memory has this session accumulated"),
not "how much does this specific setting cost."
