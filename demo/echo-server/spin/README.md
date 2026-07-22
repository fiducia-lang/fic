<!--
    Copyright 2025, UNSW

    SPDX-License-Identifier: BSD-2-Clause
-->

# Spin models

See the [parent README](../README.md) for what these models are and where
they came from, and [mc_cheatsheet.md](../mc_cheatsheet.md) for installing
and running Spin.

## File

One merged model, [`echo_server.pml`](echo_server.pml), replaces the 5
per-focus models this directory used to hold (`driver/RxTx.pml`,
`client/RxTx.pml`, `copy/RxOnly.pml`, `virt_rx/RxOnly.pml`,
`virt_tx/TxOnly.pml` — see git history for the originals). Each proctype
name (`CLIENT`, `COPY`, `VIRT_RX`, `VIRT_TX`, `ETH`, `DEV`) now has exactly
one declaration; which abstraction level each uses is selected at compile
time with a `spin -DMODEL_*` flag — the closest the C preprocessor gets to
Uppaal's `system P1, P2;` composition line.

## Commands

| Config | Command | Depth limit | Reproduces |
|---|---|---|---|
| `MODEL_DRIVER` | `spin -DMODEL_DRIVER -a echo_server.pml && gcc -O2 -DBITSTATE -o pan pan.c && ./pan -m100000000` | 1e8, `-DBITSTATE` | old `driver/RxTx.pml` |
| `MODEL_CLIENT` | `spin -DMODEL_CLIENT -a echo_server.pml && gcc -O2 -o pan pan.c && ./pan -m100000000` | 1e8 | old `client/RxTx.pml` |
| `MODEL_COPY` | `spin -DMODEL_COPY -a echo_server.pml && gcc -O2 -o pan pan.c && ./pan -m10000000` | 1e7 | old `copy/RxOnly.pml` |
| `MODEL_VIRT_RX` | `spin -DMODEL_VIRT_RX -a echo_server.pml && gcc -O2 -o pan pan.c && ./pan -m100000000` | 1e8 | old `virt_rx/RxOnly.pml` |
| `MODEL_VIRT_TX` | `spin -DMODEL_VIRT_TX -a echo_server.pml && gcc -O2 -o pan pan.c && ./pan -m10000000` | 1e7 | old `virt_tx/TxOnly.pml` |
| *(no flag)* = `MODEL_FULL` | `spin -a echo_server.pml && gcc -O2 -DBITSTATE -o pan pan.c && ./pan -m100000000` | 1e8, `-DBITSTATE` | *(new — see below)* |

At most one `MODEL_*` flag may be defined at a time; the merged file
`#error`s at preprocess time otherwise.

Exhaustive verification may take between seconds and minutes and is
successful if the search doesn't end prematurely with `assertion violated
(at depth ...)` or `invalid end state (at depth ...)` and `Warning: Search
not completed` — in these cases, it will also emit a
`echo_server.pml.trail` file you can inspect with `spin -t -p
echo_server.pml`.

To test this behaviour of Spin, you can introduce an `assert(false);` or a
deadlock by adding an unsatisfiable selection `if :: false -> skip; fi` — in
the latter case, inspecting the trail file with `spin -t -p` should identify
an end state where one of the processes is at the line number of
`echo_server.pml` where you introduced the deadlocking selection statement.

## Conformance: merged model vs. the 5 originals

Each `MODEL_*` config was run fresh against both `echo_server.pml` and the
corresponding original `.pml` file it replaces, at the same depth limit, on
this environment's Spin (6.5.2), so the comparison is apples-to-apples
rather than cited from old numbers.

| Config | Original result | Merged result | Match |
|---|---|---|---|
| `MODEL_DRIVER` | pass, 672 s | pass, 677 s — identical unreached-state shape (52/44/87/18 across VIRT_RX/VIRT_TX/ETH/DEV) | ✓ |
| `MODEL_CLIENT` | pass, 250 s | pass, 781 s — identical unreached-state shape (86/37/44 across CLIENT/COPY/VIRT_TX) | ✓ |
| `MODEL_COPY` | pass, 5.3 s | pass, 14.2 s — identical unreached-state shape (34/51/44 across CLIENT/COPY/VIRT_RX) | ✓ |
| `MODEL_VIRT_RX` | pass, 655 s | pass, 718 s — identical unreached-state shape (31/69/51 across COPY/VIRT_RX/ETH) | ✓ |
| `MODEL_VIRT_TX` | pass, 4.8 s | pass, 35 s — identical unreached-state shape (51/60/45 across CLIENT/VIRT_TX/ETH) | ✓ |

All 5 configs match: pass/fail result identical, and each proctype's
*local* automaton is unchanged (identical count of reachable control-flow
states, down to which single `-end-` state stays unreached in each).

Merged runs do explore more total combined states in every case (e.g.
`MODEL_COPY`: 21,720,201 stored vs. the original's 9,375,030). An earlier
version of this note attributed that to the `CLIENT_NUM`-indexed channel
arrays widening the state vector — checked properly, that explanation was
wrong: the state-vector byte size is identical between the two (84 bytes,
confirmed for `MODEL_COPY`). The real, verified cause is
`active [CLIENT_NUM] proctype ...(byte id)` plus array-indexed channels
themselves: converting `MODEL_COPY`'s extracted body back to plain
`active proctype ...()` with scalar (non-array) channels — same logic,
same renames, nothing else changed — reproduces the original's state count
*exactly* (9,375,030, confirmed). So parameterizing over `CLIENT_NUM` (even
at `CLIENT_NUM=1`) genuinely enlarges the raw reachable-state graph
Spin explores; it is not a data-equivalence gap. The scalar-conversion test
is the actual proof of behavioral equivalence here — matching per-proctype
automaton shape alone doesn't establish it, since that only reflects
compiled control-flow structure, not the full data-value reachability
space.

### `MODEL_FULL` — new coverage, currently fails

The default (no-flag) configuration runs all 6 proctypes at full detail
simultaneously — a composition **no original file ever verified**, even in
reduced form (the old `driver/RxTx.pml`'s "full model" comment only ever
covered its own 4 proctypes). It currently fails with an invalid end state
at depth 240: root cause and reproduction are tracked in #290 — in short,
full `CLIENT`'s RX-acknowledgment deferral (verified only against an
abstracted `COPY` in `MODEL_CLIENT`) desyncs full `COPY`'s bookkeeping
(verified only against a non-deferring `CLIENT` in `MODEL_COPY`) — a gap
between two independently-verified components that only surfaces once both
run at full detail together. This does not affect any of the 5
reproductions above.
