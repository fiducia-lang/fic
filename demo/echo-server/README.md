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

| Spin model | Uppaal model | Components modelled | C implementation | Key functions |
|---|---|---|---|---|
| [`driver/RxTx.pml`](spin/driver/RxTx.pml) | *(none isolated — see full system)* | virt tx, virt rx, eth driver, device | [drivers/network/virtio/common/ethernet.c](/drivers/network/virtio/common/ethernet.c) | `notified()` ([:457](/drivers/network/virtio/common/ethernet.c#L457)), `init()` ([:411](/drivers/network/virtio/common/ethernet.c#L411)); RX signal to virt_rx at [:189-191](/drivers/network/virtio/common/ethernet.c#L189-L191), TX signal to virt_tx at [:289-291](/drivers/network/virtio/common/ethernet.c#L289-L291) |
| [`virt_rx/RxOnly.pml`](spin/virt_rx/RxOnly.pml) | [`echo_signalling_rxvirt.xml`](uppaal/echo_signalling_rxvirt.xml) (templates `Copy`, `RxVirt`, `Driver`) | copy0, copy1, virt rx, eth | [network/components/virt_rx.c](/network/components/virt_rx.c) | `notified()` ([:178](/network/components/virt_rx.c#L178)), `init()` ([:184](/network/components/virt_rx.c#L184)); per-client notify at [:123-125](/network/components/virt_rx.c#L123-L125), notify-driver-free at [:171](/network/components/virt_rx.c#L171) |
| [`virt_tx/TxOnly.pml`](spin/virt_tx/TxOnly.pml) | [`echo_signalling_txvirt.xml`](uppaal/echo_signalling_txvirt.xml) (templates `Client`, `TxVirt`, `Driver`) | client0, virt tx, eth | [network/components/virt_tx.c](/network/components/virt_tx.c) | `notified()` ([:132](/network/components/virt_tx.c#L132)), `init()` ([:138](/network/components/virt_tx.c#L138)); notify-driver-active at [:89](/network/components/virt_tx.c#L89), per-client notify at [:125-127](/network/components/virt_tx.c#L125-L127) |
| [`copy/RxOnly.pml`](spin/copy/RxOnly.pml) | *(none isolated — see full system)* | client, copy, virt rx | [network/components/copy.c](/network/components/copy.c) | `notified()` ([:92](/network/components/copy.c#L92)), `init()` ([:97](/network/components/copy.c#L97)); notify-client at [:81-83](/network/components/copy.c#L81-L83), notify-virt(free) at [:86](/network/components/copy.c#L86) |
| [`client/RxTx.pml`](spin/client/RxTx.pml) | *(none isolated — see full system)* | client, copy, virt tx | [examples/echo_server/echo.c](/examples/echo_server/echo.c) | `notified()` ([:82](/examples/echo_server/echo.c#L82)), `init()` ([:59](/examples/echo_server/echo.c#L59)) |
| *(no isolated Spin model)* | [`echo_server_signalling.xml`](uppaal/echo_server_signalling.xml) (templates `Client`, `Copy`, `TxVirt`, `RxVirt`, `Driver`) | client, copy, virt tx, virt rx, eth driver, device | all of the above | full-system composition of the components/functions listed in the rows above |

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

| Model                                                           | Components                                        | Result      | States | Memory | Speed      |
|------------------------------------------------------------------|-----------------------------------------------------|-------------|--------|--------|------------|
| `virt_rx/RxOnly` (1 client) / <span style="color:green">`echo_signalling_rxvirt`</span>    | Copy0, copy1, virt_rx, eth / <span style="color:green">Driver, RxVirt, Copy</span>    | pass / <span style="color:green">pass</span> | / |  / | 84.2 s / <span style="color:green">—</span> |
| `virt_tx/TxOnly` (1 client) / <span style="color:green">`echo_signalling_txvirt`</span>    | Client0, virt_tx, eth / <span style="color:green">Client, TxVirt, Driver</span>       | pass / <span style="color:green">pass</span> | / |  / | 7.08 s / <span style="color:green">—</span> |
| `client/RxTx`                                           | Client, copy, virt_tx                                | pass        |        |        | 54.3 s     |
| `copy/RxOnly`                                           | Client, copy, virt_rx                                | pass        |        |        | 7.76 s     |
| `driver/RxTx` (RX path)                                 | virt_tx, virt_rx, eth driver, device                  | pass        |        |        | 0.24 s     |
| `driver/RxTx` (TX path)                                 | virt_tx, virt_rx, eth driver, device                  | pass        |        |        | 0.15 s     |
| `driver/RxTx` (full, BITSTATE)                          | virt_tx, virt_rx, eth driver, device                  | pass        |        |        | 263 s      |
| <span style="color:green">`echo_server_signalling` (Q1, full system)</span> | <span style="color:green">Client, Copy, TxVirt, RxVirt, Driver</span> | <span style="color:green">pass</span> |        |        |            |

The last five SPIN models (`client`, `copy`, `driver`) have no isolated
UPPAAL counterpart — their nearest match is the full-system model.

### Reachability (Q2)

| Checker | Model                     | Result | States | Memory | Speed |
|---------|---------------------------|--------|--------|--------|-------|
| UPPAAL  | `echo_server_signalling`  | pass   |        |        |       |

No SPIN equivalent — the SPIN models check deadlock-freedom only.

### Cycle-with-bounded-buffers / Wf2 (Q3)

| Checker | Model                     | Result | States | Memory | Speed |
|---------|---------------------------|--------|--------|--------|-------|
| UPPAAL  | `echo_server_signalling`  | fail   |        |        |       |

No SPIN equivalent.

### Buffer bounds (Q4)

| Checker | Model                     | Result | States | Memory | Speed |
|---------|---------------------------|--------|--------|--------|-------|
| UPPAAL  | `echo_server_signalling`  | pass   |        |        |       |

No SPIN equivalent.

### Conservation invariant

| Checker | Model                     | Result | States | Memory | Speed |
|---------|---------------------------|--------|--------|--------|-------|
| UPPAAL  | `echo_signalling_rxvirt`  | pass   |        |        |       |
| UPPAAL  | `echo_signalling_txvirt`  | pass   |        |        |       |

No SPIN equivalent.

