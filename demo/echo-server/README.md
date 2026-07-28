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
| [`echo_server.pml`](spin/echo_server.pml) *(no flag, `MODEL_FULL`)* | | `client`, `copy`, `virt tx`, `virt rx`, `eth driver`, device — full-system composition of all rows above; currently fails, see [spin/README.md](spin/README.md#model_full--new-coverage-currently-fails) and [#290](https://github.com/fiducia-lang/fic/issues/290) |

`MODEL_VIRT_RX` only ever verified **one** client (`copy0`). The original
`virt_rx/RxOnly.pml` this reproduces has a second, `copy1`, fully written
out — but entirely commented out, dead code, never compiled or run. Its
own header comment says why: `// - Impossible to verify two clients
simultaneously in exhaustive mode` (state-space explosion). So "copy0,
copy1" in earlier versions of this table overstated what was actually
verified — corrected here to just `copy0`. (A 2-client experiment was
tried anyway — see [Additional experiments](#additional-experiments)
below.)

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

| Model                     | Components                                        | Result      | States (merged = original) | Memory | Speed |
|---------------------------|-----------------------------------------------------|-------------|--------|--------|-------|
| `-DMODEL_COPY`            | Client, copy, virt_rx                                | pass, exact match | 9,375,030 | 1,431 MiB | 5.5 s |
| `-DMODEL_VIRT_TX` (1 client) | Client0, virt_tx, eth                              | pass, exact match | 9,289,340 | 1,469 MiB | 5.2 s |
| `-DMODEL_CLIENT`          | Client, copy, virt_tx                                | pass, exact match | 48,706,577 | 9,053 MiB | 39.4 s |
| `-DMODEL_VIRT_RX` (1 client) | Copy0, virt_rx, eth                         | pass, exact match | 71,518,735 | 9,516 MiB | 60.9 s |
| `-DMODEL_DRIVER` (BITSTATE) | virt_tx, virt_rx, eth driver, device               | pass (both, this run) | 74,462,202 | 11,042 MiB | 76.4 s |
| *(no flag)* `MODEL_FULL` (new, BITSTATE) | client, copy, virt_tx, virt_rx, eth driver, device | **fail — invalid end state** | 241 (at fail; no original to compare) | 6,885 MiB | 0.8 s |

Memory is peak resident set size (`/usr/bin/time -l`'s `maximum resident set
size`), speed is wall-clock (`real`), both freshly measured on this run —
for the **merged** model only. The 5 original per-file models no longer
exist as separate compiles (deleted at the merge; git history only), so
there's nothing to re-benchmark them against; the States column above is
still the real originals-vs-merged conformance check, just captured before
these files were removed.

`MODEL_DRIVER`'s separate RX-path-only / TX-path-only splits (previously
0.24 s / 0.15 s, via manually commenting out lines in the old `driver/RxTx.pml`)
aren't reproduced by the merged model's flags — `MODEL_DRIVER` now always
verifies the whole driver (both paths) together. `MODEL_FULL`'s failure is
new coverage this merge introduces, not a regression in any of the 5
passing rows above — see [#290](https://github.com/fiducia-lang/fic/issues/290).

### Additional experiments

Exploratory follow-ups beyond the core conformance table above — not
needed to verify the merge itself, but useful data gathered while
answering review questions.

| Experiment | Technique | States | Depth reached | Memory | Speed | Result |
|---|---|---|---|---|---|---|
| `MODEL_FULL` retry, no `-DBITSTATE` | exact search | 241 | 239 (fail) | ~130 MiB (at `-m1000`) | 0 s | **fail — invalid end state**, identical to the `-DBITSTATE` run above |
| 2-client `VIRT_RX` (`copy0`+`copy1`) | `-DBITSTATE` | 77,706,495 | 34,666,777 | 9,043 MiB (peak RSS) | 71–72 s | **pass, 0 errors** |

**`MODEL_FULL` retry.** It fails fast (depth 239), so it was worth
checking whether `-DBITSTATE`'s probabilistic hashing had anything to do
with the failure — it doesn't: exact mode reproduces the identical invalid
end state at depth 239, 241 states, zero hash conflicts (there's no
hashing at all in exact mode), confirming this is a genuine, deterministic
protocol violation, not a `-DBITSTATE` false positive. The 6,885 MiB
reported in the Deadlock-freedom table above is almost entirely
`-m100000000`'s DFS-stack pre-allocation, sized for a depth limit the
search never needed — at `-m1000` (comfortably above the actual depth-239
failure point), the same exact result reproduces using ~130 MiB, confirming
the model itself was never actually memory-constrained; `-DBITSTATE` was
just inherited from copy-pasting `MODEL_DRIVER`'s command, which does need
it.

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

### Space-reduction technique comparison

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

Not attempted here: combining `-DCOLLAPSE`/`-DNOREDUCE` with `-DBITSTATE`
for `MODEL_DRIVER`/`MODEL_FULL` (the two models that already need
`-DBITSTATE` just to finish) — `-DCOLLAPSE` and `-DBITSTATE` are mutually
exclusive in Spin (compression only applies to exact state storage), and
`-DNOREDUCE` on top of `-DBITSTATE` for `MODEL_DRIVER` would need its own
100+ CPU-minute run per the exact-search attempt already noted above; noted
as further future work, not done here.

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

