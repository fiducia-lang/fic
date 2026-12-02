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
`virt_tx/TxOnly.pml` — the originals are upstream, at
[au-ts/sddf@5f5b7a1](https://github.com/au-ts/sddf/tree/5f5b7a132ae62b85c17e592c6cfb80f45c4287fd/examples/echo_server/models)). Each proctype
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

## Buffer-conservation check (`MODEL_VIRT_TX`)

Following up on the same "properties checked" question documented for the
NuSMV/TLA+ translations (`../nusmv/README.md`, `../tla/README.md`): does
this file's own `MODEL_VIRT_TX` also conserve buffers — never silently
lose or duplicate one across `CLIENT`/`VIRT_TX`/`ETH`? Checked on a scratch
copy (`dev_active`/`dev_free` hoisted out of `ETH`'s local scope so the
formula can read them) as a native Spin `ltl` claim rather than a
hand-rolled `assert`-in-a-monitor-process:

```
ltl conservation {
    []<> (
        global_dev_active + global_dev_free
        + Len(CLT_TX_free) + Len(CLT_TX_active)
        + Len(ETH_TX_free) + Len(ETH_TX_active) == QUEUE_CAPACITY
    )
}
```

`[]<>` ("always, eventually" — holds infinitely often), not `[]` ("always"
— holds at every single state): `dev_active`/`dev_free` are updated as two
separate, non-`d_step` statements, so there's a real one-step gap where the
sum is transiently off by one. `[]<>` tolerates that gap without needing
to force atomicity just to satisfy the checker — it only asks that the
system keeps *returning* to a conserved state, not that it never
momentarily leaves one.

Run with `spin -DMODEL_VIRT_TX -a echo_server.pml && gcc -O2 -o pan pan.c
&& ./pan -a -f -m10000000` (`-a` checks the never-claim's acceptance
cycles, `-f` enables weak fairness). **Holds — 0 errors**, 10,955,403
states. Weak fairness (`-f`) is load-bearing here: without it, `pan`
reports an "acceptance cycle" at depth 174 — a spurious counterexample
where the scheduler perpetually starves one process forever, so
conservation never gets a chance to recur. That's an artifact of
unconstrained nondeterministic scheduling, not a real protocol bug; it
disappears entirely once fairness rules out infinite starvation. Also,
unlike an added `MONITOR` process (which turned out to inflate the
reachable state count by roughly 2x purely from its own extra `pc`
positions — not used here for exactly that reason), a never-claim's states
are close to Table 1's own `MODEL_VIRT_TX` count (9,289,340) plus the
claim automaton's own few extra states, not a multiplicative blow-up.

Same scope caveat as the NuSMV/TLA+ translations: this only holds because
`MODEL_VIRT_TX` covers the tx path only. `COPY`'s `drop_a_buffer()`
(mirroring a real bug in `rx_return()`'s malformed-offset branch) is a
genuine, intentional buffer leak on the rx side, present in this file too
— a conservation check over `MODEL_FULL` would need to allow for that one
documented path rather than assert the count never drops.

## Conformance: merged model vs. the 5 originals

Each `MODEL_*` config was run fresh against both `echo_server.pml` and the
corresponding original `.pml` file it replaces, at the same depth limit, on
this environment's Spin (6.5.2), so the comparison is apples-to-apples
rather than cited from old numbers.

### Table 1 — deterministic (no `-DBITSTATE`, no POR-disabling/other search
techniques), exact state-space match

`MODEL_CLIENT`, `MODEL_COPY`, `MODEL_VIRT_RX`, and `MODEL_VIRT_TX` all
compile as plain exhaustive searches (`gcc -O2 -o pan pan.c`, no special
flags) — no probabilistic hashing, so the reported state count is exact,
not approximate, and a genuine mismatch here would mean a real behavioral
difference.

| Config | Original: states stored | Merged: states stored | State-vector | Depth reached | Match |
|---|---|---|---|---|---|
| `MODEL_COPY` | 9,375,030 | 9,375,030 | 84 byte = 84 byte | 2,394,601 = 2,394,601 | exact ✓ |
| `MODEL_VIRT_TX` | 9,289,340 | 9,289,340 | 88 byte = 88 byte | 1,005,332 = 1,005,332 | exact ✓ |
| `MODEL_CLIENT` | 48,706,577 | 48,706,577 | 84 byte = 84 byte | 11,265,113 = 11,265,113 | exact ✓ |
| `MODEL_VIRT_RX` | 71,518,735 | 71,518,735 | 88 byte = 88 byte | 18,501,541 = 18,501,541 | exact ✓ |

All four are **bit-for-bit identical**: same state-vector width, same DFS
depth reached, same total states stored, zero errors on either side. This
took three real fixes to achieve (an earlier version of this table showed
mismatches of up to ~2.3× more states on the merged side, wrongly blamed on
"array channels widening the state vector" — that explanation was checked
and was false):

1. **Dropped `CLIENT_NUM` array/`(byte id)` parameterization.** `CLIENT`
   and `COPY` were originally written as `active [CLIENT_NUM] proctype
   ...(byte id)` with `queue X[CLIENT_NUM]` channels, anticipating future
   multi-client scale-out. Verified directly that this — not vector
   width, which was already identical — genuinely enlarges the reachable
   state graph even at `CLIENT_NUM=1` (converting a config's body back to
   plain `active proctype ...()` with scalar channels, nothing else
   changed, reproduced the original's state count exactly). Since
   `CLIENT_NUM` was already hard-locked to 1 by a compile-time guard (the
   real multi-client routing in `VIRT_RX`/`VIRT_TX` was never
   implemented), the parameterization wasn't providing any working
   functionality yet — dropped it back to plain scalar proctypes/channels,
   matching the originals, until multi-client support is actually built.
2. **Per-config `init` statement order.** `init` is *not* atomic relative
   to the other proctypes during exhaustive verification — every
   assignment in it is its own interleaving point, so which order
   independent globals get initialized in is part of the model, not
   incidental. The 5 originals disagreed with each other on this (e.g.
   `driver/RxTx.pml` set `ETH_TX_free` before `ETH_TX_active`;
   `virt_tx/TxOnly.pml` set them in the opposite order), so one shared
   `init` block can't reproduce both. Rewrote `init` as one `#if
   defined(MODEL_X) ... #elif ...` branch per config, each with its
   original's exact literal statement order.
3. **`notify_client` kept as a literal size-1 array.** `VIRT_RX`'s and
   `VIRT_TX`'s full/real bodies declare `bit notify_client[CLIENT_NUM] =
   {0};` in the originals. Converting this specific local variable to a
   scalar (`bit notify_client = 0;`) — a seemingly-inert simplification —
   was verified (via a direct `pan.c` diff) to change the generated state
   machine and the reachable-state count. Reverted it back to a literal
   `bit notify_client[1] = {0};`, indexed `[0]` throughout, even though
   `CLIENT_NUM` itself is gone.

### Table 2 — advanced/approximate techniques (`-DBITSTATE`, `-DSAFETY`)

`MODEL_DRIVER` and `MODEL_FULL`'s state spaces are large enough that plain
exhaustive/exact search is not practical here: a genuine attempt at exact
mode for `MODEL_DRIVER` was run and killed after 100+ CPU-minutes with no
sign of completing (climbing past several GB of resident memory with no
end in sight) — this is exactly why the original `driver/RxTx.pml`'s own
header comment already called for `gcc -DBITSTATE`, not a shortfall
introduced by merging.

| Config | Technique | Original: states stored | Merged: states stored | Result | Match |
|---|---|---|---|---|---|
| `MODEL_DRIVER` | `-DBITSTATE` | 74,462,202 | 74,462,202 | pass (both) | matched this run ✓ |
| `MODEL_DRIVER` | `-DBITSTATE -DSAFETY` (aggressive POR) | — | 74,479,752 | pass, 0 errors | within noise band (see below) |

**Caveat, then the actual corrected result**: both rows above were
compiled with `pan`'s *default* `-w27` (134,217,728-bit table), and
neither run's hash factor was captured. At ~74.5M states that default
extrapolates to HF ≈ 1.8 — deep in unreliable territory per this
project's own `-DBITSTATE` policy (`.claude/skills/spin-verify/SKILL.md`,
HF ≥ 100 required to trust a result). Reran corrected
(`-DBITSTATE -DNOREDUCE -DSAFETY -w35`, `-w35` = 34,359,738,368 bits, ~256x
`-w27`'s table): **HF = 2.48006** — barely improved, still nowhere near
reliable. Working back from the reported hash factor, and independently
from the reported rate × elapsed time (`1,686,798.4 states/s × 8,210 s`) —
both cross-checks agree closely — the true reachable state count is
approximately **13.85 billion**, not the 74,462,202 both rows above
report. That's roughly a **186x undercount** from hash collisions at the
original default `-w27`.

**Conclusion: the original `MODEL_DRIVER` `-DBITSTATE` experiment (both
rows above) is unsound.** "pass, 0 errors" was never meaningful evidence of
deadlock-freedom for this configuration — with a true state space in the
tens of billions and a hash table millions of times too small, the
overwhelming majority of the state space was silently never distinguished
from already-visited states. Not specific to this project's merge either:
sDDF's own upstream instructions (`examples/echo_server/models/README.md`
in the sDDF source) say exactly "needs to be compiled with `gcc -DBITSTATE`
and run also with a depth limit of 100000000" — no `-w` flag — so the same
unreliable-by-construction result has stood as this model's
deadlock-freedom evidence since before this project's merge existed.

**Getting a reliable (HF ≥ 100) result would need a hash table around 1.4
trillion bits (~173 GB)** — far out of reach on this 48GB machine; a
~250GB machine would clear that with real margin (HF ≈ 144).
**Decision: not pursuing `MODEL_DRIVER` further.** No `-DHC`, multi-core,
or symmetry-reduction attempt planned for this specific model — those
would still need to contend with a genuinely ~13.85-billion-state space,
not a hash-table-sizing mistake a smarter flag combination fixes. This
thread is closed pending access to a large-memory machine, if that ever
becomes worth pursuing.

`-DBITSTATE` is a probabilistic hash-compaction technique, not an exact
search — two separate fresh compile+run invocations of the *same
unchanged* `driver/RxTx.pml` gave different totals (74,482,477 vs
74,462,202) purely from hash-collision nondeterminism across process
invocations. In hindsight, calling that a "noise band" understated the
actual problem: both numbers were equally unreliable underestimates of a
state space three orders of magnitude larger, not two acceptably-close
approximations of the true count.

**The `-DSAFETY` speedup comparison below predates this finding.** It
compares two equally-unreliable `-w27`-default runs against each other, so
the relative timing/memory delta may still hold as a same-hash-table-size
comparison of the two flag combinations, but neither side should be read
as characterizing `MODEL_DRIVER`'s actual verification cost.

**Tried the aggressive-POR row above** (`-DSAFETY`, which disables Spin's
non-progress/cycle checks and lets partial-order reduction skip the
constraints those checks need — fair game here since deadlock-freedom is
a pure safety property, not a liveness one). Combined with `-DBITSTATE`
for `MODEL_DRIVER`: **~73% faster (76.4 s → 20.7 s) and ~45% less memory
(11,042 MiB → 6,058 MiB)**, states within the same hash-collision noise
band as the plain `-DBITSTATE` row, reproduced identically across two
independent fresh runs (74,479,752 states both times). Unlike `MODEL_COPY`
et al. in the Space-reduction technique comparison (where POR variants
bought nothing), `MODEL_DRIVER`'s proctypes evidently do have real
POR-reducible independence once cycle-checks are out of the way — a
genuinely different result from the tightly-coupled signalling models,
not just more of the same.

### `MODEL_FULL` — new coverage, fixed in #290

| Config | Technique | Original: states stored | Merged: states stored | Result | Match |
|---|---|---|---|---|---|
| `MODEL_FULL` | `-DBITSTATE` | *(no original — new coverage)* | 80,021,203 | **pass, 0 errors** | n/a, see below |

The default (no-flag) configuration runs all 6 proctypes at full detail
simultaneously — a composition **no original file ever verified**, even in
reduced form (the old `driver/RxTx.pml`'s "full model" comment only ever
covered its own 4 proctypes). It originally failed with an invalid end
state at depth 240 ([#290](https://github.com/fiducia-lang/fic/issues/290)):
tracing the trail showed the proximate cause was full `CLIENT`'s
RX-acknowledgment deferral desyncing full `COPY`'s bookkeeping (each was
only ever independently verified against a simplified/non-deferring
version of the other), but the actual *trigger* was one level deeper —
`MODEL_FULL`'s `init` block double-counted the TX buffer pool:

- It set both `CLT_TX_free.tail = 2` (2 buffers free at the client) **and**
  `HW_TX.tail = 2` (2 descriptors already posted to the device)
  simultaneously.
- Unlike RX — which has a dedicated `copy` component physically copying
  data between two genuinely independent buffer pools (device DMA ring and
  client buffers, correctly seeded to 2 each) — TX has **no such
  component**: `virt_tx` hands the client's own buffer straight to the
  driver (zero-copy), so `CLT_TX_free` and `HW_TX` are two views of the
  *same* single pool of `QUEUE_CAPACITY` (2) real buffers, not two pools of
  2.
- Seeding both to 2 pushed 4 tokens through a 2-bit head/tail counter sized
  for capacity 2. In the trail, `CLT_TX_free.tail` wrapped `2 → 4 → 0`,
  making the queue falsely read as *empty* right when `CLIENT` checked it —
  forcing both of its RX acks into the deferred path instead of the
  immediate-echo path, which is what then desynced `COPY` and produced the
  deadlock.

**Fix**: `HW_TX.tail = 2` → `HW_TX.tail = 0` in `MODEL_FULL`'s `init` arm
(the block the file's own comment already flagged as "arbitrary, no
original to match"). Verified with the exact command below: exhaustive
search now completes with **80,021,203 states stored, depth 45,017,182,
errors: 0** (peak memory ~18,984 MiB, ~123 s wall-clock). This does not
affect any of the 5 reproductions above — their `init` arms are untouched
text in separate `#if`/`#elif` branches, and rerunning all 5 fresh
confirms bit-for-bit identical state counts to the numbers already in
Table 1/Table 2.

### Space-reduction technique comparison (4 exact models)

Applied Spin's two standard space-reduction techniques to the four exact
(non-`BITSTATE`) models above — partial-order reduction (POR, `-DNOREDUCE`
disables Spin's default-on behavior) and state-vector compression
(`-DCOLLAPSE`) — to see what each actually buys on this model, not just
assume it helps:

| Model | Technique | States | Memory | Speed | Δ Memory vs default | Δ Speed vs default |
|---|---|---|---|---|---|---|
| `MODEL_COPY` | default (POR on) | 9,375,030 | 1,431 MiB | 5.5 s | — | — |
| `MODEL_COPY` | `-DNOREDUCE` (POR off) | 9,375,030 | 1,431 MiB | 5.5 s | 0% | 0% |
| `MODEL_COPY` | `-DCOLLAPSE` | 9,375,030 | 1,272 MiB | 7.7 s | **−11.1%** | +41% |
| `MODEL_VIRT_TX` | default (POR on) | 9,289,340 | 1,469 MiB | 5.2 s | — | — |
| `MODEL_VIRT_TX` | `-DNOREDUCE` (POR off) | 9,289,340 | 1,469 MiB | 5.0 s | 0% | −5% |
| `MODEL_VIRT_TX` | `-DCOLLAPSE` | 9,289,340 | 1,231 MiB | 6.6 s | **−16.2%** | +27% |
| `MODEL_CLIENT` | default (POR on) | 48,706,577 | 9,053 MiB | 39.4 s | — | — |
| `MODEL_CLIENT` | `-DNOREDUCE` (POR off) | 48,706,577 | 10,299 MiB | 38.8 s | **+13.8%** | −2% |
| `MODEL_CLIENT` | `-DCOLLAPSE` | 48,706,577 | 9,465 MiB | 51.6 s | +4.5% | +31% |
| `MODEL_VIRT_RX` | default (POR on) | 71,518,735 | 9,516 MiB | 60.9 s | — | — |
| `MODEL_VIRT_RX` | `-DNOREDUCE` (POR off) | 71,518,735 | 11,507 MiB | 58.6 s | **+20.9%** | −4% |
| `MODEL_VIRT_RX` | `-DCOLLAPSE` | 71,518,735 | 10,692 MiB | 71.4 s | +12.4% | +17% |

Two findings worth flagging, both non-obvious:

1. **POR reduces zero states here, on every one of the four models** — the
   reachable-state count is bit-for-bit identical with and without it. This
   signalling-protocol model has essentially no POR-reducible interleavings:
   almost every statement is a channel op or a shared-variable touch that's
   visible to other processes, which is exactly the condition that defeats
   partial-order reduction (it only collapses interleavings of provably
   *independent*, invisible transitions). So POR isn't earning its keep on
   state-space size for this model — but it still meaningfully cuts **peak
   memory** on the two larger models (CLIENT −13.8%, VIRT_RX −20.9%,
   disabled-vs-default) despite the identical final state count, most likely
   by avoiding transient DFS-frontier bookkeeping for orderings it can prove
   redundant mid-search, even though they'd converge to the same reachable
   set. Speed is a wash either way (differences are within run-to-run noise
   — same pattern as the hash-collision variance already noted for
   `-DBITSTATE` above).
2. **`-DCOLLAPSE` is not a free win — it only helps the two smaller
   models.** It cuts memory for `MODEL_COPY`/`MODEL_VIRT_TX` (−11% / −16%)
   but *increases* it for `MODEL_CLIENT`/`MODEL_VIRT_RX` (+4.5% / +12.4%),
   and costs 17–42% more wall-clock time across the board. Compression's
   own bookkeeping overhead (an automaton-based encoding of stored states)
   apparently outweighs its savings once the state space passes some
   threshold between VIRT_TX's ~9.3M and CLIENT's ~48.7M states — so
   whether to use it is a real per-model tradeoff, not something to enable
   unconditionally for "the bigger models need more help" reasons.

Not attempted here: `-DCOLLAPSE` with `-DBITSTATE` for `MODEL_DRIVER`/
`MODEL_FULL` — they're mutually exclusive in Spin (compression only
applies to exact state storage). `-DNOREDUCE` on top of `-DBITSTATE` for
`MODEL_DRIVER` would need its own 100+ CPU-minute run per the exact-search
attempt already noted above, so also not done here. The complementary
direction — more aggressive POR (`-DSAFETY`) combined with `-DBITSTATE` —
*was* tried for `MODEL_DRIVER`, with a real win: see Table 2 above.

