# Model Checking Echo Server: Uppaal vs. Spin vs. NuSMV vs. TLA+

The echo server's network subsystem is shared between multiple clients; a
signalling protocol (queue head/tail bookkeeping, notify-on-transfer
decisions) ensures data is delivered correctly and deadlock-free. This
directory model-checks that protocol across four tools, using
[`uppaal/echo_server.xml`](uppaal/echo_server.xml) as the reference model
and translating it into each other tool directly from the XML (not from
another tool's translation — see each tool's own README for why that
distinction has mattered in practice).

## Project setup

1. [Echo Server Documentation and Codebase](https://github.com/au-ts/sddf/tree/main/examples/echo_server)
2. [Network Signalling Protocol](https://github.com/au-ts/sddf/blob/main/docs/network/network.md#network-signalling-protocol)
3. [sDDF Signalling Protocol](https://github.com/au-ts/sddf/blob/main/docs/developing.md#signalling-protocol)
4. Spin model of the signalling protocol: vendored at [`spin/`](spin/), snapshotted from [au-ts/sddf@5f5b7a1](https://github.com/au-ts/sddf/tree/5f5b7a132ae62b85c17e592c6cfb80f45c4287fd/examples/echo_server/models) (2026-07-01) — see upstream for the live version
5. [Using Model Checking to Develop and Verify Inter-Component Signalling Protocols — Courtney Darville](https://www.youtube.com/watch?v=4ESGgf80lcg)

## Tools and where their work lives

| Tool | Directory | What it covers |
|---|---|---|
| Uppaal | [`uppaal/`](uppaal/README.md) | Reference model — all 6 templates (`Client`, `Copy`, `Tx_virt`, `Driver`, `Rx_virt`, `Device`); tx-path deadlock-freedom and buffer-conservation queries at `N=1` |
| Spin (vendored) | [`spin/`](spin/README.md) | Conformance check of a merged model against 5 original per-component files; `-DBITSTATE` experiments on the two components too large for exact search |
| Spin (tx-path) | [`spin-updated/`](spin-updated/README.md) | A from-Uppaal tx-path translation (`Client`/`Tx_virt`/`Driver`/`Device`) — built, then verification abandoned (see below) |
| NuSMV | [`nusmv/`](nusmv/README.md) | Symbolic (BDD-based) translation of the tx-path model, directly from Uppaal |
| TLA+/PlusCal | [`tla/`](tla/README.md) | Explicit-state (TLC) translation of the tx-path model, directly from Uppaal, single- and two-client |
| PINS/LTSmin | [`PINS/`](PINS/README.md) | Cross-tool checking via LTSmin's common backend — SpinS (Promela front-end) built and run; Uppaal front-end (`opaal`) blocked, see below |

Installation and usage instructions: [mc_cheatsheet.md](mc_cheatsheet.md)
(Uppaal, Spin); each tool's own README for NuSMV/TLA+/LTSmin, which aren't
covered there.

## What's verified, by scope

### Properties checked: Q1 (deadlock-freedom) and Q2 (buffer conservation)

Every tx-path model in the table below is checked against the same two
properties, regardless of tool:

- **Q1 — deadlock-freedom.** *The system can never get stuck.* Whatever
  sequence of sends, completions, and notifications occurs, at least one
  process always has something it can still legally do. This is the
  property the whole exercise is actually about — Uppaal's `A[] not
  deadlock`, Spin's default invalid-end-state check, NuSMV's
  `SPEC AG !deadlock_state`, and TLC's default check are all the same
  question asked in each tool's own idiom.
- **Q2 — buffer conservation.** *No buffer is ever silently created or
  destroyed.* The total count across every tx-path queue — including a
  buffer in flight through the modelled hardware (`hw_tx`/`hw_tx_used`) —
  always equals `N*CAP`, no matter how buffers get passed around. This
  isn't the property of actual interest; it's a sanity check on the model
  itself, ruling out a model that's "deadlock-free" only because it
  quietly leaked buffers into nowhere and ran out of things to do. Uppaal
  checks this as its own separate `INVARSPEC`-style query (so it gets its
  own state count below); NuSMV and TLA+/TLC check it as an invariant
  alongside deadlock-freedom in the same search (one combined result, not
  two).

Each tool's own README has the full detail — exact formulas, design notes,
and (for Uppaal) two additional debugging queries kept as documented
counterexamples. Raw state counts are never compared *across* tools here
(different dedup/state-representation semantics — confirmed repeatedly
across this whole project); only the count of visited states *within* one
tool's own run is reported, plus pass/fail.

### Tx path, single client (`N=1`, `CAP=2`)

Uppaal checks Q1/Q2 as two separate queries (separate `verifyta`
invocations, hence two numbers per cell below, `Q1 / Q2`); NuSMV and
TLA+/TLC check both properties together in one combined search, so they
report a single number covering both.

| Tool | States | Memory | Time | Result |
|---|---|---|---|---|
| Uppaal | 7,779,188 / 7,779,188 | 619.6 MB / 620.7 MB | 69.07 s / 46.48 s | **pass / pass** |
| TLA+/TLC | 23,412,374 (combined) | not reported | 3m48s | **pass** |
| NuSMV | — | — | — | **abandoned** (~5.4h CPU, ~15GB resident, killed on RAM-safety grounds) |
| Spin | — | — | — | **abandoned** (9GB resident, unsafe memory risk) |

### Tx path, two clients (`N=2`, `CAP=2`)

| Tool | States | Memory | Time | Result |
|---|---|---|---|---|
| Uppaal | see [`uppaal/README.md`](uppaal/README.md) | | | |
| TLA+/TLC | 2,260,689,675 (partial) | not reported | ~15h (killed) | **abandoned** — no convergence, RAM-safety kill |
| NuSMV | — | — | — | **not attempted** (judged intractable) |
| Spin | — | — | — | **not attempted** (never rebuilt to the current design) |

Dashes mean the run was never attempted or never got far enough to report
a number, not that the value is zero. Uppaal's exact formulas (including
two further debugging variants kept as documented counterexamples) live
in [`uppaal/README.md`](uppaal/README.md), not repeated here.

### Full system (all 6 templates: `Client`, `Copy`, `Tx_virt`, `Driver`, `Rx_virt`, `Device`)

- **Spin (`MODEL_FULL`)**: fails immediately — an invalid end state at
  depth 239, from a real, tracked protocol-desync bug between `CLIENT` and
  `COPY`, not a model-checking limitation. Full writeup:
  [`spin/README.md`](spin/README.md#model_full--new-coverage-currently-fails),
  [#290](https://github.com/fiducia-lang/fic/issues/290).
- **Uppaal**: attempted in an earlier session, not concluded — the
  `Notify(id)`/hardware-ring design went through several iterations, the
  last of which was still running when last checked. Not reconfirmed
  since; the current `echo_server.xml` `system` line is scoped to the tx
  path only (matching this session's work), not the full 6-template
  composition.
- **NuSMV/TLA+**: not attempted at this scope.

### Original Spin model conformance (merged file vs. 5 originals)

Unrelated to the tx-path translation work above — a separate check that
merging 5 originally-independent `-DMODEL_*` Promela files into one
`spin/echo_server.pml` didn't change verified behavior. **4 of 5 configs
pass with an exact state-count/depth/memory match**; `MODEL_DRIVER` needed
`-DBITSTATE` (state space too large for exact search) and that result
turned out to be unreliable (hash factor ≈ 2.5, true state count roughly
186x higher than reported) once checked properly. Full tables and the HF
correction: [`spin/README.md`](spin/README.md).

## Unsuccessful attempts, summarized

- **Spin tx-path verification (both client counts)** — abandoned; real
  memory risk on this machine, not a fundamental limitation. →
  [`spin-updated/README.md`](spin-updated/README.md)
- **`MODEL_DRIVER`'s `-DBITSTATE` result** — technically "passed" but
  unsound; hash factor was never checked at the time, and correcting it
  reveals a state space too large for this technique on this machine. →
  [`spin/README.md`](spin/README.md)
- **Spin `MODEL_FULL`** — fails on a real protocol bug (not a checker
  limitation) between `CLIENT` and `COPY`. → [#290](https://github.com/fiducia-lang/fic/issues/290)
- **Uppaal → PINS via `opaal`** — blocked before it starts; the tool
  depends on Bazaar/Launchpad hosting and Python 2, both effectively
  dead. → [`PINS/known_issues.md`](PINS/known_issues.md)
- **NuSMV single-client tx-path (corrected design)** — abandoned; ~5.4h
  CPU, ~15GB resident, no intermediate progress reported, killed on
  RAM-safety grounds. → [`nusmv/README.md`](nusmv/README.md)
- **NuSMV 2-client tx-path** — not attempted, judged intractable given
  this project's prior 2-client BDD-variable-ordering experience. →
  [`nusmv/README.md`](nusmv/README.md)
- **TLA+/TLC 2-client tx-path** — abandoned; ~15h, 2.26 billion distinct
  states with no sign of converging, killed on RAM-safety grounds. →
  [`tla/README.md`](tla/README.md)

## Component ↔ implementation correspondence

Each model abstracts the **signalling protocol** (queue head/tail
bookkeeping, notify-on-transfer decisions) of a neighbouring pair/triple
of real networking components, as built for `qemu_virt_aarch64`.

| Component | C implementation | Key functions |
|---|---|---|
| `eth driver` | [drivers/network/virtio/common/ethernet.c](/drivers/network/virtio/common/ethernet.c) | `notified()` ([:457](/drivers/network/virtio/common/ethernet.c#L457)), `init()` ([:411](/drivers/network/virtio/common/ethernet.c#L411)) |
| `virt rx` | [network/components/virt_rx.c](/network/components/virt_rx.c) | `notified()` ([:178](/network/components/virt_rx.c#L178)), `init()` ([:184](/network/components/virt_rx.c#L184)) |
| `virt tx` | [network/components/virt_tx.c](/network/components/virt_tx.c) | `notified()` ([:132](/network/components/virt_tx.c#L132)), `init()` ([:138](/network/components/virt_tx.c#L138)) |
| `copy` | [network/components/copy.c](/network/components/copy.c) | `notified()` ([:92](/network/components/copy.c#L92)), `init()` ([:97](/network/components/copy.c#L97)) |
| `client` | [examples/echo_server/echo.c](/examples/echo_server/echo.c) | `notified()` ([:82](/examples/echo_server/echo.c#L82)), `init()` ([:59](/examples/echo_server/echo.c#L59)) |

All signal decisions in the C code funnel through
`net_require_signal_active()`/`net_require_signal_free()` (the shared
queue library) — exactly the condition every model checks before
transitioning on a notify channel. This is the piece of logic every model
in this directory exists to verify is deadlock-free.
