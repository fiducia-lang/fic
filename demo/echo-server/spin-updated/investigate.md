<!--
    Copyright 2025, UNSW

    SPDX-License-Identifier: BSD-2-Clause
-->

# Investigation log: porting Uppaal's N-client routing to Promela

Working notes from building [`echo_server_tx_multi.pml`](echo_server_tx_multi.pml)
— a genuinely multi-client tx-path model, following the Uppaal model's
`Tx_virt` template, since `../spin/echo_server.pml`'s own `CLIENT_NUM`-style
parameterization was tried once and reverted (see `../spin/README.md`)
because the per-client routing was never actually built. Kept here rather
than in [`README.md`](README.md) because most of it is a debugging trail,
not a result.

## Bug 1: `active [N] proctype P(byte id)` does not parametrize per instance

First attempt declared `active [N] proctype CLIENT(byte id) { ... }`,
expecting each of the `N` auto-started instances to receive `id = 0, 1,
..., N-1`. It doesn't — **every** instance gets the same default argument
value (`0`). Confirmed directly with a 3-line repro:

```promela
active [3] proctype P(byte id) {
    printf("id=%d\n", id);
}
```

prints `id=0` three times, not `0 1 2`. First symptom: at `N=2`, exhaustive
search found a genuine deadlock in 0.35s — a notify permanently stuck
unconsumed in `CLT_TX_free[1]`'s channel, because both `CLIENT` instances
were servicing index 0 and nothing ever listened on index 1.

Fix attempted: spawn via `run CLIENT(k)` in a loop from `init`, which
correctly snapshots the current value of `k` per instance (verified with
the same style of 3-line repro — `run P(k)` in a loop prints `id=0 1 2`
correctly). This fixed the deadlock but led directly into Bug 2.

## Bug 2 (never fully root-caused as a single mechanism): state-space explosion, even at N=1

After fixing Bug 1, **N=1** — the exact same scope as `echo_server.pml`'s
already-verified `MODEL_VIRT_TX` (9,289,340 states, 5.2s, zero errors) —
exploded past 100M states with no sign of converging (`Depth` pinned at
the `-m` cap, `States` still climbing steadily at ~1e6/s after 30+
seconds).

**Ruled out as the cause, each confirmed by a direct test:**

| Hypothesis | Test | Result |
|---|---|---|
| Lost/duplicated buffer (conservation violated) | Instrumented a `MONITOR` process asserting `dev_active + dev_free + every queue's LEN == N*CAP` on every schedule | Held with zero violations even past 60M states stored |
| Extra interleaving points from N-generalization (client-search loop, notify sweep) | `d_step`-wrapped the client-selection search and the whole per-client notify sweep (including the channel sends — Spin accepted a `notification!` send inside `d_step`) | No change in growth rate |
| `byte` head/tail + explicit `%` modulo vs. the original's narrow `unsigned:2` bitfields (relying on natural truncation) | Swapped typedef to `unsigned head:2; unsigned tail:2;`, matching the original exactly | No change |
| Size-1 array (`queue CLT_TX_free[N]`, N=1) vs. a true scalar declaration | Converted to plain scalar `queue CLT_TX_free;` throughout | No change |
| `EMPTY`/`FULL` macros doing explicit `(x + 2*cap) % (2*cap)` vs. the original's plain `q.tail - q.head == 0` (no modulo at all) | Swapped macros to the original's exact form | No change |
| Label/`goto` restructuring (Tx_provide/Notified/Tx_return/Maybe_notify_clients as separate named phases) vs. the original's single combined `work_virt_tx_start` body | Pasted the original's `VIRT_TX` body verbatim (same labels: `work_virt_tx_free`, `work_virt_tx_active_0`, etc.), only renaming scalars | No change |

Every one of these produced **numerically identical** depth/state/time
figures at each checkpoint across runs — a strong signal that none of them
were the actual variable in play, and that DFS exploration order was
otherwise fully deterministic given everything else held constant.

