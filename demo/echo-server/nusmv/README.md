<!--
    Copyright 2026, Fiducia/ANU

    SPDX-License-Identifier: BSD-2-Clause
-->

# NuSMV model: tx path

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
among the four we looked at (SPIN, Uppaal, FDR, NuSMV).

Translated **directly from `../uppaal/echo_server.xml`**, one `pc_*`
state machine per Uppaal template — not derived from the Spin model. That
distinction matters here: an earlier version of this file *was*
effectively a derivative (its `Client`/`Tx_virt` logic was reused from a
prior translation rather than re-checked against the XML), and it
silently carried two real gaps as a result — a merged `Eth` process
standing in for what should have been separate `Driver`/`Device`
templates, and a missing capacity guard on `Tx_virt`'s return-direction
self-loop (Uppaal's `id10`: `Len(active[c])+Len(free[c]) < CAP`, provably
a no-op at `N=1` but a real constraint at `N=2`). Both are fixed in the
current file, built by reading the XML's actual transition graph, not by
trusting an existing translation.

Single-client tx path (`N=1`, `CAP=2`) — see
[`../tla/README.md`](../tla/README.md) for the same design translated
into TLA+/PlusCal (built independently from the XML, not from this file).

## File

[`echo_server_tx.smv`](echo_server_tx.smv) — one `MODULE main`, no
sub-modules. `Client`, `Tx_virt`, `Driver`, `Device` are each represented
by their own local state (a `pc_*` enum plus a handful of local
variables) living directly in `main`, coordinated by an explicit
`turn : {client, virt, driver, device}` scheduler variable.

`Driver`/`Device` are translated in full, including every rx-side
label/variable (`rx_provide`, `rx_provide_arm`, `rx_provide_recheck`,
`hw_rx_done`, `booted`, `in_irq`, `enqueued_rx`), even though nothing in
this file produces real rx traffic (`Copy`/`Rx_virt` aren't modelled) —
`Driver`'s boot sequence genuinely detours through
`rx_provide`/`rx_provide_recheck` before ever reaching `tx_provide`
(matches Uppaal's unconditional `Init -> Rx_provide` transition), and
every completion IRQ genuinely checks both tx and rx rings (matches real
hardware's shared-interrupt-line semantics). `Client`'s own rx side
(`process_rx`/`Reprocess_rx`, which depends on `Copy`) is excluded —
nothing in this project's Spin/NuSMV/TLA+ files models `Copy` at all,
unlike `Driver`/`Device`'s rx side, which shares the same process
boundary as their (modelled) tx side.

## Design notes

**NuSMV's `DEFINE` is not a parameterized macro.** First draft tried
`Empty(h, t) := (t - h + 4) mod 4 = 0;` intending to call it as
`Empty(cf_head, cf_tail)`, `Empty(ca_head, ca_tail)`, etc. NuSMV rejected
this with a parse error — `DEFINE` binds a name to one fixed expression,
not a function of arguments. Fixed by inlining the ring-buffer-emptiness
check at every call site instead.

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
!virt_enabled & !driver_enabled & !device_enabled;`, checked with
`SPEC AG !deadlock_state` — the direct analogue of Uppaal's
`A[] not deadlock`. When `deadlock_state` holds, `turn`'s `next()` has a
harmless `TRUE : turn` self-loop fallback (needed so the transition
relation stays total and NuSMV's own machinery doesn't also flag it as a
totality violation) — the actual property is entirely carried by the
explicit `SPEC`, not by that fallback.

**Static range checking is syntactic, not reachability-aware.** A
`next()` case doing e.g. `drv_i + 1` on a `drv_i : 0..2` variable needs an
explicit `drv_i < CAP` guard even where reachability alone would rule out
overflow — NuSMV's range checker doesn't know that; it checks whether the
*raw* declared domain of every variable in the guard could produce an
out-of-range result, independent of reachability.

## Properties checked

**Deadlock-freedom** (`SPEC AG !deadlock_state`) — in plain English: *the
system can never get stuck*. No matter what sequence of sends,
completions, and notifications happens, there's always at least one
process that still has something it can legally do next. This is the
property this whole exercise is actually about — the same question
Uppaal's `A[] not deadlock` asks of its own model.

**Buffer conservation** (`INVARSPEC`) — in plain English: *no buffer is
ever silently created or destroyed*. The total count across every
tx-path queue — including `hw_tx`/`hw_tx_used`, since a buffer in flight
through the modelled hardware is still a real buffer (omitting them was a
real gap found and fixed in the Uppaal model this session; this file is
built with them from the start) — always adds up to `CAP`, no matter how
buffers get passed around. This isn't the property we actually care about
proving — it's a sanity check *on the model itself*: a buggy model that
leaked buffers into the void could easily end up "deadlock-free" for the
wrong reason (nothing left to do because there's nothing left, period),
and this rules that out.

Scope caveat: this only holds because this model covers just the tx path.
The full system has a real, *intentional* buffer leak on the rx side —
`Copy`'s `drop_a_buffer()`, mirroring a genuine bug in `rx_return()`'s
malformed-offset branch in the real driver code, present in
`../uppaal/echo_server.xml`. A conservation invariant over the *whole*
system would need to allow for that one documented path, not assert the
count never drops. It's a coincidence of scope, not a claim that the
whole protocol never loses a buffer anywhere.

## Results

**Abandoned, not completed.** The corrected (`Driver`/`Device`-split,
`Tx_return`-capacity-guard-fixed) design was run for ~5.4 hours of CPU
time and grew to ~15 GB resident with no intermediate progress reported
(NuSMV's BDD-based reachability doesn't print anything until it finishes)
— killed when system free RAM dropped below 500 MB, the same
memory-safety threshold applied to the abandoned Spin tx-path
verification (see `../spin-updated/README.md`). Not retried; this
model's `N=1` state space appears to need substantially more resources
than either Spin or TLA+/TLC needed for the equivalent design (TLA+
finished the same check in 3m48s — see `../tla/README.md`), for reasons
not investigated further (possibly BDD variable ordering, not yet tuned
for this specific `Driver`/`Device` variable set the way the two-client
Spin/NuSMV models' ordering was tuned in an earlier investigation).

## Two-client extension

Not yet built. A `Driver`/`Device`-correct, capacity-guard-correct
two-client NuSMV model would need the same treatment
[`../tla/echo_server_tx_2client.tla`](../tla/echo_server_tx_2client.tla)
already got: a real `Client` array, `Tx_virt`'s provide/return/notify
directions doing genuine per-client work (a `cid` sweep, a
capacity-guarded client pick, a `notify_idx` sweep) rather than a
single-client special case, translated directly from
`../uppaal/echo_server.xml` at `N=2` — not extended from this file's
`N=1` design by hand-duplication.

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
