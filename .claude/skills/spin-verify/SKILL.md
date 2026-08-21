---
name: spin-verify
description: Run a SPIN/Promela `pan` verification (exact or `-DBITSTATE`) the right way — with a hash factor high enough to trust the result, and a depth bound that doesn't silently truncate the search. Use whenever running or reporting a `pan` deadlock/LTL check under `demo/echo-server/spin*` or any other Promela model in this repo.
---

# SPIN/`pan` verification — collision-safe and truncation-safe by default

Two real methodological gaps were found the hard way in this project (see
`demo/echo-server/spin-updated/README.md` and the ProB LTSmin experiments)
and this skill exists so they don't recur silently:

1. Every `-DBITSTATE` run recorded in this repo so far used `pan`'s default
   `-w27` (134,217,728 bits) without ever checking the resulting hash
   factor. At this project's actual scale (tens to hundreds of millions of
   states), that default gives a hash factor around **1.7–1.9** — deep in
   the "silently skip massive branches of the state space" zone, not the
   "acts virtually as a complete verification" zone. `-DBITSTATE`'s whole
   value proposition (low memory, near-exact coverage) only holds when the
   bit table is sized for the actual state count.
2. A `pan -m<N>` exact-search run can hit its depth bound and stop there —
   "depth reached" landing exactly at (or one below) `<N>` is the tell —
   without printing an obvious "truncated" banner in the part of the output
   you're likely to be looking at. Concretely: `-m10000000` was reported to
   converge, but the true depth (with `-m50000000`) was still growing.

## `-DNOREDUCE` is the default for every echo_server Spin experiment

