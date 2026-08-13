<!--
    Copyright 2025, UNSW

    SPDX-License-Identifier: BSD-2-Clause
-->

# NuSMV model: single-client tx path

See the [parent README](../README.md) for what these models are and where
they came from. NuSMV isn't otherwise covered by
[mc_cheatsheet.md](../mc_cheatsheet.md) — see [Installing NuSMV](#installing-nusmv)
below.

## Why this exists

An experiment: after finding SPIN a better architectural fit than Uppaal
for this kind of untimed, async signalling protocol (see the parent
README's tool-comparison research), the natural follow-up question was
whether the same protocol translates equally well into NuSMV — a
*symbolic* (BDD-based) model checker, architecturally the odd one out
among the four we looked at (SPIN, Uppaal, FDR, NuSMV). Short answer: it
translates, and verifies successfully, but the translation is
structurally more awkward than either SPIN or Uppaal, for reasons
specific to how NuSMV composes processes — see
[Design notes](#design-notes) below.

Scoped to the single-client tx path — `CLIENT`, `VIRT_TX`, and an
abstracted `ETH` device, matching `../spin/echo_server.pml`'s
`MODEL_VIRT_TX` and the already-verified Uppaal baseline (`N=1`, `CAP=2`)
— not the two-client model in `../spin-updated/`. Getting a first
translation right was the goal here, not immediately re-litigating the
state-space-blowup lessons from the SPIN multi-client port.

## File

[`echo_server_tx.smv`](echo_server_tx.smv) — one `MODULE main`, no
sub-modules. `CLIENT`, `VIRT_TX`, and `ETH` are each represented by their
own local state (a `pc_*` enum plus a handful of local variables) living
directly in `main`, coordinated by an explicit `turn : {client, virt, eth}`
scheduler variable.

## Design notes

**NuSMV's `DEFINE` is not a parameterized macro.** First draft tried
`Empty(h, t) := (t - h + 4) mod 4 = 0;` intending to call it as
`Empty(cf_head, cf_tail)`, `Empty(ca_head, ca_tail)`, etc. NuSMV rejected
this with a parse error — `DEFINE` binds a name to one fixed expression,
not a function of arguments. Fixed by inlining the ring-buffer-emptiness
check at all ~35 call sites instead.

**No native async-interleaving primitive as ergonomic as Promela's or
Uppaal's.** NuSMV *does* have one — `VAR client : process Client(...);` —
but it comes with its own implicit fairness/scheduling machinery that's
easy to get subtly wrong for a model with this much shared mutable state,
and cross-process variable writes under `process` still have to be
centralized wherever the variable is declared regardless. Chose instead to
hand-roll interleaving explicitly: a `turn` variable, an `*_enabled`
`DEFINE` per process (mirrors exactly what Promela's/Uppaal's own guarded
`if`/`select` already compute implicitly), and every shared variable's
`next()` written as one `case` covering every process that can touch it,
gated on `turn = <owner>`. This is more verbose than Promela's "any
process can touch any global in its own transition" but is fully explicit
and easy to audit line by line.

**Deadlock modelled as an explicit predicate + `SPEC AG`, not NuSMV's own
built-in deadlock check.** NuSMV can detect states with no valid next
state on its own, but that mechanism's exact interaction with `case`
fall-through semantics wasn't something worth trusting blindly for a
model this size. Instead: `deadlock_state := !client_enabled &
!virt_enabled & !eth_enabled;`, checked with `SPEC AG !deadlock_state` —
the direct analogue of Uppaal/SPIN's `A[] not deadlock`. When
`deadlock_state` holds, `turn`'s `next()` has a harmless `TRUE : turn`
self-loop fallback (needed so the transition relation stays total and
NuSMV's own machinery doesn't also flag it as a totality violation) — the
actual property is entirely carried by the explicit `SPEC`, not by that
fallback.

**Static range checking is syntactic, not reachability-aware.** `dev_active
: 0..2` with a `next()` case that does `dev_active + 1` was rejected
("cannot assign value 3") even though `dev_active` provably never reaches
`2` at the same time `ea` is non-empty (that combination breaks the
CAP-conservation invariant, see below). NuSMV's range checker doesn't know
that; it checks whether the *raw* declared domain of every variable in the
guard could produce an out-of-range result, independent of reachability.
Fixed by adding an explicit `dev_active < CAP` guard alongside the "real"
trigger condition (harmless if conservation holds, since the two guards
are provably equivalent in every reachable state — and if conservation
somehow didn't hold, this would make `ETH` stall instead of silently
overflow, which would show up as a deadlock rather than corrupt data).

## Properties checked

**Deadlock-freedom** (`SPEC AG !deadlock_state`) — in plain English: *the
system can never get stuck*. No matter what sequence of sends,
completions, and notifications happens, there's always at least one of
`CLIENT`/`VIRT_TX`/`ETH` that still has something it can legally do next.
This is the property this whole exercise is actually about — the same
question Uppaal's `A[] not deadlock` and Spin's exhaustive search ask of
their own models.

**Buffer conservation** (`INVARSPEC`) — in plain English: *no buffer is
ever silently created or destroyed*. Every buffer starts out somewhere
(a client's free pool or the device) and, no matter how it's passed
between `CLIENT`, `VIRT_TX`, and `ETH`, the total count across every queue
plus the device's own counters always adds up to the same number (`CAP`).
This isn't the property we actually care about proving — it's a sanity
check *on the model itself*: a buggy model that leaked buffers into the
void could easily end up "deadlock-free" for the wrong reason (nothing
left to do because there's nothing left, period), and this rules that out.

Worth being precise about scope here: this invariant holds because this
model only covers the tx path (`CLIENT`/`VIRT_TX`/`ETH`). The full system
has a real, *intentional* buffer leak on the rx side — `Copy`'s
`drop_a_buffer()`, mirroring a genuine bug in `rx_return()`'s
malformed-offset branch in the real driver code, present in both
`../uppaal/echo_server.xml` and `../spin/echo_server.pml`. A conservation
invariant over the *whole* system would need to allow for that one
documented path, not assert the count never drops. It's a coincidence of
scope, not a claim that the whole protocol never loses a buffer anywhere.

## Results

See also `../spin-updated/README.md`'s "One-client cut-down" section for a
cross-tool comparison table (SPIN/NuSMV/TLC) against a same-ground-truth
single-client Spin reference, rather than the independently-written
`../spin/echo_server.pml`.

```
NuSMV echo_server_tx.smv
```

```
-- specification AG !deadlock_state  is true
-- invariant dev_active + dev_free + Len(ca) + Len(cf) + Len(ea) + Len(ef) = CAP  is true
```

Both specs pass — deadlock-freedom, and (as a sanity check that the model
isn't vacuously deadlock-free by leaking or duplicating buffers) that the
total buffer count is conserved at `CAP` in every reachable state.

| Metric | Value |
|---|---|
| Deadlock-freedom (`SPEC AG !deadlock_state`) | **true** |
| Conservation invariant (`INVARSPEC`) | **true** |
| Reachable states (BDD-symbolic, via `print_reachable_states -v`) | 1.07825×10⁷ (2^23.36), out of a raw domain of 5.87×10¹² (2^42.4) |
| System diameter (longest shortest path from init) | 188 |
| Time | 46.05 s |
| Peak memory | 211 MB |

The reachable-state count is symbolic (BDD node/variable-assignment
counting, not explicit-state enumeration) and includes the `turn`
scheduler variable as part of the state, so it isn't directly comparable
to SPIN's or Uppaal's explicit-state counts for the equivalent model —
see the parent README's tool-comparison notes on why raw state counts
don't transfer across tools. The low peak memory (211 MB, vastly less than
either SPIN or Uppaal needed for the comparable single-client model) is
the expected shape of a BDD-based symbolic method: it manipulates compact
decision-diagram representations of large sets of states rather than
storing them explicitly, at the cost of runtime unpredictability that
scales with how well the variable ordering happens to compress (not
explored further here).

## Installing NuSMV

No official NuSMV binary works out of the box on Apple Silicon: the
"macos-universal" 2.7.1 download is actually x86-64-only
(`lipo -info` confirms), and Rosetta-running it needs an x86-64
`libedit.0.dylib` at the MacPorts-convention path
`/opt/local/lib/libedit.0.dylib`, which nothing on a stock Homebrew/Nix
Apple Silicon machine provides. Built natively for arm64 from source
instead:

```sh
curl -sL -o NuSMV-2.7.1.tar.xz https://nusmv.fbk.eu/distrib/2.7.1/NuSMV-2.7.1.tar.xz
tar xf NuSMV-2.7.1.tar.xz && cd NuSMV-2.7.1
brew install meson ninja pkgconf libedit
# meson.build calls the interpreter "python", not "python3" -- put a shim
# of whatever name your `python3` resolves to first on PATH.
meson setup build --prefix=/Applications/NuSMV-2.7.1
ninja -C build && ninja -C build install
```

Installed at `/Applications/NuSMV-2.7.1/bin/NuSMV`.
