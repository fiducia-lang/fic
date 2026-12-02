# Model Checking Echo Server: Uppaal vs. Spin vs. NuSMV vs. TLA+

The echo server's network subsystem is shared between multiple clients; a
signalling protocol (queue head/tail bookkeeping, notify-on-transfer
decisions) ensures data is delivered correctly and deadlock-free. This
directory model-checks that protocol across four tools, using
[`uppaal/echo_server.xml`](uppaal/echo_server.xml) as the reference model
and translating it into each other tool directly from the XML (not from
another tool's translation — see each tool's own README for why that
distinction has mattered in practice).

New to this system? Start with
[`code_comprehension/echo_server.md`](code_comprehension/echo_server.md)
for the cross-PD architecture (client/copy/virt_rx/virt_tx/driver, the
queue layout, the diagram) before diving into any one tool's model.

## Project setup

1. [Echo Server Documentation and Codebase](https://github.com/au-ts/sddf/tree/main/examples/echo_server)
2. [Network Signalling Protocol](https://github.com/au-ts/sddf/blob/main/docs/network/network.md#network-signalling-protocol)
3. [sDDF Signalling Protocol](https://github.com/au-ts/sddf/blob/main/docs/developing.md#signalling-protocol)
4. Spin model of the signalling protocol: merged into one file at [`spin/`](spin/), derived from [au-ts/sddf@5f5b7a1](https://github.com/au-ts/sddf/tree/5f5b7a132ae62b85c17e592c6cfb80f45c4287fd/examples/echo_server/models) (2026-07-01) — see upstream for the live version
5. [Using Model Checking to Develop and Verify Inter-Component Signalling Protocols — Courtney Darville](https://www.youtube.com/watch?v=4ESGgf80lcg)

## Tools and where their work lives

| Tool | Directory | What it covers |
|---|---|---|
| Uppaal | [`uppaal/`](uppaal/README.md) | Reference model — all 6 templates (`Client`, `Copy`, `Tx_virt`, `Driver`, `Rx_virt`, `Device`); tx-path deadlock-freedom and buffer-conservation queries at `N=1` |
| Spin (vendored) | [`spin/`](spin/README.md) | Conformance check of a merged model against the 5 original per-component files (upstream, not kept here); `-DBITSTATE` experiments on the two components too large for exact search |
| Spin (tx-path) | [`spin-updated/`](spin-updated/README.md) | A from-Uppaal tx-path translation (`Client`/`Tx_virt`/`Driver`/`Device`) — built, then verification abandoned (see below) |
| NuSMV | [`nusmv/`](nusmv/README.md) | Symbolic (BDD-based) translation of the tx-path model, directly from Uppaal |
| TLA+/PlusCal | [`tla/`](tla/README.md) | Explicit-state (TLC) translation of the tx-path model, directly from Uppaal, single- and two-client |
| PINS/LTSmin | [`PINS/`](PINS/README.md) | Cross-tool checking via LTSmin's common backend — SpinS (Promela front-end) built and run; Uppaal front-end (`opaal`) blocked, see below |

Installation and usage instructions: [mc_cheatsheet.md](mc_cheatsheet.md)
(Uppaal, Spin); each tool's own README for NuSMV/TLA+/LTSmin, which aren't
covered there.

## What's verified, by scope

### Properties checked: Q1 (deadlock-freedom) and Q2 (buffer conservation)

Every tx-path model in the table below is checked against the same two
properties, regardless of tool:

- **Q1 — deadlock-freedom.** *The system can never get stuck.* Whatever
  sequence of sends, completions, and notifications occurs, at least one
  process always has something it can still legally do. This is the
  property the whole exercise is actually about — Uppaal's `A[] not
  deadlock`, Spin's default invalid-end-state check, NuSMV's
  `SPEC AG !deadlock_state`, and TLC's default check are all the same
  question asked in each tool's own idiom.
- **Q2 — buffer conservation.** *No buffer is ever silently created or
  destroyed.* 

  1. **Client↔Copy queue invariant** (per client, self-contained — no
     shared pool crosses this boundary). *Every buffer a client has handed
     to its own `Copy` process is either still with `Copy` or already back
     with the client — never both, never neither, and never with someone
     else's `Copy`.* Since this pool is never shared across clients, the
     count for client `c` alone must always equal `CAP` on its own:
     ```
     A[] ((forall (c : int[0,N-1]) !Copiers(c).Init) imply
          (forall (c : int[0,N-1]) (size(free[2+2*N+c]) + size(active[2+2*N+c]) == CAP)))
     ```

  2. **Tx-path invariant** (shared driver↔`Tx_virt` pool, the buffer in
     flight through the modelled hardware, every client's own tx pool).
     *A buffer submitted for sending is always somewhere along this one
     path — queued at a client, pooled at the shared driver hand-off, or
     in flight through the modelled hardware ring — never duplicated,
     never dropped.* Summing every queue on that path should therefore
     always total the same fixed amount, `N*CAP` (every client's own
     `CAP`-sized budget, added up):
     ```
     A[] ((forall (c : int[0,N-1]) !Clients(c).Init) imply
          (size(free[0]) + size(active[0]) + size(hw_tx) + size(hw_tx_used) +
           (sum (c : int[0,N-1]) (size(free[2+c]) + size(active[2+c]))) == N*CAP))
     ```
  3. **Rx-path invariant** (shared driver↔`Rx_virt` pool, the buffer in
     flight through the modelled hardware, every client's own rx-copy
     pool). *Same idea as the tx-path invariant, but for incoming
     traffic: a buffer is always somewhere along the receive path —
     pooled at the shared driver hand-off, in flight through the hardware
     ring, or queued waiting for a copy to a client — never duplicated,
     never dropped.* The target is `CAP`, not `N*CAP` here: unlike the tx
     side, the driver doesn't hold `N` separate per-client pools on the
     receive path, just one shared incoming pool that fans out to `N`
     copiers:
     ```
     A[] ((!Rx_virt.Init && !Driver.Init && (forall (c : int[0,N-1]) !Copiers(c).Init)) imply
          (size(free[1]) + size(active[1]) + size(hw_rx) + size(hw_rx_used) +
           (sum (c : int[0,N-1]) (size(free[2+N+c]) + size(active[2+N+c]))) == CAP))
     ```

  Note: Index scheme throughout (this model's own
  canonical one, not a per-template reference): `free[0]`/`active[0]` =
  shared driver↔`Tx_virt` pool, `free[1]`/`active[1]` = shared
  driver↔`Rx_virt` pool, `free[2+c]`/`active[2+c]` = client `c`'s own tx
  pool, `free[2+N+c]`/`active[2+N+c]` = client `c`'s own rx-copy pool,
  `free[2+2*N+c]`/`active[2+2*N+c]` = client `c`'s own copy↔client pool.
  
  Uppaal checks each as its own separate `INVARSPEC`-style query (so each
  gets its own state count, where one exists); NuSMV and TLA+/TLC —
  tx-path only, so far, hence query 2 above — check conservation as an
  invariant alongside deadlock-freedom in the same search (one combined
  result, not two).

Each tool's own README has the full detail.

### Tx path, single client (`N=1`, `CAP=2`)

Uppaal checks Q1/Q2.2 as two separate queries (separate `verifyta`
invocations, hence two numbers per cell below, `Q1 / Q2`); NuSMV and
TLA+/TLC check both properties together in one combined search, so they
report a single number covering both.

| Tool | States | Memory | Time | Result |
|---|---|---|---|---|
| Uppaal | 7,779,188 / 7,779,188 | 619.6 MB / 620.7 MB | 69.07 s / 46.48 s | **pass / pass** |
| TLA+/TLC | 23,412,374 (combined) | not reported | 3m48s | **pass** |
| NuSMV | n/a (BDD-based — no intermediate count) | ~15 GB resident | ~5.4h CPU | **abandoned**, killed on RAM-safety grounds |
| Spin-new | not recorded | 9 GB resident | not recorded | **abandoned**, unsafe memory risk |

### Tx path, two clients (`N=2`, `CAP=2`)

| Tool | States | Memory | Time | Result |
|---|---|---|---|---|
| Uppaal | — | — | — | **not attempted** |
| TLA+/TLC | 2,260,689,675 (partial) | not reported | ~15h (killed) | **abandoned** — no convergence, RAM-safety kill |


Dashes mean the run was never attempted or never got far enough to report
a number, not that the value is zero.

### Rx path, single client (`N=1`, `CAP=2`)

Uppaal checks three properties for this scope (`Clients`+`Copiers`+
`Driver`+`Rx_virt`+`Device`, the current active `<system>` line): Q1
(deadlock-freedom), Q2.1 (client↔copy queue invariant), and Q2.3 (rx-path
pipeline invariant) — formulas in "What's verified" above. No other tool attempted.

| Property | States | Memory | Time | Result |
|---|---|---|---|---|
| Q1 | not recorded | — | — | **abandoned**, no verdict |
| Q2.1 | 5,810 stored (4,652 explored) | 27 MB | 27 ms | **fails** |
| Q2.3 | 73,855,281 (killed) | ~90 GB virtual (thrashing) | ~186 min CPU | **abandoned**, no verdict |

Q2.1's fail is a real bug, not a modelling error —
[Finding 2b](code_comprehension/echo_server_audit.md#2b-copycs-rx_return-bad-offset-leaks-a-client-buffer).
Q1 and Q2.3 are both open, not resolved either way — both were killed on
the same memory-thrashing grounds as the abandoned NuSMV/Spin tx-path runs
above (resident memory falling while virtual memory balloons, throughput
collapsing from ~170k to single-digit-k states/sec). 

### Rx path, two clients (`N=2`, `CAP=2`)
Not attempted, judged to be intractable.

### Full system (all 6 templates: `Client`, `Copy`, `Tx_virt`, `Driver`, `Rx_virt`, `Device`)
No successful attempts with this directory's full-detail model —
state-space explosion.

There is, however, a successful full-system result on a **hand-built
abstraction**:
[#287](https://github.com/fiducia-lang/fic/pull/287) contributes a
full and an abstract Uppaal model pair, where the abstract model is
verified deadlock-free and satisfies a total-queue-size invariant. That
abstract model is the **auto-optimisation target** for this problem:
when we revisit full-system verification, the benchmark for any
automated model optimisation/abstraction is to start from the
full-detail model here and reproduce an abstraction at least as
tractable as #287's hand-made one — the gap between the two models is
exactly what such an optimiser must close.

## Model Equivalence Attempts

The goal: prove `spin-updated/`'s from-Uppaal tx-path translation is
actually behaviourally equivalent to the Uppaal reference model — not
just visually similar — by routing both through LTSmin's common PINS
backend and comparing the resulting LTSs with a downstream tool like
mCRL2's `ltscompare`. Never completed; only one side of the pipeline was
ever built:

- **Spin → PINS via SpinS** — built and run successfully, but only
  against a stale, pre-`Driver`/`Device`-split tx-path model
  (`PINS/echo_server_tx_single_ltsmin.pml`), never rebuilt to match the
  current `spin-updated/` design once that superseded it. →
  [`PINS/README.md`](PINS/README.md)
- **Uppaal → PINS via `opaal`** — blocked before it starts; the tool
  depends on Bazaar/Launchpad hosting and Python 2, both effectively
  dead. → [`PINS/known_issues.md`](PINS/known_issues.md)

Without the Uppaal side, there's nothing on the other end of
`ltscompare` to bisimulate against — the SpinS build only confirms that
half of the toolchain works, not that the translation itself is correct.


## Component ↔ implementation correspondence

Each model abstracts the **signalling protocol** (queue head/tail
bookkeeping, notify-on-transfer decisions) of a neighbouring pair/triple
of real networking components, as built for `qemu_virt_aarch64`.

| Component | C implementation | Key functions |
|---|---|---|
| `eth driver` | [drivers/network/virtio/common/ethernet.c](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/drivers/network/virtio/common/ethernet.c) | `notified()` ([:457](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/drivers/network/virtio/common/ethernet.c#L457)), `init()` ([:411](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/drivers/network/virtio/common/ethernet.c#L411)) |
| `virt rx` | [network/components/virt_rx.c](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c) | `notified()` ([:178](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L178)), `init()` ([:184](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L184)) |
| `virt tx` | [network/components/virt_tx.c](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c) | `notified()` ([:132](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L132)), `init()` ([:138](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L138)) |
| `copy` | [network/components/copy.c](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c) | `notified()` ([:92](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L92)), `init()` ([:97](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L97)) |
| `client` | [examples/echo_server/echo.c](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/examples/echo_server/echo.c) | `notified()` ([:82](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/examples/echo_server/echo.c#L82)), `init()` ([:59](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/examples/echo_server/echo.c#L59)) |

All signal decisions in the C code funnel through
`net_require_signal_active()`/`net_require_signal_free()` (the shared
queue library) — exactly the condition every model checks before
transitioning on a notify channel. This is the piece of logic every model
in this directory exists to verify is deadlock-free.
