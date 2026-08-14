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

**Neither of the runs above recorded a hash factor** -- both predate the
`-w`/HF≥100 requirement this project settled on after the `MODEL_DRIVER`
investigation (see `../spin/README.md`). Rerun with corrected settings to
check:

| Run | Flags | States stored | Hash factor | Errors | Time |
|---|---|---|---|---|---|
| Original (table above) | `-DBITSTATE` (default `-w27`) | 80,110,733 | not recorded (~1.9 extrapolated) | 0 | 167 s |
| Corrected | `-DBITSTATE -DSAFETY -w35 -k3` | 1.7459749e+10 (~17.46 billion) | **1.97** | 0 | ~11,500 s (~3.2 h) |

HF is nowhere near the ≥100 threshold needed to trust either count, and
the true state count is almost certainly far higher than even the
corrected 17.46 billion (mirrors `MODEL_DRIVER`'s `-w27`→`-w35` jump, which
went from a reported ~74.5M states, HF≈1.8, to a truer picture of ~13.85
billion once corrected). Reaching HF≥100 here would need roughly 50x more
hash-table memory than `-w35`'s 4GB (~`-w41`, ~256GB) -- **not pursued for
now**, same call as `MODEL_DRIVER`. Treat both rows as inconclusive lower
bounds, not verified state counts; `errors: 0` at this HF is not a
reliable deadlock-freedom proof either way.

## One-client cut-down: `echo_server_tx_single.pml`

[`echo_server_tx_single.pml`](echo_server_tx_single.pml) is a
same-ground-truth single-client reference for this file's design: its own
`Client`/`Tx_virt`/`Driver`/`Device` (translated directly from Uppaal's
own templates one-for-one -- see the file's own header), not the
independently-written `../spin/echo_server.pml`'s `MODEL_VIRT_TX`.
NuSMV and TLA+ have their own independent translations of the same Uppaal
model (`../nusmv/`, `../tla/`) -- each stands on its own, see their
respective READMEs; this project no longer cross-checks raw state counts
between tools (confirmed repeatedly elsewhere: they're not comparable,
different tools count differently for the same design).

```sh
spin -a echo_server_tx_single.pml && gcc -O2 -o pan pan.c && ./pan -m10000000
```

**Status: Spin verification abandoned.** After the rebuild that added a
real `Driver`/`Device` split and fixed a missing `Tx_return` capacity
guard (see the file's own header), exact search was killed manually after
climbing to 9GB resident with the whole machine down to ~105MB free RAM
and swap at 9.6/10.24GB used — a real risk of exhausting swap. Rather than
retry under a memory-bounded flag (`-DCOLLAPSE`, bitstate, an explicit
hash-table cap), the decision was to drop Spin verification of this design
entirely and rely on the NuSMV/TLA+ translations of the same Uppaal model
instead (`../nusmv/`, `../tla/` — both verified clean). The two-client file
([`echo_server_tx_multi.pml`](echo_server_tx_multi.pml)) was never rebuilt
to match this design either, for the same reason — it still reflects the
earlier merged-`ETH` abstraction and is not being updated further.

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
