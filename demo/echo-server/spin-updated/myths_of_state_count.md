<!--
    Copyright 2026, Fiducia/ANU

    SPDX-License-Identifier: BSD-2-Clause
-->

# Myths of state count

Two genuinely surprising, currently-unresolved observations about state
counts on `echo_server_tx_single_ltsmin.pml` and its relatives, recorded
here rather than left scattered across chat history. Both are "myths" in
the sense of a plausible-sounding explanation that turned out false (#1)
or a plausible-sounding expectation that turned out false (#2) — not
correctness bugs. Every configuration involved is independently verified
deadlock-free (0 errors) regardless of which of these numbers is "right."

## Myth #1: "Moving a channel out of a struct field shouldn't change the state count — it's just a declaration-location change"

**Observed**: `echo_server_tx_single_ltsmin.pml` (channel hoisted out of the
`queue` typedef into standalone globals, to fix a SpinS crash — see that
file's header) has a substantially larger reachable state space than
`../spin-updated/echo_server_tx_single.pml` (the original, channel
embedded in the struct), under **exact search on both sides** (no hashing,
no probabilistic anything):

| | Original (84-byte vector) | Channel hoisted out (92-byte vector) |
|---|---|---|
| States stored | 12,958,514 | 64,300,283 |
| Depth reached | 1,436,971 | 11,873,617 |
| Errors | 0 | 0 |

~5x more states, ~8x deeper search, from what reads like a purely cosmetic
change. Not partial-order-reduction (`-DNOREDUCE` gave identical numbers on
the hoisted-out file — POR wasn't reducing anything either way, consistent
with this whole model family's established POR-does-nothing finding).

**Tested the obvious hypothesis directly**: built a minimal, isolated
2-process/2-queue slice (`channel_struct_investigation/`) with two
variants — channel-in-struct vs. channel-standalone — diffed to confirm
they're identical except for that one change. Result: the two variants
have **bit-for-bit identical state counts (2,471) and depth (536)**. The
state *vector* grew by exactly +8 bytes (52→60), matching the real model's
84→92 byte delta precisely — so the vector-size mechanism is understood
and isolated (a `pan.c` channel-encoding detail: struct-embedded vs.
standalone channels apparently cost different amounts of vector space) —
but that mechanism, on its own, does **not** move the state count or
search depth at all.

**So the myth is false**: "channel relocation alone changes state count"
doesn't survive controlled isolation. Something about the *real* model's
scale — 4 channels relocated at once (not 1 pair), 3 processes (not 2),
meaningfully more control-flow complexity per process (arm/disarm/recheck
idioms, multiple notification channels per process) — is the actual cause,
and hasn't been identified. See `channel_struct_investigation/README.md`
for the full experiment and result table. **Open**: a medium-scale repro
(all 4 queues, 3 processes, same simplified logic style as the minimal
one) would be the natural next step if this is worth pinning down further
— not yet built.

## Myth #2: "A well-configured `-DBITSTATE` run (HF ≥ 100) should closely approximate the exact-search state count"

**Observed**, both on `echo_server_tx_single_ltsmin.pml`:

| Search mode | States stored |
|---|---|
| Exact search (converged, depth 11,873,617 ≪ `-m50000000` bound) | 64,300,283 |
| `-DBITSTATE -w34` (HF = 122.191 — comfortably above the reliability threshold) | 140,598,480 |

The BITSTATE run reports **more than double** the exact-search count, on
the identical file. This runs against the naive expectation baked into
this project's own `-DBITSTATE`/hash-factor policy (see
`.claude/skills/spin-verify/SKILL.md`): a high HF is supposed to mean
"statistically near-complete," which implicitly assumes BITSTATE's count
should converge *toward* the true (exact) count from below, not roughly
double it. BITSTATE hashing can only ever *undercount* via collisions
(treating two distinct states as "already seen"); it has no mechanism to
manufacture additional distinct states beyond the true reachable set — so
"more than double" is not explained by collision behavior at all, and the
actual mechanism is unclear (does BITSTATE's search order/`-DNOREDUCE`
interaction visit states unreachable under exact search's default
traversal? Is there a subtlety in how `-m`/depth bounds interact with
BITSTATE's revisit semantics? Not investigated further.)

**Not yet tested**: whether this discrepancy is specific to
`echo_server_tx_single_ltsmin.pml`, or reproduces on the original
`spin-updated/echo_server_tx_single.pml` too (would help separate "this is
a general BITSTATE-vs-exact quirk on this model family" from "this is
specific to something about the hoisted-out-channel design"). **Open**.

## How to treat these

Neither myth blocks anything — every configuration discussed here passed
its actual deadlock-freedom check with 0 errors, under both exact and
`-DBITSTATE` search. Consistent with this project's established practice
(`../spin-updated/investigate.md`'s handling of a similar unexplained
state-count sensitivity): document precisely, verify the property of
interest still holds under every configuration, and don't block on a full
byte-level explanation unless it starts actively interfering with drawing
conclusions from a specific comparison. Myth #2 in particular is worth
keeping in mind before citing any `-DBITSTATE` "states stored" number as
if it approximates the true reachable-state count — per this evidence, it
may not, even at a good hash factor.