Partial-order reduction buys **zero** state-count reduction on every one of
these signalling-protocol models — verified directly across `MODEL_COPY`,
`MODEL_VIRT_TX`, `MODEL_CLIENT`, `MODEL_VIRT_RX` (bit-for-bit identical
state counts with/without POR, `spin/README.md`'s Space-reduction table)
and independently reconfirmed on the ProB LTSmin experiment. This is
architectural, not incidental: almost every statement in these models is a
channel op or a shared-variable touch visible to other processes — exactly
the condition that defeats POR's independence requirement. So always
compile with **`-DNOREDUCE`** for any `echo_server*`/ProB Promela model in
this repo — no coverage difference (there was never anything to reduce),
and it saves the CPU overhead POR spends finding reductions it was never
going to find. This is a project-specific default because of this model
family's channel-heavy shape, not a claim that POR is generally useless in
Spin.

**Not actually free, though — it's a CPU-for-memory tradeoff, not a pure
win.** `spin/README.md`'s own Space-reduction table shows POR cutting
*peak memory* on the two bigger models (MODEL_CLIENT −13.8%, MODEL_VIRT_RX
−20.9%, POR-on vs POR-off) despite the identical 0%-different final state
count either way. The mechanism: POR can prove mid-search that exploring
some transitions in a different order still reaches the same eventual
states, so it defers/skips that work at the current DFS frontier rather
than holding it all in memory at once — the search still visits everything
by the end, just with less transient "not yet resolved" bookkeeping live
in RAM at any single moment. So `-DNOREDUCE` saves CPU (skipping POR's own
analysis, which never pays off here) but can *increase* peak memory versus
leaving POR on, even though the state count doesn't change.

**So: default to `-DNOREDUCE` for CPU, but drop it (leave POR on) if memory
is the actual constraint for a given run** — e.g. a `-DBITSTATE -w35`
run where the hash table already claims several GB, or any machine/run
where peak RSS is close to a real ceiling. The two flags target different
scarce resources; pick based on which one is actually tight for that
specific run rather than applying `-DNOREDUCE` unconditionally.

## `-DSAFETY` — yes for deadlock/safety checks, never for liveness

`-DSAFETY` disables Spin's non-progress/cycle-detection machinery, which is
pure overhead when the property being checked is a safety property (e.g.
plain deadlock-freedom, `A[] not deadlock`-style checks, `INVARSPEC`-style
invariants) — that machinery exists specifically to support acceptance-cycle
detection for liveness, and buys nothing when there's no such property in
play. Already measured a real win from this in `spin/README.md`:
`MODEL_DRIVER` combined `-DBITSTATE` with `-DSAFETY` for **~73% faster
(76.4s → 20.7s) and ~45% less memory (11,042 → 6,058 MiB)**, same result.
So: add `-DSAFETY` whenever the check in question is deadlock/invariant-only.

**Never combine `-DSAFETY` with a liveness check** — anything using an
embedded `ltl` claim checked for infinitely-often behavior (`[]<>P`), or any
`pan -a`/`-f` acceptance-cycle run (see `spin/README.md`'s buffer-conservation
section for a live example of exactly this idiom). `-DSAFETY` disables the
cycle-detection those checks are built on, so it would silently invalidate
the result rather than just failing loudly — treat "is this check a safety
property or a liveness property" as the first question before reaching for
`-DSAFETY`, not an afterthought.

## Every `-DBITSTATE` run: check the hash factor, not just "0 errors"

1. Compile with a large hash table from the start — **`-w34` or `-w35`**,
   not the default. Scale to the model's actual state count, not just a
   round number: a ~140M-state model needs `-w35` for real margin, not
   `-w34` (which was sized for ~100M and lands closer to the "good
   baseline" than "excellent" end of the range). This project has enough
   RAM (single-digit GB even at `-w35`) that there's no reason to
   under-provision:
   ```sh
   gcc -O2 -DBITSTATE -DNOREDUCE -o pan pan.c
   ./pan -w35 -m<depth bound, generous>
   ```
2. Read the `hash factor:` line in `pan`'s output. **Do not report or trust
   the result if HF < 100.** If HF lands below 100 even at `-w34` (i.e. the
   model's real state count is in the billions), go up to `-w35`/`-w36`
   rather than accepting a low HF — this machine has the memory for it
   (`-w34` ≈ 2GB, `-w36` ≈ 8GB).
3. Record **both** the `-w` used and the resulting HF next to the state
   count in whatever README/doc captures the result — a bare state count
   with no HF is not enough to judge reliability later. Treat the reported
   **"states, stored"** count as the reliable state-space estimate once
   HF ≥ 100 (this is the number to compare across configs/runs — the
   "matched" and "transitions" numbers are not the space-size figure).
4. If re-verifying a result recorded before this skill existed (i.e., no HF
   was recorded), do not assume the old default-`-w27` number is trustworthy
   — rerun it under `-w34` and record the corrected number and HF.

## Every exact-search (`pan` without `-DBITSTATE`) run: confirm real convergence

1. Pick a depth bound (`-m`) generously larger than you expect the model to
   need. There's no hash-factor-style tradeoff here — memory cost scales
   with the DFS stack, and this project's models are small enough that a
   large `-m` is cheap.
2. After the run, check **"depth reached"** against the `-m` value you
   passed. If it lands at or within a small margin of the bound, the search
   was very likely truncated, not converged — rerun with a substantially
   larger `-m` (e.g. 5x) and confirm both "depth reached" and "states,
   stored" **stop changing** before trusting the result. Two consecutive
   runs at different `-m` bounds agreeing on both numbers is the actual
   convergence signal, not a single run's "errors: 0".

## Reporting template

When recording a result (README, PR description, chat summary), always
include all of: model file, exact command (including `-w`/`-m`), **state
vector size (bytes)**, states stored, hash factor (BITSTATE only), errors,
elapsed time, peak memory. A state count with no HF and no depth-bound
cross-check is not a complete report for this project's standards.

State-vector size is worth recording even when it isn't the number you
came for — it's the cheapest early signal that two configs/files are or
aren't behaviorally comparable (e.g. the still-unexplained 84-vs-92-byte
gap between `spin-updated/echo_server_tx_single.pml` and the ProB
LTSmin-compatible variant, from moving one channel out of a struct field —
flagged the state-count difference before either run even finished, purely
from the vector-size line in `pan`'s own header output).
