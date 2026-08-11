# sDDF echo_server

Cross-PD summary, spanning `client_0`
([code_reading_client.md](code_reading_client.md)), `net_copier_0`
([code_reading_copy.md](code_reading_copy.md)), `net_virt_rx`
([code_reading_virt_rx.md](code_reading_virt_rx.md)), `net_virt_tx`
([code_reading_virt_tx.md](code_reading_virt_tx.md)), and the Ethernet
driver ([code_reading_driver.md](code_reading_driver.md)). Source:
[au-ts/sddf](https://github.com/au-ts/sddf), pinned to commit
`ff1e68992f0097a874f33c1d79780f1a66110dff`.

## Architecture

![Descriptor queues vs. concrete data regions](echo_server_diagram.png)

### Legend

| Visual | Meaning |
|---|---|
| Rectangle | a protection domain (PD) |
| Standing cylinder | a concrete data region, owned/mapped by one PD |
| Horizontal pipe | a queue — a `free`+`active` ring pair |
| Pipe's two-tone fill | the two PDs sharing that queue |
| Vertical divider inside a pipe | the free/active split; `a`/`f` sits on whichever color half actually produces into that ring |
| Blue / green / yellow / cyan / magenta | client / copier / driver / `net_virt_tx` / `net_virt_rx` families |
| Black arrow | this PD owns/mints that data region |
| Dotted arrow | descriptor reference — a queue's offsets resolve into this region |
| Thick red arrow | DMA — the only edges that touch actual packet bytes |

Diagram source: [echo_server_diagram.tex](echo_server_diagram.tex) (standalone
TikZ picture, hand-laid-out rather than auto-layout). Regenerate the PNG
after editing it with:

```sh
pdflatex -interaction=nonstopmode echo_server_diagram.tex
pdftoppm -png -r 300 echo_server_diagram.pdf echo_server_diagram_final
mv echo_server_diagram_final-1.png echo_server_diagram.png
rm -f echo_server_diagram.aux echo_server_diagram.log
```

## Initial state of the free queues

There are five `free` rings on the RX/TX path between `client_0` and the
driver. Only three are ever pre-filled at boot (via `net_buffers_init`); the
other two start empty and only ever fill reactively. This is the full
picture, one row per ring:

| # | Free ring | Seeded at boot? | By whom / where | Notes |
|---|---|---|---|---|
| 1 | `tx_cli[0]` | **Yes** (512) | `client_0` — [`echo.c:69`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/examples/echo_server/echo.c#L69) | `net_buffers_init(&net_tx_handle, 0)`. Full only momentarily — DHCP's synchronous send (triggered inside `sddf_lwip_init()`, two lines later) drains it to 511 before `init()` even returns |
| 2 | `cpy_cli[0]` | **Yes** (512) | `net_copier_0` — [`copy.c:105`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L105) | `net_buffers_init(&rx_queue_cli, 0)`. Stays full until the first real packet is copied through |
| 3 | `cpy_rx[0]` | **No** | — nobody seeds it | Starts empty, fills reactively as the copier returns buffers |
| 4 | `rx_drv` | **Yes** (512) | `net_virt_rx` — [`virt_rx.c:199`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L199) | `net_buffers_init(&state.rx_queue_drv, config.data.io_addr)`. Descriptors carry raw DMA addresses; stays full until the driver starts arming hardware with them |
| 5 | `tx_drv` | **No** (cap. 1024) | — nobody seeds it | Same as #3: no region of its own. Capacity is the sum of every client's `tx_buffers` — the one ring sized to client count, not a fixed default |

Each seeded ring is filled to *exactly* `capacity` by construction —
`net_buffers_init`'s loop bound is `queue->capacity`
([`queue.h:246-256`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/queue.h#L246-L256)),
the same value `net_queue_init` just set, so it always lands exactly on
`net_queue_full_free()` — never over (which would fail the full-check),
never under.

### The exception: `rx_drv`'s free ring is seeded by its producer, not consumer

It's tempting to guess "the consumer of a free ring seeds it" — true for
every other seeded ring here, but not this one: `net_virt_rx` seeds
`rx_drv`'s free ring while the *driver* is that ring's consumer. The
reason: a free ring is seeded by whichever PD owns/maps the fixed data
region and has to assign the first batch of offsets into it — and
`rx_drv`'s descriptors reference the shared RX DMA staging buffer, which
is owned/mapped in `net_virt_rx`'s own config, not the driver's. The
diagram doesn't make this obvious: `driver memory` has no ownership arrow
drawn to it and is colored like the driver, even though `net_virt_rx` is
the one that actually owns/mints it.

### What each PD's buffer descriptors reference, and how far that reference travels

Every `net_buff_desc_t` (`{io_or_offset, len, oid}`) is a reference into a
data region, never packet bytes itself. Which region, whether a PD ever
touches the actual bytes, and whether the reference needs translating to
reach somewhere else, differs a lot per PD:

| PD | Touches bytes directly? | How far the reference travels |
|---|---|---|
| `client_0` (RX) | Yes — reads the copied packet via its own vaddr | Stays local, never translates for anyone else |
| `client_0` (TX) | Yes — writes the packet via its own vaddr | Same offset gets reused twice more downstream, by `virt_tx` |
| `net_copier_0` | Yes, both sides — the only PD that `memcpy`s bytes across two genuinely distinct physical regions ([`copy.c:49`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L49)) | Endpoint for both sides — neither reference travels further |
| `net_virt_tx` | **No** — never reads/writes packet bytes, only ever computes addresses from the offset | Travels twice: to its own vaddr for `cache_clean`, and to `io_addr` for the driver |
| Ethernet driver (RX) | Yes — hardware DMA writes incoming frame bytes directly into it | Doesn't travel *to* the driver — it already owns this region outright |
| Ethernet driver (TX) | Yes — hardware DMA reads the client's bytes directly | Travels furthest of any PD: client memory → rebased by `virt_tx` → dereferenced by hardware outside any PD's address space |

The asymmetry this makes explicit: **the driver owns a real buffer pool for
RX, but not for TX.** RX needs `Copy` precisely because the driver's DMA
pool is real, shared, driver-owned memory no single client can be trusted
to map directly. TX has no such pool — the driver just reads straight out
of whichever client sent the packet, via the address `virt_tx` computed —
which is also exactly why TX has no copier stage at all.
