<!--
    Copyright 2026, Fiducia/ANU

    SPDX-License-Identifier: BSD-2-Clause
-->

# PINS: cross-tool state-space checking via LTSmin

See the [parent README](../README.md) for what these models are and where
they came from.

## What PINS is

**PINS** (Partitioned Interface to the Next-State function) is
[LTSmin](https://github.com/utwente-fmt/ltsmin)'s common backend
abstraction — the layer that lets a single set of model-checking
algorithms (explicit-state, symbolic, distributed, multi-core) work
uniformly over models originally written in different input languages
(Promela, DVE, mCRL2, Uppaal timed automata, PNML, ProB's B/Event-B/TLA+,
...), by having each language's own front-end compile down to the same
PINS interface. The idea explored in this directory: since our Uppaal
model (`../uppaal/echo_server.xml`) and our Spin models
(`../spin*/*.pml`) both have PINS front-ends (`opaal` and SpinS
respectively), routing both through LTSmin's common backend opens the
door to genuine cross-tool equivalence/bisimulation checking (via
downstream tools like mCRL2's `ltscompare`), not just eyeballing separate
state counts.

## SpinS: the Promela2PINS compiler and checker

[SpinS](https://github.com/utwente-fmt/spins) is the actual tool used
here — a Java-based Promela-to-PINS compiler (University of Twente,
Formal Methods and Tools group). "Compiler and checker" because it does
both jobs: it compiles a `.pml` file into a PINS-conformant C shared
module, and LTSmin's own `prom2lts-seq`/`prom2lts-mc` drivers (part of
[LTSmin](https://github.com/utwente-fmt/ltsmin) itself, in
`src/pins2lts-seq`/`src/pins2lts-mc`) then link against that module to
actually run the state-space exploration/deadlock check — so from a
user's perspective, invoking `prom2lts-seq -d model.pml` both compiles and
checks in one step.

Not installed anywhere permanent yet — built from source in a session
scratchpad during this investigation (`git clone` + submodules for
`ltsmin`, which vendors `spins` as a submodule). See
[`known_issues.md`](known_issues.md) for what it took to get a working
build on this machine, and what it will and won't accept.

## File

[`echo_server_tx_single_ltsmin.pml`](echo_server_tx_single_ltsmin.pml) —
a SpinS-compatible variant of an **earlier** version of
[`../spin-updated/echo_server_tx_single.pml`](../spin-updated/echo_server_tx_single.pml)
(the merged-`ETH` design, since replaced there by a real `Driver`/`Device`
split). **Stale, not updated to match** — Spin verification work was
abandoned in favour of the NuSMV/TLA+ translations of the same Uppaal
model (`../nusmv/`, `../tla/`), so this file was never rebuilt against the
current design. Kept for its own historical value (the SpinS-compatibility
fixes below are still accurate *as fixes*, just applied to an outdated
base model) rather than deleted.

[`channel_struct_investigation/`](channel_struct_investigation/) — a
minimal isolated repro built to root-cause a state-count surprise found
along the way (see [`../spin-updated/myths_of_state_count.md`](../spin-updated/myths_of_state_count.md)).

## Known issues

See [`known_issues.md`](known_issues.md) — build problems specific to
this machine (Apple Silicon macOS) and Promela language constructs SpinS
doesn't support or gets wrong, collected in one place so the next attempt
doesn't have to rediscover them.
