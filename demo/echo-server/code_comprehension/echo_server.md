# sDDF echo_server: initial state of the free queues

Cross-PD summary, spanning `client0`
([code_reading_client.md](code_reading_client.md)), `client0_net_copier`
([code_reading_copy.md](code_reading_copy.md)), `net_virt_rx`, `net_virt_tx`
and the Ethernet driver. Source: [au-ts/sddf](https://github.com/au-ts/sddf),
pinned to commit `ff1e68992f0097a874f33c1d79780f1a66110dff`.

There are five `free` rings on the RX/TX path between `client0` and the
driver. Only three are ever pre-filled at boot (via `net_buffers_init`); the
other two start empty and only ever fill reactively. This is the full
picture, one row per ring:

| # | Free ring | Between | Seeded at boot? | By whom / where | Notes |
|---|---|---|---|---|---|
| 1 | `tx.free` | `client0` ↔ `net_virt_tx` | **Yes** | `client0`, `net_buffers_init(&net_tx_handle, 0)` — [`echo.c:69`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/examples/echo_server/echo.c#L69) | Full (512) only momentarily — DHCP's synchronous send (triggered inside `sddf_lwip_init()`, called two lines later) drains it to 511 before `echo.c`'s `init()` even returns |
| 2 | `rx_queue_cli.free` | `client0_net_copier` ↔ `client0` | **Yes** | `client0_net_copier`, `net_buffers_init(&rx_queue_cli, 0)` — [`copy.c:105`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L105) | Stays genuinely full (512) until the first real packet is copied through |
| 3 | `rx_queue_virt.free` | `net_virt_rx` ↔ `client0_net_copier` | **No** | — nobody seeds it | Starts empty; only ever fills reactively, as the copier hands consumed/dropped buffers back |
| 4 | `rx_queue_drv.free` | `net_virt_rx` ↔ Ethernet driver | **Yes** | `net_virt_rx`, `net_buffers_init(&state.rx_queue_drv, config.data.io_addr)` — [`virt_rx.c:199`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L199) | Base is `io_addr`, not `0` — these descriptors carry raw DMA addresses. Stays full until the driver starts arming hardware with them |
| 5 | `tx_queue_drv.free` | `net_virt_tx` ↔ Ethernet driver | **No** | — nobody seeds it | Same situation as #3: no fixed data region of its own; only ever carries buffers each client already minted into its own `tx_data` |

Each seeded ring is filled to *exactly* `capacity` by construction —
`net_buffers_init`'s loop bound is `queue->capacity`
([`queue.h:246-256`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/queue.h#L246-L256)),
the same value `net_queue_init` just set, so it always lands exactly on
`net_queue_full_free()` — never over (which would fail the full-check),
never under.

## The rule: data-region ownership, not producer/consumer role

It's tempting to guess "the consumer of a free ring seeds it" — that holds
for #1 and #2, but #4 breaks it (`net_virt_rx` seeds it while the *driver*
is that ring's consumer). The rule that actually holds across all five:

**A free ring is seeded iff some PD owns/maps a fixed data region and has
to assign the first batch of offsets into it. It's never seeded when it
only ever carries buffer identities that were already minted somewhere
else.**

- #1 — region = `client0`'s own `tx_data`. Minted by `client0` (its ring's consumer).
- #2 — region = `client0`'s `rx_data`, but `client0_net_copier` is the one that fixes the offset layout, since it's the trust boundary holding both mappings. Minted by the copier (its ring's consumer).
- #4 — region = the shared RX DMA staging buffer, owned/mapped in `net_virt_rx`'s own config. Minted by `net_virt_rx` (its ring's **producer**, not consumer).
- #3 and #5 — no dedicated region of their own. Every descriptor that ever appears on them is a hand-me-down identity, minted one hop away (#4's ring for #3, each client's own `tx_data` for #5). Nothing new to mint, so no seed step exists.
