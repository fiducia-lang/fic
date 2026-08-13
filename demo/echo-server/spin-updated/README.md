<!--
    Copyright 2025, UNSW

    SPDX-License-Identifier: BSD-2-Clause
-->

# Spin model, updated: two-client tx path

See the [parent README](../README.md) for what these models are and where
they came from, and [mc_cheatsheet.md](../mc_cheatsheet.md) for installing
and running Spin.

## Why a separate directory from `spin/`

`spin/echo_server.pml` is a merged model whose `MODEL_VIRT_TX` config has a
documented, verified bit-for-bit state-count match against the original
`virt_tx/TxOnly.pml` (see `../spin/README.md`'s Table 1) -- every config in
that file models exactly one client. This directory holds a *new*
capability built on top of that: a genuinely two-client tx path, following
the Uppaal model's `Tx_virt` template (`../uppaal/echo_server.xml`) for the
routing design. Kept as its own file/directory rather than a new `MODEL_*`
branch in the merged file, to keep zero risk to that file's existing
conformance guarantee. See [`investigate.md`](investigate.md) for the full
debugging trail -- several failed approaches (`active [N] proctype`,
`run`-spawned parametrized processes) before landing on the design below.

## File

One file, [`echo_server_tx_multi.pml`](echo_server_tx_multi.pml) -- models
`CLIENT0`, `CLIENT1`, `VIRT_TX`, and an abstracted `ETH` device (same
abstraction level as `spin/echo_server.pml`'s `MODEL_VIRT_TX`: `COPY`/
`VIRT_RX` are out of scope, `ETH` stands in for the real hardware/`DEV`
pair). Deliberately **not** N-parametric -- no arrays, no `#define N`, no
`run`-spawned or array-indexed client processes. Two clients is enough to
expose any cross-client race a third symmetric client would (see
`../code_comprehension/echo_server_audit.md`'s symmetry argument); if a
third client is ever needed, duplicate the `CLIENT2`/`Tx_provide2`/
notify-check pattern the same way `CLIENT1` was added, rather than
reintroducing a loop.

`QUEUE_CAPACITY` (the per-client queue capacity, `CAP` in the Uppaal model)
is a `#define` at the top of the file, meant to be hand-edited, the same
convention `spin/echo_server.pml` and `uppaal/echo_server.xml` both use.

## Commands

| Config | Command | Depth limit | Result |
|---|---|---|---|
| Exact search | `spin -a echo_server_tx_multi.pml && gcc -O2 -o pan pan.c && ./pan -m50000000` | 5e7 | Does not converge in practical time/memory -- see below |
| `-DBITSTATE` | `spin -a echo_server_tx_multi.pml && gcc -O2 -DBITSTATE -o pan pan.c && ./pan -m100000000` | 1e8 | **Passes**, 0 errors |

## Results

Exact search was killed after climbing past 82M states / 11GB memory in
~100s with no sign of converging (`Depth` pinned at the `-m` cap, discovery
rate declining only gradually, not the sharp drop that signals genuine
convergence). This is the same category of wall `spin/echo_server.pml`'s
own `MODEL_VIRT_RX` hit at 2 clients on the rx path (exact search abandoned
after ~39M states/~3.9GB with no convergence) -- two tx-path clients
costing about as much as two rx-path clients is consistent with that
precedent, not a new anomaly.

`-DBITSTATE` (probabilistic hash compaction, not exact search -- same
caveat as `MODEL_VIRT_RX`'s own `-DBITSTATE` result: weaker evidence of
deadlock-freedom than an exact result, but the same standard of evidence
already accepted for the rx-path 2-client case):

| Metric | This model (tx, 2 clients) | `MODEL_VIRT_RX` (rx, 2 clients) |
|---|---|---|
| States stored | 80,110,733 | 77,706,495 |
| Depth reached | 49,206,587 | 34,666,777 |
| Peak memory | 13,979 MiB | 9,043 MiB |
| Time | 167 s | 71-72 s |
| Errors | 0 | 0 |

## One-client cut-down: cross-tool comparison with NuSMV/TLA+

Following up on the SPIN/Uppaal tool-comparison research (see the parent
README), the same protocol was also translated into NuSMV and TLA+/PlusCal
(`../nusmv/`, `../tla/`) -- but scoped to a single client, matching the
already-verified Uppaal baseline (`N=1`), not this file's two clients.
That left an awkward comparison: the natural single-client SPIN reference
(`../spin/echo_server.pml`'s `MODEL_VIRT_TX`) is an *independently written*
model that predates the Uppaal cross-check entirely, so its state count
isn't really measuring "the same design" the way the NuSMV/TLA+ models are
against each other.

[`echo_server_tx_single.pml`](echo_server_tx_single.pml) fixes that: this
file's own `CLIENT0`/`VIRT_TX`/`ETH` design (the one actually derived from
Uppaal's `Tx_virt`), with `CLIENT1` and its wiring removed and the shared
driver-side pool's capacity dropped from `2*QUEUE_CAPACITY` back to
`QUEUE_CAPACITY`. A same-ground-truth reference, not a new model.

```sh
spin -a echo_server_tx_single.pml && gcc -O2 -o pan pan.c && ./pan -m10000000
```

| Tool | Distinct/reachable states | Notes |
|---|---|---|
| SPIN (this file's design, 1 client) | 12,958,514 | explicit-state, exact, 7.94s |
| NuSMV (`../nusmv/`) | 10,782,500 | BDD-symbolic reachable-state count -- same counting target as explicit-state, different algorithm |
| TLC / TLA+ (`../tla/`) | 3,091,514 | explicit-state, exact |

SPIN and NuSMV land within ~17% of each other -- two independent
tools/algorithms converging on close to the same answer for the same
design. TLC sits at roughly a quarter of both; the cause hasn't been
pinned down (checked and ruled out: the `Client`/`VirtTx` disjunctions are
correctly pc-gated -- i.e., NOT an ordering/sequencing bug -- and the
`ArmSet`/`ArmRecheck`-style race-window steps are properly split across
separate atomic steps, matching Uppaal/Spin's design). Also worth noting:
this file's own 1-client count (12,958,514) is itself higher than the
independently-written `MODEL_VIRT_TX`'s 9,289,340 for nominally the same
scope -- consistent with `investigate.md`'s finding that small
representational choices (explicit-modulo queues, an extra capacity
parameter threaded through macros) shift state counts on their own,
independent of client count or tool.

## Consistency with the Uppaal model

This file's design is deliberately matched to `../uppaal/echo_server.xml`,
currently configured `N = 2`, `CAP = 2`, scoped to the tx path (`system
Notifications, Clients, Copiers, Tx_virt, Driver, Device;`):

| | Uppaal (`Tx_virt`/`Client`) | This file (`VIRT_TX`/`CLIENT0`/`CLIENT1`) |
|---|---|---|
| Client count | `N = 2` | 2 (`CLIENT0`, `CLIENT1`) |
| Per-client queue capacity | `CAP = 2` | `QUEUE_CAPACITY = 2` |
| Shared driver-side pool capacity | `N * CAP` | `2 * QUEUE_CAPACITY` |
| Provide direction (client → driver) | `Tx_provide`'s `cid` sweep, deterministic, matches real `tx_provide()`'s `for` loop | `Tx_provide0` then `Tx_provide1`, same deterministic order |
| Return direction (driver → client) | `Tx_return`'s `select c : int[0,N-1]` self-loop, guarded by `size(active[c])+size(free[c]) < CAP` | Two-way `if`, guarded by the same capacity condition per client |
| Notify-clients sweep | `Maybe_notify_clients`, one location per client in sequence | Two literal `if` checks, one per client |
| Client body (arm/disarm/recheck idiom) | `Client`'s `maybe_arm_tx()` + `Reprocess_tx`'s drain/arm/recheck | Copied verbatim from `spin/echo_server.pml`'s `MODEL_VIRT_TX` `CLIENT` (itself the source the Uppaal fix was ported *from*) |
| Scope | Tx path only (`Copiers`/`Rx_virt` present but idle) | Tx path only (`COPY`/`VIRT_RX` not modelled at all) |

Not yet cross-checked numerically: the state counts aren't expected to
match (different tools, different dedup/compression/optimizer semantics --
see the parent [README](../README.md)'s "Compare with SPIN" section), only
the *design* above.