**What actually mattered:** whether `CLIENT` is `proctype CLIENT(byte id)
priority 1 { ... }` spawned via `run CLIENT(k)` from `init` (still
exploding, even with the parameter unused in a scalar-only body) vs.
`active proctype CLIENT() priority 1 { ... }` — auto-started, no
parameter, matching the original's declaration byte-for-byte. Switching to
the latter converged in 6.74s to 11,270,484 states, with the `unreached in
proctype` line counts (CLIENT 51, VIRT_TX 60, ETH 45) landing on exactly
the numbers the real `MODEL_VIRT_TX` reports. This was *not* independently
isolated between "spawned via `run`" and "carries an unused parameter" —
either could be the real mechanism, or both together; not pursued further
since the practical fix (below) sidesteps needing to know which.

## Resolution: flatten instead of parametrize

Per-instance parametrization of `active`-started proctypes doesn't
naturally exist in Promela the way Uppaal's `Clients(const int[0,N-1] i) =
Client(i);` process arrays do, and the one working mechanism found
(`active proctype`, no parameter) is inherently one-name-per-process, not
array-like. Given Bug 2 was never cleanly attributed to a single
mechanism, and two clients are already enough to expose any cross-client
race a third symmetric client would (see
`../code_comprehension/echo_server_audit.md`'s symmetry argument), the model
is now **explicitly two clients** — `CLIENT0`/`CLIENT1`, each its own named
`active proctype`, no arrays, no `run`, no loop over client count. `VIRT_TX`
routes between them with literally-duplicated blocks (`Tx_provide0`/
`Tx_provide1` for the deterministic sweep direction, a 2-way `if` guarded
by spare capacity for the nondeterministic return direction) rather than a
loop over an index. Extending to a third client, if ever needed, means
duplicating this pattern again (`CLIENT2`, `Tx_provide2`, a third `if`
branch), not reintroducing a loop.

## Current status

- **N=1** (single-client sanity structure used during bisection, not
  shipped as its own config): converges cleanly, ~11.3M states, matches
  the original's per-proctype unreached-state fingerprint.
- **Two clients** (the shipped `echo_server_tx_multi.pml`): exact search
  climbed past 82M states / 11GB memory in ~100s with `Depth` still pinned
  at a `-m50000000` cap and no sharp tapering in discovery rate, before
  being killed rather than risk exhausting system memory. This lands in
  the **same category of problem `echo_server.pml`'s own `MODEL_VIRT_RX`
  already hit at 2 clients on the rx path** (exact search abandoned after
  ~39M states/~3.9GB with no convergence; the only 2-client result on
  record anywhere in this repo is `MODEL_VIRT_RX`'s `-DBITSTATE` run:
  77,706,495 states, 9,043 MiB, 71-72s, 0 errors — explicitly flagged
  there as weaker evidence than an exact result). Two tx-path clients
  landing in the same regime as two rx-path clients is consistent with
  that precedent, not a new anomaly.
- **`-DBITSTATE` result (converged):** `gcc -O2 -DBITSTATE -o pan pan.c &&
  ./pan -m100000000` — 80,110,733 states stored, 189,192,200 matched, depth
  reached 49,206,587, **0 errors**, 13,979 MiB peak, 167s. Unlike the exact
  runs, `States` genuinely plateaued (flat from t=82.5s to t=160s while
  `Transitions` kept climbing — pure re-exploration of already-seen states,
  the correct signature of a completed search) rather than staying pinned
  against the `-m` cap. Lands in the same order of magnitude as
  `MODEL_VIRT_RX`'s own `-DBITSTATE` precedent (77,706,495 states, 9,043
  MiB, 71-72s, 0 errors) — two tx-path clients costing about as much as two
  rx-path clients is a consistent, unsurprising result, not a new finding.
  Same caveat as that precedent: `-DBITSTATE` is probabilistic hash
  compaction, not exact search, so this is weaker evidence of
  deadlock-freedom than an exact result, but it's the same standard of
  evidence the project already accepted for the rx-path 2-client case.
