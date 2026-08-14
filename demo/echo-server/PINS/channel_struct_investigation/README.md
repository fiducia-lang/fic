<!--
    Copyright 2026, Fiducia/ANU

    SPDX-License-Identifier: BSD-2-Clause
-->

# Minimal repro: does moving a channel out of a struct field change reachable states?

## Why this exists

`../echo_server_tx_single_ltsmin.pml` (a minimal, semantics-preserving fix
for a SpinS/LTSmin crash — see that file's header) hoists each queue's
`chan notification` field out of the `queue` typedef into a standalone
global. Verified via exact search that this change alone produced:

| | `../../spin-updated/echo_server_tx_single.pml` (original) | `../echo_server_tx_single_ltsmin.pml` (channel hoisted out) |
|---|---|---|
| State vector | 84 byte | 92 byte |
| States stored | 12,958,514 | 64,300,283 |
| Depth reached | 1,436,971 | 11,873,617 |
| Errors | 0 | 0 |

A genuinely surprising ~5x state-count increase and ~8x depth increase from
what should be a purely cosmetic declaration-location change — not POR
(confirmed identical under `-DNOREDUCE`), not a behavioral difference
(0 errors both ways). This directory isolates the one variable (channel
in a struct field vs. standalone) in the smallest harness that still
exercises the same pattern, to see whether it alone explains the gap.

## Files

Two variants of the same minimal 2-process slice — `CLIENT`/`TX` moving
buffers between a `FREE`/`ACTIVE` queue pair, seeded with `CAP` buffers in
`FREE` at init, notifying each other via the same peek-before-send
non-blocking idiom the real model uses. `TX` moves `ACTIVE`→`FREE` directly
(no `ETH`/driver layer — not needed to exercise what's being isolated).

- [`variant_a_struct_field.pml`](variant_a_struct_field.pml) — `chan
  notification` inside the `queue` typedef (matches the original design).
- [`variant_b_standalone_chan.pml`](variant_b_standalone_chan.pml) — same
  file, `notification` hoisted to a standalone global per queue (matches
  the LTSmin fix). `diff`s from variant A by nothing but the channel
  declaration/access-site renames — confirmed via `diff` before trusting
  the comparison.

```sh
spin -a variant_a_struct_field.pml && gcc -O2 -DNOREDUCE -o pan pan.c && ./pan -m10000000
spin -a variant_b_standalone_chan.pml && gcc -O2 -DNOREDUCE -o pan pan.c && ./pan -m10000000
```

## Result

| | Variant A (struct field) | Variant B (standalone) |
|---|---|---|
| State vector | 52 byte | 60 byte |
| States stored | 2,471 | 2,471 |
| Depth reached | 536 | 536 |
| Errors | 0 | 0 |

**The state-vector gap reproduces exactly (+8 bytes, matching the real
model's 84→92 byte delta) — but the reachable-state count and search depth
are bit-for-bit identical.** So moving a channel out of a struct field, in
isolation, changes only how much space Spin allocates per state in the
vector (presumably a channel-encoding difference between struct-embedded
and standalone declaration — a `pan.c`-codegen detail, not investigated
further at the byte level), not how many states are reachable or how deep
the search goes.

## Conclusion

This rules out "channel-in-struct vs. standalone" as the cause of the real
model's ~5x state-count / ~8x depth increase. Whatever's actually
responsible only shows up at the real model's scale — more processes (3
vs. 2 here), more queues (4 vs. 2), and substantially more control-flow
complexity per process (arm/disarm/recheck idioms, multiple notification
channels per process, `goto`-based re-entry loops) that this minimal
harness deliberately doesn't reproduce. Consistent with this project's
established pattern (`spin-updated/investigate.md`) of state-count
sensitivity to structural changes that isn't fully explainable at the byte
level without disproportionate effort — the vector-size mechanism is now
understood and isolated; the depth/state-count mechanism remains open, and
is not blocking anything (both configurations are verified deadlock-free
either way).
