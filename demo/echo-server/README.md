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

## Files

| File                            | Purpose                                                                                          |
|----------------------------------|---------------------------------------------------------------------------------------------------|
| `echo_server_signalling.xml`     | Full system: `Client`, `Copy`, `TxVirt`, `RxVirt`, `Driver` composed. The artefact for verification. `Driver` folds together the NIC (`device.fi`) and the driver (`eth_driver.fi`). |
| `echo_signalling_rxvirt.xml`     | Focused sub-model: `Driver`, `RxVirt`, `Copy` only — isolates the RX virtualiser's queue/notification-suppression logic (mirrors `virt_rx.fi`). |
| `echo_signalling_txvirt.xml`     | Focused sub-model: `Client`, `TxVirt`, `Driver` only — isolates the TX virtualiser's queue/notification-suppression logic (mirrors `virt_tx.fi`). |

The two sub-models use a `head`/`tail`/`signalled` queue struct, closer
to the real descriptor-ring + notification-flag implementation, for
comparison against the equivalent SPIN models (see "Cross-checking
against SPIN"). `echo_server_signalling.xml` uses a plain bounded
counter plus a `signal_*` boolean per channel — enough detail for the
application-layer composition property.

Queries are embedded in each XML's `<queries>` block — no separate
`.q` file to keep in sync. See [mc_cheatsheet.md](mc_cheatsheet.md)
for running the GUI / `verifyta`.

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

