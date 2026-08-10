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

## What each PD's buffer descriptors reference, and how far that reference travels

Every `net_buff_desc_t` (`{io_or_offset, len, oid}`) is a reference into a
data region, never packet bytes itself. Which region, whether a PD ever
touches the actual bytes, and whether the reference needs translating to
reach somewhere else, differs a lot per PD:

| PD | References | Touches bytes directly? | How far the reference travels |
|---|---|---|---|
| `client0` (RX) | offset into `rx_data`, owned/minted by `client0_net_copier` | Yes — reads the copied packet via its own vaddr | Stays local — only ever uses its own vaddr mapping, never translates for anyone else |
| `client0` (TX) | offset into `tx_data`, owned/minted by `client0` itself | Yes — writes the packet via its own vaddr | Starts local, but the *same offset* gets reused twice more downstream, by `virt_tx` |
| `client0_net_copier` | two regions at once: the shared driver/vswitch `rx_data[]` (its own config) and `client0`'s own `rx_data` | Yes, both — the only PD that `memcpy`s bytes across two genuinely distinct physical regions ([`copy.c:49`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L49)) | Neither reference travels further — the copier is the endpoint for both sides, since it's the one PD trusted to map the whole RX trust boundary at once |
| `net_virt_tx` | client's `tx_data` offset (owns no region of its own) | **No** — never reads/writes packet bytes, only ever computes addresses from the offset | Travels twice, for two different purposes: (1) offset + `virt_tx`'s own vaddr → `cache_clean`, a CPU-side operation needing the MMU; (2) offset + `io_addr` → an absolute physical address handed to the driver, bypassing the MMU entirely |
| Ethernet driver (RX) | its own DMA-owned buffer region (`network_virt_rx.elf`'s `config.data`) | Yes — hardware DMA writes incoming frame bytes directly into it | Doesn't travel *to* the driver — it already owns this region outright; `virt_rx`/the copier read *out of* it |
| Ethernet driver (TX) | whichever client's `tx_data` the rebased `io_addr` points to — owns no region of its own | Yes — hardware DMA reads the client's bytes directly | Travels furthest of any PD: originates in a client's private memory, gets rebased by `virt_tx`, and is finally dereferenced by hardware that isn't running in *any* PD's address space at all |

The asymmetry this makes explicit: **the driver owns a real buffer pool for
RX, but not for TX.** RX needs `Copy` precisely because the driver's DMA
pool is real, shared, driver-owned memory no single client can be trusted
to map directly. TX has no such pool — the driver just reads straight out
of whichever client sent the packet, via the address `virt_tx` computed —
which is also exactly why TX has no copier stage at all.

## Architecture: descriptor queues vs. concrete data regions

Every PD boundary above involves two different kinds of shared memory: a
*descriptor queue* (the `free`/`active` ring of `net_buff_desc_t` entries,
shared between exactly two PDs) and, separately, whichever *concrete data
region* those descriptors' offsets actually resolve into. They're not the
same thing and don't share a 1:1 relationship — several queues can point
into the same data region, and a data region's owner is often not either of
the two PDs sharing the queue that references it. Two clients shown
explicitly (not just "×N") to make the shared-singleton pattern concrete,
and DMA reads/writes now shown as their own edges, in red, distinct from
the plain descriptor-reference edges:

```mermaid
%% Subgraphs are declared client-1, center, client-0 — this renderer places
%% subgraphs in *reverse* declaration order left-to-right, so this ordering
%% is what actually puts client 0 on the left, matching the anchors below.
%% Verified empirically with mermaid-cli 11.16.0; don't "clean up" this
%% ordering without re-checking the rendered column order first.
graph LR
    subgraph PERCLIENT1["client 1"]
        direction LR
        D_TX1[("tx_data_1<br/>private")]
        CLIENT1["client_1<br/>echo.c / lib_sddf_lwip.c"]
        D_RXCLI1[("rx_data_1<br/>private")]
        COPY1["client_1_net_copier<br/>copy.c"]

        D_TX1 --> CLIENT1
        D_RXCLI1 --> COPY1
    end

    subgraph CENTER["Shared singletons + every queue, one instance total, serving every client"]
        direction TB
        VIRT_TX["net_virt_tx"]
        DRIVER["Ethernet driver"]
        VIRT_RX["net_virt_rx"]
        D_RXDRV[("driver's RX staging region<br/>shared, driver-owned")]

        Q_TX0{{"tx_cli[0] queue"}}
        Q_RXCLI0{{"rx_queue_cli[0]"}}
        Q_RXVIRT0{{"rx_queue_virt[0]"}}
        Q_TX1{{"tx_cli[1] queue"}}
        Q_RXCLI1{{"rx_queue_cli[1]"}}
        Q_RXVIRT1{{"rx_queue_virt[1]"}}
        Q_RXDRV{{"rx_queue_drv<br/>singleton"}}
        Q_TXDRV{{"tx_queue_drv<br/>singleton"}}

        VIRT_TX ~~~ DRIVER ~~~ VIRT_RX
    end

    subgraph PERCLIENT0["client 0"]
        direction LR
        CLIENT0["client_0<br/>echo.c / lib_sddf_lwip.c"]
        D_TX0[("tx_data_0<br/>private")]
        COPY0["client_0_net_copier<br/>copy.c"]
        D_RXCLI0[("rx_data_0<br/>private")]

        CLIENT0 --> D_TX0
        COPY0 --> D_RXCLI0
    end

    CLIENT0 ~~~ DRIVER
    DRIVER ~~~ CLIENT1

    Q_TX0 -.-> D_TX0
    Q_RXCLI0 -.-> D_RXCLI0
    Q_RXVIRT0 -.-> D_RXDRV
    Q_TX1 -.-> D_TX1
    Q_RXCLI1 -.-> D_RXCLI1
    Q_RXVIRT1 -.-> D_RXDRV
    Q_RXDRV -.-> D_RXDRV
    Q_TXDRV -.-> D_TX0
    Q_TXDRV -.-> D_TX1

    DRIVER ==>|DMA write| D_RXDRV
    DRIVER ==>|DMA read| D_TX0
    DRIVER ==>|DMA read| D_TX1

    linkStyle 17,18,19 stroke:#e33,stroke-width:2.5px,color:#e33

    classDef clientpair fill:#cfe2ff,color:#000
    classDef copypair fill:#d5f5d5,color:#000
    classDef driverpair fill:#fff2cc,color:#000
    classDef virttx fill:#7fd6d6,color:#000
    classDef virtrx fill:#e6a8da,color:#000
    classDef queueblock fill:#e0e0e0,color:#000

    class CLIENT0,D_TX0,CLIENT1,D_TX1 clientpair
    class COPY0,D_RXCLI0,COPY1,D_RXCLI1 copypair
    class DRIVER,D_RXDRV driverpair
    class VIRT_TX virttx
    class VIRT_RX virtrx
    class Q_TX0,Q_TX1,Q_RXCLI0,Q_RXCLI1,Q_RXVIRT0,Q_RXVIRT1,Q_RXDRV,Q_TXDRV queueblock
```

`client_0`/`client_1` now share one colour family (blue), and
`client_0_net_copier`/`client_1_net_copier` share another (green) — same
role, same colour, since instance number was never the interesting
distinction. `net_virt_tx` (teal) and `net_virt_rx` (magenta) get their own
colours too now, instead of staying neutral. Queues are now plain solid
blocks (light grey), no border colour — which endpoints share a queue is
already in its label, so the two-colour fill/border encoding wasn't pulling
its weight anyway. Every `classDef` now sets `color:#000` explicitly, since
that (not the borders) was the likely cause of invisible text — without it,
node text falls back to the surrounding theme's default, which can end up
light-on-light against a custom fill.

Overall layout is left-to-right (`graph LR`), three columns: `client 0` on
the left, `CENTER` (every shared singleton *and* every queue, all eight,
not just the ones that cross columns) in the middle, `client 1` on the
right. Only two invisible anchors establish that skeleton —
`CLIENT0 ~~~ DRIVER` and `DRIVER ~~~ CLIENT1` — since nesting all the
queues inside `CENTER` means Mermaid's own subgraph containment keeps them
clustered there, with no per-queue anchor chains needed at all.

The two client columns are deliberately mirrored, not identical: both use
`direction LR` internally, but the ownership edges run opposite ways —
`CLIENT0 --> D_TX0` (PD first, its data region to the right of it, i.e.
toward the centre column) versus `D_TX1 --> CLIENT1` (data region first,
PD to the right of *that*, i.e. the data region sits toward the centre
column and the PD sits toward the outer edge). Same idea, reflected — each
client's own data region ends up facing the shared infrastructure it
actually talks to, rather than both columns pointing the same absolute
direction. Inside `CENTER`, an invisible `VIRT_TX ~~~ DRIVER ~~~ VIRT_RX`
chain just orders the three shared PDs sensibly top-to-bottom. As before,
exact pixel-level placement is still up to the Mermaid renderer — these
anchors fix the topology, not the precise geometry.

Reading the "who tracks who" pattern off this:

- **Every queue is shared by exactly two PDs** (each maps the same physical
  memory at its own vaddr — the pattern already confirmed via `lldb` for
  every pair in this system), and every per-client queue (`tx_cli`,
  `rx_queue_cli`, `rx_queue_virt`) exists once *per client*, even though one
  side of it is always one of the shared singletons — `net_virt_tx` alone
  holds two separate `tx_cli` queue instances open in this diagram, one per
  client, not one shared queue serving both.
- **A queue's descriptors don't necessarily reference a region owned by
  either PD sharing that queue.** `rx_queue_drv` is shared by `net_virt_rx`
  and the driver, and its descriptors reference the driver's own staging
  region — that one *is* one of the two sharers. But `rx_queue_virt[i]` is
  shared by `net_virt_rx` and `client_i_net_copier`, and its descriptors
  *also* reference the driver's staging region — a PD (the driver) that
  isn't party to that queue at all.
- **One data region can be the target of more than one queue.** The
  driver's RX staging region is referenced by `rx_queue_virt[0]`,
  `rx_queue_virt[1]`, *and* `rx_queue_drv` — the one genuinely shared
  resource sitting behind three different queue relationships.
- **`tx_queue_drv` is the odd one out**: it owns no data region of its own
  (matching the free-ring seeding table earlier in this file — it's never
  seeded, because nothing new is ever minted for it) — every descriptor
  that ever passes through it is a hand-me-down pointing back into
  whichever client actually sent that packet, `0` or `1`.
- **The red DMA edges are the only ones that touch actual bytes** — every
  other edge in this diagram is bookkeeping (offsets, descriptors,
  ownership), never packet content. Note the shape they make: one red edge
  *into* the driver's own region (RX), but two red edges *out of*, reading
  directly from, each client's own region (TX) — the same
  driver-owns-a-pool-for-RX-but-not-TX asymmetry from earlier in this file,
  now visible as a structural fact about the diagram rather than a claim in
  prose.
