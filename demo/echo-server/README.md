# Model Checking Echo Server: Uppaal vs. Spin vs. Fiducia
Echo server is an important example of demonstrating the network subsystem in Lios OS, which echos back UDP and TCP traffic received on pre-configured ports. The network subsystem is shared between multiple clients, where the network signling protocol ensures the delivery of network data correctly and safety. Spin model checker was used to check the correctness of the signling protocal design and ensures the protocol design is deadlock free. However, the model is manually built and checked to make sure it is consistent with the implementation, and also suffer from state space explosion problem. In this project, Fiducia would try to combat both problem. Since the chosen model checker backend is Uppaal, we start with a manually built Uppaal model as the reference model, and manually compare with the exisiting spin model for consistency, before we move on the automated process.

## Project Setup
1. [Echo Server Documentation and Codebase](https://github.com/au-ts/sddf/tree/main/examples/echo_server)
2. [Network Signling Protocol](https://github.com/au-ts/sddf/blob/main/docs/network/network.md#network-signalling-protocol)
3. [sDDF Signaling Protocol](https://github.com/au-ts/sddf/blob/main/docs/developing.md#signalling-protocol)
4. Spin Model of Signaling Protocol: vendored at [`spin/`](spin/), snapshotted from [au-ts/sddf@5f5b7a1](https://github.com/au-ts/sddf/tree/5f5b7a132ae62b85c17e592c6cfb80f45c4287fd/examples/echo_server/models) (2026-07-01) — see upstream for the live version
5. [Using Model Checking to Develop and Verify Inter-Component Signalling Protocols — Courtney Darville](https://www.youtube.com/watch?v=4ESGgf80lcg)

### Tools Used
1. [Uppaal Model Checker](https://uppaal.org/)
2. [Spin Tool](https://github.com/nimble-code/Spin)

Installation and usage instructions for both: [mc_cheatsheet.md](mc_cheatsheet.md).

## What you can check

`echo_server_signalling.xml` embeds
four queries:

### Q1. Deadlock-freedom

The system never gets permanently stuck.

```
A[] not deadlock
```

### Q2. Reachability

The system can actually transmit a packet.

```
E<> tx_client_active > 0
```

### Q3. Cycle-with-bounded-buffers (Wf2)

The RX active/free queues can both fill without deadlocking.

```
E<> (rx_eth_active == N_CLI && rx_eth_free == N_CLI)
```

### Q4. Buffer bounds

No queue ever exceeds its declared capacity.

```
A[] rx_eth_active <= N_CLI && rx_eth_free <= N_CLI && tx_client_active <= N_CLI
```

## Model to Implementation Correspondance

Each Promela model in this directory abstracts the **signalling protocol**
(queue head/tail bookkeeping, `notify`/signal-on-transfer decisions) of a
neighbouring pair (or triple) of networking components in the echo server
system, as built for `qemu_virt_aarch64`. This table maps each model to the
C source it corresponds to.

Each Promela model has an isolated UPPAAL counterpart only where UPPAAL
splits the signalling protocol along the same RX/TX boundary; the remaining
UPPAAL models (`client`, `copy`, `driver` equivalents) are only checked as
part of the full-system model, [`echo_server_signalling.xml`](uppaal/echo_server_signalling.xml).

### Components

| Component | C implementation | Key functions |
|---|---|---|
| `eth driver` | [drivers/network/virtio/common/ethernet.c](/drivers/network/virtio/common/ethernet.c) | `notified()` ([:457](/drivers/network/virtio/common/ethernet.c#L457)), `init()` ([:411](/drivers/network/virtio/common/ethernet.c#L411)); RX signal to virt_rx at [:189-191](/drivers/network/virtio/common/ethernet.c#L189-L191), TX signal to virt_tx at [:289-291](/drivers/network/virtio/common/ethernet.c#L289-L291) |
| `virt rx` | [network/components/virt_rx.c](/network/components/virt_rx.c) | `notified()` ([:178](/network/components/virt_rx.c#L178)), `init()` ([:184](/network/components/virt_rx.c#L184)); per-client notify at [:123-125](/network/components/virt_rx.c#L123-L125), notify-driver-free at [:171](/network/components/virt_rx.c#L171) |
| `virt tx` | [network/components/virt_tx.c](/network/components/virt_tx.c) | `notified()` ([:132](/network/components/virt_tx.c#L132)), `init()` ([:138](/network/components/virt_tx.c#L138)); notify-driver-active at [:89](/network/components/virt_tx.c#L89), per-client notify at [:125-127](/network/components/virt_tx.c#L125-L127) |
| `copy` | [network/components/copy.c](/network/components/copy.c) | `notified()` ([:92](/network/components/copy.c#L92)), `init()` ([:97](/network/components/copy.c#L97)); notify-client at [:81-83](/network/components/copy.c#L81-L83), notify-virt(free) at [:86](/network/components/copy.c#L86) |
| `client` | [examples/echo_server/echo.c](/examples/echo_server/echo.c) | `notified()` ([:82](/examples/echo_server/echo.c#L82)), `init()` ([:59](/examples/echo_server/echo.c#L59)) |

### Spin/Uppaal models to components

Components modelled reference the rows in the [Components](#components) table above.

| Spin model | Uppaal model | Components modelled |
|---|---|---|
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_DRIVER` | | `virt tx`, `virt rx`, `eth driver`, device |
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_VIRT_RX` | | copy0, `virt rx`, `eth driver` (1 client — see note below) |
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_VIRT_TX` | | client0, `virt tx`, `eth driver` |
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_COPY` | | `client`, `copy`, `virt rx` |
| [`echo_server.pml`](spin/echo_server.pml) `-DMODEL_CLIENT` | | `client`, `copy`, `virt tx` |
| [`echo_server.pml`](spin/echo_server.pml) *(no flag, `MODEL_FULL`)* | | `client`, `copy`, `virt tx`, `virt rx`, `eth driver`, device — full-system composition of all rows above; see [spin/README.md](spin/README.md#model_full--new-coverage-fixed-in-290) and [#290](https://github.com/fiducia-lang/fic/issues/290) |

`MODEL_VIRT_RX` only ever verifies **one** client (`copy0`). The original
`virt_rx/RxOnly.pml` has a second, `copy1`, fully written out but entirely
commented out — its own header comment explains why: `// - Impossible to
verify two clients simultaneously in exhaustive mode` (state-space
explosion). A 2-client experiment was tried anyway — see [Additional
experiments](#additional-experiments) below.

## Notes

- All signal decisions in the C code funnel through `net_require_signal_active()`
  / `net_require_signal_free()` (defined in the shared queue library), which
  is exactly the condition the models check before transitioning on a
  `notification` channel — this is the piece of logic the models exist to
  verify is deadlock-free.
- The system-wide `<channel>` graph in
  [`build/echo_server.system`](build/echo_server.system) is the concrete
  instantiation of the same neighbour relationships the models abstract
  (e.g. `ethernet_driver` &harr; `net_virt_rx`/`net_virt_tx` &harr;
  `client*_net_copier` &harr; `client*`).
- `eth_driver.elf` is built from `drivers/network/virtio/mmio` +
  `drivers/network/virtio/common` for this board (`qemu_virt_aarch64`); other
  boards substitute a different driver directory under `drivers/network/`,
  but the signalling protocol — and thus the `driver/RxTx-SetLoop.pml` model
  — is shared across all of them via the common queue library.


## Compare with SPIN

### Deadlock-freedom

All 5 configs below are now one file, [`spin/echo_server.pml`](spin/echo_server.pml),
selected via `-DMODEL_*`. See [spin/README.md](spin/README.md) for exact
commands and the full conformance breakdown — Table 1 there covers the 4
configs verified with a plain deterministic/exact search (`MODEL_CLIENT`,
`MODEL_COPY`, `MODEL_VIRT_RX`, `MODEL_VIRT_TX`), all now confirmed **exact**
matches against their original file (same state-vector width, same DFS
depth, same total states stored — not just "close"). Table 2 covers
`MODEL_DRIVER` and `MODEL_FULL`, which need `-DBITSTATE` (a probabilistic
technique) because their state spaces are too large for exact search to
finish in practical time/memory on this machine.

| Model                     | Result      | States (merged = original) | Memory (merged / original) | Speed (merged / original) |
|---------------------------|-------------|--------|--------|-------|
| `-DMODEL_COPY`            | pass, exact match | 9,375,030 | 1,431 / 1,431 MiB | 5.5 / 5.9 s |
| `-DMODEL_VIRT_TX` (1 client) | pass, exact match | 9,289,340 | 1,469 / 1,469 MiB | 5.2 / 5.2 s |
| `-DMODEL_CLIENT`          | pass, exact match | 48,706,577 | 9,053 / 10,299 MiB | 39.4 / 38.4 s |
| `-DMODEL_VIRT_RX` (1 client) | pass, exact match | 71,518,735 | 9,516 / 11,804 MiB | 60.9 / 59.2 s |
| `-DMODEL_DRIVER` (BITSTATE) | pass (both, this run) | 74,462,202 | 11,042 / 11,800 MiB | 76.4 / 74.1 s |
| *(no flag)* `MODEL_FULL` (new, BITSTATE, fixed in #290) | **pass, 0 errors** | 80,021,203 (no original) | 18,984 / n/a | 123.4 s / n/a |

Components modelled per config are in the [Spin/Uppaal models to
components](#spinuppaal-models-to-components) table above — not repeated
here. Memory is peak resident set size (`/usr/bin/time -l`'s `maximum
resident set size`), speed is wall-clock (`real`); both sides freshly
measured on this run, checked out from `main` for the "original" column
(the 5 per-file models still exist there — this PR only removes them from
`main`, it hasn't merged yet).

The two bigger models (`CLIENT`, `VIRT_RX`) are noticeably **more**
memory-efficient in the merged file than in their originals (−12% / −19%)
despite exploring the exact same states — the gap's rough size matches
the POR-disabled cost measured in [spin/README.md](spin/README.md)'s
Space-reduction technique comparison, so a plausible
(not yet confirmed) explanation is that the merged file's `#ifdef`
structure interacts differently with Spin's static POR-eligibility
analysis than the originals' plain, unconditional source, even though the
selected branch's runtime behavior is identical. Speed is a wash across
every row (differences are within the same `-DBITSTATE` run-to-run noise
[spin/README.md](spin/README.md) documents for `MODEL_DRIVER`).

`MODEL_DRIVER`'s separate RX-path-only / TX-path-only splits (previously
0.24 s / 0.15 s, via manually commenting out lines in the old `driver/RxTx.pml`)
aren't reproduced by the merged model's flags — `MODEL_DRIVER` now always
verifies the whole driver (both paths) together. `MODEL_FULL` is new
coverage this merge introduces; it originally failed (root cause: an
`init`-block TX buffer double-count, not a regression in any of the 5
passing rows above) and is now fixed — see
[#290](https://github.com/fiducia-lang/fic/issues/290) and
[spin/README.md](spin/README.md#model_full--new-coverage-fixed-in-290) for
the full root-cause writeup.

### Additional experiments

Exploratory follow-ups beyond the core conformance table above — not
needed to verify the merge itself, but useful data gathered while
answering review questions.

| Experiment | Technique | States | Depth reached | Memory | Speed | Result |
|---|---|---|---|---|---|---|
| `MODEL_FULL` retry, no `-DBITSTATE` (pre-fix) | exact search | 241 | 239 (fail) | ~130 MiB (at `-m1000`) | 0 s | **fail — invalid end state**, identical to the `-DBITSTATE` run above |
| 2-client `VIRT_RX` (`copy0`+`copy1`) | `-DBITSTATE` | 77,706,495 | 34,666,777 | 9,043 MiB (peak RSS) | 71–72 s | **pass, 0 errors** |

**`MODEL_FULL` retry (pre-fix, historical).** Confirmed the original
failure was a genuine, deterministic protocol violation, not a
`-DBITSTATE` hash-collision artifact, and that the model was never
actually memory-constrained (the 6,885 MiB pre-fix figure was almost
entirely unneeded DFS-stack pre-allocation). Full root-cause writeup:
[#290](https://github.com/fiducia-lang/fic/issues/290#issuecomment-5098704563).
The underlying bug (an `init`-block TX buffer double-count) is now fixed —
see the Deadlock-freedom table above and
[spin/README.md](spin/README.md#model_full--new-coverage-fixed-in-290).

**2-client `VIRT_RX`.** The original `virt_rx/RxOnly.pml`'s header only
rules out *exhaustive* verification of the 2-client case (`copy0`+`copy1`)
— it doesn't say the case is untestable outright, so it was worth trying
with a different technique. Confirmed the exhaustive claim directly first:
uncommented `copy1` exactly as already written (`CLIENT_NUM 2`, no logic
changes), and even at a shallow `-m10000` depth cap, plain exact search hit
~39M states and ~3.9 GiB in 30 seconds with memory still climbing, no sign
of converging. Switched to `-DBITSTATE` (fixed-size hash table, bounded
memory regardless of true state-space size) instead, and it **passes with
0 errors** — reproduced identically across two independent fresh
`spin`/`gcc` runs (same state count, same depth, same 0 errors; this
particular model+seed combination happens to be stable, unlike the
hash-collision variance seen elsewhere in this doc for `MODEL_DRIVER`).
Caveat: `-DBITSTATE` is probabilistic — a hash collision could in
principle hide a violation — so this is meaningfully weaker evidence than
the bit-for-bit exact results in the Deadlock-freedom table, and doesn't
retroactively make the exhaustive claim wrong (exhaustive genuinely wasn't,
and still isn't, viable here). But it's the first time the 2-client case
has been checked *at all*, and it found nothing.

Also tried Spin's space-reduction techniques (POR, state-vector
compression, and an aggressive-POR variant for `MODEL_DRIVER`) against
these models — moved to [spin/README.md](spin/README.md) alongside the
rest of the technique-level detail, rather than duplicated here.

UPPAAL results for this query are omitted for now (models pending refactor).

The last five SPIN models (`client`, `copy`, `driver`) have no isolated
UPPAAL counterpart — their nearest match is the full-system model.

### Reachability (Q2)

| Checker | Model | Result | States | Memory | Speed |
|---------|-------|--------|--------|--------|-------|
| UPPAAL  |       |        |        |        |       |

No SPIN equivalent — the SPIN models check deadlock-freedom only.

### Cycle-with-bounded-buffers / Wf2 (Q3)

| Checker | Model | Result | States | Memory | Speed |
|---------|-------|--------|--------|--------|-------|
| UPPAAL  |       |        |        |        |       |

No SPIN equivalent.

### Buffer bounds (Q4)

| Checker | Model | Result | States | Memory | Speed |
|---------|-------|--------|--------|--------|-------|
| UPPAAL  |       |        |        |        |       |

No SPIN equivalent.

### Conservation invariant

| Checker | Model | Result | States | Memory | Speed |
|---------|-------|--------|--------|--------|-------|
| UPPAAL  |       |        |        |        |       |
| UPPAAL  |       |        |        |        |       |

No SPIN equivalent.

