# Model Checking Echo Server: Uppaal vs. Spin vs. Fiducia
Echo server is an important example of demonstrating the network subsystem in Lios OS, which echos back UDP and TCP traffic received on pre-configured ports. The network subsystem is shared between multiple clients, where the network signling protocol ensures the delivery of network data correctly and safety. Spin model checker was used to check the correctness of the signling protocal design and ensures the protocol design is deadlock free. However, the model is manually built and checked to make sure it is consistent with the implementation, and also suffer from state space explosion problem. In this project, Fiducia would try to combat both problem. Since the chosen model checker backend is Uppaal, we start with a manually built Uppaal model as the reference model, and manually compare with the exisiting spin model for consistency, before we move on the automated process.

## Project Setup
1. [Echo Server Documentation and Codebase](https://github.com/au-ts/sddf/tree/main/examples/echo_server)
2. [Network Signling Protocol](https://github.com/au-ts/sddf/blob/main/docs/network/network.md#network-signalling-protocol)
3. [sDDF Signaling Protocol](https://github.com/au-ts/sddf/blob/main/docs/developing.md#signalling-protocol)
4. Spin Model of Signaling Protocol: vendored at [`spin/`](spin/), snapshotted from [au-ts/sddf@5f5b7a1](https://github.com/au-ts/sddf/tree/5f5b7a132ae62b85c17e592c6cfb80f45c4287fd/examples/echo_server/models) (2026-07-01) — see upstream for the live version
5. [Using Model Checking to Develop and Verify Inter-Component Signalling Protocols — Courtney Darville](https://www.youtube.com/watch?v=4ESGgf80lcg)

### Tools Used
1. [Uppaal Model Checker](https://uppaal.org/)
2. [Spin Tool](https://github.com/nimble-code/Spin)

Installation and usage instructions for both: [mc_cheatsheet.md](mc_cheatsheet.md).

## What you can check

[`uppaal/echo_server.xml`](uppaal/echo_server.xml) is the current UPPAAL
model — one growing model built up template by template (`Client`, `Copy`,
`Tx_virt`, `Driver` exist so far; `Rx_virt` doesn't yet), all composed
together in one `system` line, rather than a `#define`-selected family of
isolated sub-models the way `echo_server.pml`'s `-DMODEL_*` flags work (see
[Spin/Uppaal models to components](#spinuppaal-models-to-components) below
for how the two approaches line up). An earlier sketch,
`echo_server_signalling.xml`, planned four queries (`Q1`-`Q4` below) against
made-up placeholder variable names (`tx_client_active`, `rx_eth_active`,
`N_CLI`) before this incremental build started; it was deleted in `cd3002a`
("clean up stale uppaal model") along with two sibling files, superseded
entirely by `echo_server.xml`. The queries below use that file's actual
declarations (`free[]`/`active[]` indexed via `get_id_*` helpers, `CAP`,
`N`) and are marked implemented / not yet written accordingly.

### Q1. Deadlock-freedom (tx path) — implemented

`Client` sends once at boot with no repeat-send loop, so the tx path
(`Client` ↔ `Tx_virt` ↔ `Driver`) is expected to quiesce once that one
packet round-trips home — a plain `A[] not deadlock` would flag that
success state as a bug (see [code_comprehension/echo_server_audit.md](code_comprehension/echo_server_audit.md)
for the full writeup). Current query instead only rules out a *bad*
deadlock — one with a buffer lost or stuck mid-flight:

```
A[] deadlock imply (forall (c:int[0,N-1]) size(free[Tx_virt.tx_cli[c]]) == CAP)
```

Passes as of this writing. `Rx_virt` doesn't exist yet, so this covers the
tx path only, not the full system.

### Q2. Reachability — not yet written

The system can actually transmit a packet — e.g. something like
`E<> !isEmpty(Driver.hw_tx)` (a buffer made it as far as the abstracted
hardware ring).

### Q3. Cycle-with-bounded-buffers (Wf2) — blocked on `Rx_virt`

The RX active/free queues can both fill without deadlocking. Needs the RX
path built out (`Rx_virt` template) before it's expressible.

### Q4. Buffer bounds — not yet written, but already true by construction

No queue ever exceeds its declared capacity. The `queue` type's `enqueue()`
already no-ops when `isFull()` (see the global `<declaration>`), so this
holds structurally rather than needing its own query — worth adding anyway
as an explicit, independently-checked invariant:
`A[] forall (q:int[0,2+3*N-1]) size(free[q]) <= CAP && size(active[q]) <= CAP`.

### Conservation invariant — not yet written; motivated by a real bug

Total buffers conserved at `CAP*N`, cycling between a client's own queues,
`Tx_virt`'s shared driver-facing pair, and (once `Driver` submits to
hardware) `Driver`'s internal `hw_tx`/`hw_rx` rings — e.g. for tx:
`A[] forall (c:int[0,N-1]) size(active[Tx_virt.tx_cli[c]]) + size(free[Tx_virt.tx_cli[c]])
+ size(active[Driver.drv_tx]) + size(free[Driver.drv_tx]) + size(Driver.hw_tx) == CAP`
(summed correctly, this is `CAP*N` — written per-client above only because
`drv_tx` is shared). This is exactly the invariant a modelling mistake broke
during `Driver`'s construction — see
[code_comprehension/echo_server_notes.md](code_comprehension/echo_server_notes.md)
§6 — caught by `verifyta`'s own counterexample at the time, not by this
query (which didn't exist yet); adding it now would make that class of bug
fail fast instead.

## Model to Implementation Correspondance

Each Promela model in this directory abstracts the **signalling protocol**
(queue head/tail bookkeeping, `notify`/signal-on-transfer decisions) of a
neighbouring pair (or triple) of networking components in the echo server
system, as built for `qemu_virt_aarch64`. This table maps each model to the
C source it corresponds to.

Unlike Spin's `#define`-selected sub-models, `echo_server.xml` composes
every template it has into one `system` line — there's no separate
"isolated per-component" UPPAAL config to point at. What varies between
checks is which *query* is asked, not which templates are loaded. The
closest correspondence today is scope-based: the tx-path deadlock query
(Q1 above) exercises exactly the same three components as Spin's
`MODEL_VIRT_TX` (`client0`, `virt tx`, `eth driver`) — see the table below.

### Components

| Component | C implementation | Key functions |
|---|---|---|
| `eth driver` | [drivers/network/virtio/common/ethernet.c](/drivers/network/virtio/common/ethernet.c) | `notified()` ([:457](/drivers/network/virtio/common/ethernet.c#L457)), `init()` ([:411](/drivers/network/virtio/common/ethernet.c#L411)); RX signal to virt_rx at [:189-191](/drivers/network/virtio/common/ethernet.c#L189-L191), TX signal to virt_tx at [:289-291](/drivers/network/virtio/common/ethernet.c#L289-L291) |
| `virt rx` | [network/components/virt_rx.c](/network/components/virt_rx.c) | `notified()` ([:178](/network/components/virt_rx.c#L178)), `init()` ([:184](/network/components/virt_rx.c#L184)); per-client notify at [:123-125](/network/components/virt_rx.c#L123-L125), notify-driver-free at [:171](/network/components/virt_rx.c#L171) |
| `virt tx` | [network/components/virt_tx.c](/network/components/virt_tx.c) | `notified()` ([:132](/network/components/virt_tx.c#L132)), `init()` ([:138](/network/components/virt_tx.c#L138)); notify-driver-active at [:89](/network/components/virt_tx.c#L89), per-client notify at [:125-127](/network/components/virt_tx.c#L125-L127) |
| `copy` | [network/components/copy.c](/network/components/copy.c) | `notified()` ([:92](/network/components/copy.c#L92)), `init()` ([:97](/network/components/copy.c#L97)); notify-client at [:81-83](/network/components/copy.c#L81-L83), notify-virt(free) at [:86](/network/components/copy.c#L86) |
| `client` | [examples/echo_server/echo.c](/examples/echo_server/echo.c) | `notified()` ([:82](/examples/echo_server/echo.c#L82)), `init()` ([:59](/examples/echo_server/echo.c#L59)) |

### Spin/Uppaal models to components

Components modelled reference the rows in the [Components](#components) table above.

| Spin model | Uppaal counterpart | Components modelled |
|---|---|---|
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_DRIVER` | *(none yet — needs `Rx_virt`)* | `virt tx`, `virt rx`, `eth driver`, device |
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_VIRT_RX` | *(none yet — needs `Rx_virt`)* | copy0, `virt rx`, `eth driver` (1 client — see note below) |
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_VIRT_TX` | [`echo_server.xml`](uppaal/echo_server.xml)'s Q1 (tx-path deadlock-freedom) | client0, `virt tx`, `eth driver` |
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_COPY` | *(none yet — needs `Rx_virt`)* | `client`, `copy`, `virt rx` |
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_CLIENT` | *(partial — `Client`+`Copy`+`Tx_virt` templates exist, but `Copy`'s rx-facing side is unfed with no `Rx_virt` to drive it)* | `client`, `copy`, `virt tx` |
| [`echo_server.pml`](spin/echo_server.pml) *(no flag, `MODEL_FULL`)* | *(none yet)* | `client`, `copy`, `virt tx`, `virt rx`, `eth driver`, device — full-system composition of all rows above; currently fails, see [spin/README.md](spin/README.md#model_full--new-coverage-currently-fails) and [#290](https://github.com/fiducia-lang/fic/issues/290) |

`MODEL_VIRT_RX` only ever verifies **one** client (`copy0`). The original
`virt_rx/RxOnly.pml` has a second, `copy1`, fully written out but entirely
commented out — its own header comment explains why: `// - Impossible to
verify two clients simultaneously in exhaustive mode` (state-space
explosion). A 2-client experiment was tried anyway — see [Additional
experiments](#additional-experiments) below.

## Notes

- All signal decisions in the C code funnel through `net_require_signal_active()`
  / `net_require_signal_free()` (defined in the shared queue library), which
  is exactly the condition the models check before transitioning on a
  `notification` channel — this is the piece of logic the models exist to
  verify is deadlock-free.
- The system-wide `<channel>` graph in
  [`build/echo_server.system`](build/echo_server.system) is the concrete
  instantiation of the same neighbour relationships the models abstract
  (e.g. `ethernet_driver` &harr; `net_virt_rx`/`net_virt_tx` &harr;
  `client*_net_copier` &harr; `client*`).
- `eth_driver.elf` is built from `drivers/network/virtio/mmio` +
  `drivers/network/virtio/common` for this board (`qemu_virt_aarch64`); other
  boards substitute a different driver directory under `drivers/network/`,
  but the signalling protocol — and thus the `driver/RxTx-SetLoop.pml` model
  — is shared across all of them via the common queue library.


## Compare with SPIN

### Deadlock-freedom

All 5 configs below are now one file, [`spin/echo_server.pml`](spin/echo_server.pml),
selected via `-DMODEL_*`. See [spin/README.md](spin/README.md) for exact
commands and the full conformance breakdown — Table 1 there covers the 4
configs verified with a plain deterministic/exact search (`MODEL_CLIENT`,
`MODEL_COPY`, `MODEL_VIRT_RX`, `MODEL_VIRT_TX`), all now confirmed **exact**
matches against their original file (same state-vector width, same DFS
depth, same total states stored — not just "close"). Table 2 covers
`MODEL_DRIVER` and `MODEL_FULL`, which need `-DBITSTATE` (a probabilistic
technique) because their state spaces are too large for exact search to
finish in practical time/memory on this machine.

| Model                     | Result      | States (merged = original) | Memory (merged / original) | Speed (merged / original) |
|---------------------------|-------------|--------|--------|-------|
| `-DMODEL_COPY`            | pass, exact match | 9,375,030 | 1,431 / 1,431 MiB | 5.5 / 5.9 s |
| `-DMODEL_VIRT_TX` (1 client) | pass, exact match | 9,289,340 | 1,469 / 1,469 MiB | 5.2 / 5.2 s |
| `-DMODEL_CLIENT`          | pass, exact match | 48,706,577 | 9,053 / 10,299 MiB | 39.4 / 38.4 s |
| `-DMODEL_VIRT_RX` (1 client) | pass, exact match | 71,518,735 | 9,516 / 11,804 MiB | 60.9 / 59.2 s |
| `-DMODEL_DRIVER` (BITSTATE) | pass (both, this run) | 74,462,202 | 11,042 / 11,800 MiB | 76.4 / 74.1 s |
| *(no flag)* `MODEL_FULL` (new, BITSTATE) | **fail — invalid end state** | 241 (at fail; no original) | 6,885 / n/a | 0.8 s / n/a |

Components modelled per config are in the [Spin/Uppaal models to
components](#spinuppaal-models-to-components) table above — not repeated
here. Memory is peak resident set size (`/usr/bin/time -l`'s `maximum
resident set size`), speed is wall-clock (`real`); both sides freshly
measured on this run, checked out from `main` for the "original" column
(the 5 per-file models still exist there — this PR only removes them from
`main`, it hasn't merged yet).

The two bigger models (`CLIENT`, `VIRT_RX`) are noticeably **more**
memory-efficient in the merged file than in their originals (−12% / −19%)
despite exploring the exact same states — the gap's rough size matches
the POR-disabled cost measured in [spin/README.md](spin/README.md)'s
Space-reduction technique comparison, so a plausible
(not yet confirmed) explanation is that the merged file's `#ifdef`
structure interacts differently with Spin's static POR-eligibility
analysis than the originals' plain, unconditional source, even though the
selected branch's runtime behavior is identical. Speed is a wash across
every row (differences are within the same `-DBITSTATE` run-to-run noise
[spin/README.md](spin/README.md) documents for `MODEL_DRIVER`).

`MODEL_DRIVER`'s separate RX-path-only / TX-path-only splits (previously
0.24 s / 0.15 s, via manually commenting out lines in the old `driver/RxTx.pml`)
aren't reproduced by the merged model's flags — `MODEL_DRIVER` now always
verifies the whole driver (both paths) together. `MODEL_FULL`'s failure is
new coverage this merge introduces, not a regression in any of the 5
passing rows above — see [#290](https://github.com/fiducia-lang/fic/issues/290).

### Full-system deadlock-freedom (all 6 templates vs. Spin's `MODEL_FULL`)

`Rx_virt` and `Device` templates now exist, so `echo_server.xml`'s `system`
line composes all 6 components at once (`Client`, `Copy`, `Tx_virt`,
`Driver`, `Rx_virt`, `Device`) — the same scope as Spin's `MODEL_FULL` (no
flag). `Client` is also now an infinite sender (resends any time a buffer
returns, mirroring `MODEL_VIRT_TX`'s `CLIENT0`,
[spin/echo_server.pml:236-288](spin/echo_server.pml)), so plain
`A[] not deadlock` is meaningful here too, unlike Q1's tx-path-only
`deadlock imply (...)` phrasing above — there's no legitimate "done" state
to exclude any more.

**There is no valid Spin `MODEL_FULL` number to compare against.** Its own
exhaustive and `-DBITSTATE` runs both fail immediately — an invalid end
state at depth 239, 241 states stored — from a real, already-tracked
protocol-desync bug between `CLIENT` and `COPY` at full detail
([#290](https://github.com/fiducia-lang/fic/issues/290),
[spin/README.md](spin/README.md#model_full--new-coverage-currently-fails)).
Confirmed this still holds rather than assuming it (2026-08-13): fresh
`spin -a && cc -O2 -o pan pan.c && ./pan -m1000000000` on this environment
reproduces the identical failure. Forcing past it with `-E` (ignore invalid
end states, to see what's reachable beyond it) isn't a meaningful reference
either — it only explores states reachable via the already-known-buggy
interaction, not the intended protocol's real reachable set; that run was
killed at ~61M states / ~69 GiB resident and still climbing before it could
finish, and shouldn't be read as "Spin's true `MODEL_FULL` state count."

The closest comparably-scoped Spin config that *does* produce a real number
is `MODEL_DRIVER` (`ETH`+`DEV` at full detail, the other four abstracted to
`stored`-counter stand-ins) — and it needed `-DBITSTATE` to get one at all:
plain exact search was tried and killed after 100+ CPU-minutes, "climbing
past several GB of resident memory with no end in sight"
([spin/README.md](spin/README.md#table-2--advancedapproximate-techniques--dbitstate--dsafety)).
`-DBITSTATE` reports 74,462,202 states stored (Table 2 above). So even
Spin's own authors concluded a full-detail, multi-component composition of
this signalling protocol isn't exactly-verifiable in practical time/memory
on this environment — the difficulty isn't specific to Uppaal.

Uppaal side, `A[] not deadlock` over all 6 templates, tracked across this
session's `Device`/hw-ring design iterations (see
[code_comprehension/code_reading_driver.md](code_comprehension/code_reading_driver.md)'s
"How the Uppaal model handles this" for what each design means) and the
`Notify(id)` fix:

| Design (Uppaal `Device`/hw-ring modelling) | `Notify(id)` | States | Result |
|---|---|---|---|
| transfer-based `hw_tx`/`hw_rx` → `hw_tx_used`/`hw_rx_used` (conservation-safe) | old (blocking) | ~2.3M | fails — known blocking-relay deadlock |
| bare IRQ pulse, `Device` fabricates directly into `free[drv_tx]`/`active[drv_rx]` (conservation deliberately broken — see `echo_server.xml`'s global `<declaration>`) | old (blocking) | 20,176,543 | fails — same known issue |
| same bare-IRQ design | new (non-blocking) | 69,000,000+ (killed, still climbing) | killed — ~10 GiB RSS and rising, not a completed result |
| restored transfer-based `hw_tx`/`hw_rx` (conservation-safe again) | new (non-blocking) | 20,400,000+ as of writing, still running | in progress |

Two things worth flagging about this table, not just the numbers:

1. **The non-blocking `Notify(id)` fix, on its own, is the dominant growth
   factor** — going from old to new notify semantics on the *same*
   bare-IRQ design took a completed 20.2M-state run to a 69M+-and-climbing
   one killed for memory safety. The old blocking relay's "must forward
   before accepting another notify" behaviour was inadvertently pruning a
   large fraction of interleavings, not just fixing a false deadlock.
2. **Restoring the conservation-safe `hw_tx`/`hw_rx` design (this session's
   last change) brings growth back down substantially** relative to the
   bare-IRQ + non-blocking combination, even though it's not yet a
   completed number — 20.4M states after 17 minutes / 8.7 GiB resident,
   vs. 69M+/~10 GiB in a comparable window for the bare-IRQ design. Matches
   the reasoning in `212eb3a`'s own commit message: decoupling `Device`'s
   fabrication from `Driver`'s submission turns two
   previously-correlated counters into independent ones, multiplying
   reachable joint states — restoring the correlation shrinks the space
   back down.

**`CAP`/`N` alignment, not yet done.** Spin's model uses `QUEUE_CAPACITY =
2` ([spin/echo_server.pml:42](spin/echo_server.pml)) and a single,
non-parameterized client (`CLIENT_NUM` was removed — see Table 1's fix #1
above); `echo_server.xml` currently uses `CAP = 3`, `N = 1`. `N` already
matches; `CAP` doesn't. Worth changing `CAP` to `2` both to make any future
size comparison apples-to-apples and because it should shrink Uppaal's own
state space too (fewer head/tail representations per queue, fewer
conservation-island compositions) — not yet done as of this writing.

### Additional experiments

Exploratory follow-ups beyond the core conformance table above — not
needed to verify the merge itself, but useful data gathered while
answering review questions.

| Experiment | Technique | States | Depth reached | Memory | Speed | Result |
|---|---|---|---|---|---|---|
| `MODEL_FULL` retry, no `-DBITSTATE` | exact search | 241 | 239 (fail) | ~130 MiB (at `-m1000`) | 0 s | **fail — invalid end state**, identical to the `-DBITSTATE` run above |
| 2-client `VIRT_RX` (`copy0`+`copy1`) | `-DBITSTATE` | 77,706,495 | 34,666,777 | 9,043 MiB (peak RSS) | 71–72 s | **pass, 0 errors** |

**`MODEL_FULL` retry.** Confirms the failure is a genuine, deterministic
protocol violation, not a `-DBITSTATE` hash-collision artifact, and that
the model was never actually memory-constrained (the 6,885 MiB in the
Deadlock-freedom table above is almost entirely unneeded DFS-stack
pre-allocation). Full writeup: [#290](https://github.com/fiducia-lang/fic/issues/290#issuecomment-5098704563).

**2-client `VIRT_RX`.** The original `virt_rx/RxOnly.pml`'s header only
rules out *exhaustive* verification of the 2-client case (`copy0`+`copy1`)
— it doesn't say the case is untestable outright, so it was worth trying
with a different technique. Confirmed the exhaustive claim directly first:
uncommented `copy1` exactly as already written (`CLIENT_NUM 2`, no logic
changes), and even at a shallow `-m10000` depth cap, plain exact search hit
~39M states and ~3.9 GiB in 30 seconds with memory still climbing, no sign
of converging. Switched to `-DBITSTATE` (fixed-size hash table, bounded
memory regardless of true state-space size) instead, and it **passes with
0 errors** — reproduced identically across two independent fresh
`spin`/`gcc` runs (same state count, same depth, same 0 errors; this
particular model+seed combination happens to be stable, unlike the
hash-collision variance seen elsewhere in this doc for `MODEL_DRIVER`).
Caveat: `-DBITSTATE` is probabilistic — a hash collision could in
principle hide a violation — so this is meaningfully weaker evidence than
the bit-for-bit exact results in the Deadlock-freedom table, and doesn't
retroactively make the exhaustive claim wrong (exhaustive genuinely wasn't,
and still isn't, viable here). But it's the first time the 2-client case
has been checked *at all*, and it found nothing.

Also tried Spin's space-reduction techniques (POR, state-vector
compression, and an aggressive-POR variant for `MODEL_DRIVER`) against
these models — moved to [spin/README.md](spin/README.md) alongside the
rest of the technique-level detail, rather than duplicated here.

| Checker | Model | Result | States | Memory | Speed |
|---------|-------|--------|--------|--------|-------|
| UPPAAL | `echo_server.xml` Q1 (tx path: `Client`+`Tx_virt`+`Driver`, same scope as `MODEL_VIRT_TX`) | pass | not reported by this `verifyta` build in this mode | 21 MiB peak RSS | 0.07 s |

Scope differs slightly from the Spin row above it, not just the checker:
Spin's `CLIENT` under `MODEL_VIRT_TX` is a perpetual traffic generator (an
unconditional `do::skip->...od` that re-sends up to `QUEUE_CAPACITY`
packets any time a buffer returns, `spin/echo_server.pml:236-288`), so
plain `A[] not deadlock`-equivalent checking (Spin's default invalid-end-state
detection, no explicit query needed) is meaningful there — the model has no
legitimate "done" state to exclude. Our `Client` instead sends exactly once
at boot, matching real `echo.c` literally, so it *can* legitimately finish —
hence Q1's `deadlock imply (...)` phrasing above rather than a bare
`A[] not deadlock`. Worth resolving before treating the two as directly
comparable results (see the next section).

The last five SPIN models (`client`, `copy`, `driver`) have no UPPAAL
counterpart yet — blocked on `Rx_virt`, per the table above.

### Reachability (Q2)

Not yet written — see [Q2](#q2-reachability--not-yet-written) above.

No SPIN equivalent — the SPIN models check deadlock-freedom only.

### Cycle-with-bounded-buffers / Wf2 (Q3)

Not yet written, blocked on `Rx_virt` — see
[Q3](#q3-cycle-with-bounded-buffers-wf2--blocked-on-rx_virt) above.

No SPIN equivalent.

### Buffer bounds (Q4)

Not yet written (already true by construction) — see
[Q4](#q4-buffer-bounds--not-yet-written-but-already-true-by-construction) above.

No SPIN equivalent.

### Conservation invariant

Not yet written — see
[Conservation invariant](#conservation-invariant--not-yet-written-motivated-by-a-real-bug)
above.

No SPIN equivalent.

