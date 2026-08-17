# sDDF echo_server: Ethernet driver PD (`eth_driver`)

PD 4 in the reading-notes chain, following on from
[code_reading_client.md](code_reading_client.md) (PD 1),
[code_reading_copy.md](code_reading_copy.md) (PD 2), and
[code_reading_virt_tx.md](code_reading_virt_tx.md) (PD 3). Different source
pin from the other three — this file lives in `drivers/`, not `network/`,
and was last touched after their pinned commit — verified byte-identical
between that pin and current `main` for this specific file (`git diff`
against
[`ff1e68992f0097a874f33c1d79780f1a66110dff`](https://github.com/au-ts/sddf/tree/ff1e68992f0097a874f33c1d79780f1a66110dff)
shows no changes), so the same commit link is used for consistency with the
other three notes.

The whole PD is one file:
[`drivers/network/virtio/common/ethernet.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/drivers/network/virtio/common/ethernet.c)
(476 lines). This is specifically the **virtIO** driver — the one
`echo_server`'s `qemu_virt_aarch64`/x86_64 build actually uses (a real NIC
board would use a different driver under `drivers/network/<board>/`, same
`notified()`/`init()` shape but talking to real MMIO registers instead of a
virtqueue). Unlike the other three PDs, this one does not sit between two
sDDF queue pairs it just relays — it's the boundary between the *sDDF
world* (two `net_queue_t` pairs, `rx`/`tx`) and the *virtIO world* (two
`virtq` rings, one per direction, talking to the actual device). That
translation is most of the file's bulk and is exactly the part this note
calls out as abstracted away below.

## Where this PD sits

```
net_virt_rx <-- driver <-- [virtio RX virtq] <-- NIC (RX)
net_virt_tx --> driver --> [virtio TX virtq] --> NIC (TX)
```

One instance for the whole system (like `net_virt_tx`, unlike the
per-client copier). Two independent queue pairs, `rx` (with `net_virt_rx`)
and `tx` (with `net_virt_tx`) — this is `drv_rx`/`drv_tx` in our model's
`get_id_drv_rx()`/`get_id_drv_tx()` naming.

## The config struct: nothing new, both ends already seen

From
[`include/sddf/network/config.h:27-31`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/config.h#L27-L31):

```c
typedef struct net_connection_resource {
    region_resource_t free_queue;
    region_resource_t active_queue;
    uint16_t num_buffers;
    uint8_t id;
} net_connection_resource_t;

typedef struct net_driver_config {
    char magic[SDDF_NET_MAGIC_LEN];
    net_connection_resource_t virt_rx;
    net_connection_resource_t virt_tx;
} net_driver_config_t;
```

`config.virt_tx` here is the *same struct field* as `net_virt_tx_config_t`'s
`driver` field in `code_reading_virt_tx.md` — one `net_connection_resource_t`
per channel, shared vocabulary, no new type. Concretely (already confirmed
via `lldb` from the `virt_tx` side, see that note): `config.virt_tx.id = 0`,
`config.virt_tx.num_buffers = 1024`. `config.virt_rx` is the same shape,
unread from this side yet, but by construction (`net_driver_config_t` has
no per-client fan-out — the driver only ever sees one `virt_rx` and one
`virt_tx` connection, never individual clients) its `num_buffers` is
whatever `net_virt_rx`'s single driver-facing queue was sized to.

## `init()`: wiring, then two device-specific things worth flagging

```c
net_queue_init(&rx_queue, config.virt_rx.free_queue.vaddr,
               config.virt_rx.active_queue.vaddr, config.virt_rx.num_buffers);
net_queue_init(&tx_queue, config.virt_tx.free_queue.vaddr,
               config.virt_tx.active_queue.vaddr, config.virt_tx.num_buffers);
...
eth_setup();      // virtio device probe/negotiate/queue setup, ends by
                  // calling rx_provide()+tx_provide() once each
sddf_irq_ack(device_resources.irqs[0].id);
```

Same wiring pattern as every other PD. Two things new here:

1. **`eth_setup()` calls `rx_provide()`/`tx_provide()` itself**, inline,
   before `init()` returns — not deferred to a first `notified()` call the
   way `virt_tx`'s trailing `tx_provide()` is. This makes sense once you
   see *why*: the virtio rings need to be pre-loaded with descriptors
   before the device is told `DRIVER_OK` (`eth_setup()`'s last line), or
   there'd be nothing for the device to do. `rx_provide()` at this point
   drains whatever `rx_queue.free` already has (seeded by
   `net_virt_rx`'s own `init()`, same "seeded once by producer" exception
   already documented for `rx_drv` in `echo_server.md`); `tx_provide()`
   at this point almost certainly does nothing (`tx_queue.active` is
   empty — no client has run yet), same "boot-order-dependent no-op or
   real drain" reasoning as `virt_tx`'s trailing call, just one hop
   further from the client.
2. **`sddf_irq_ack` happens exactly once, in `init()`, unconditionally** —
   separate from the *per-notification* re-ack (`sddf_deferred_irq_ack`)
   inside `notified()`'s IRQ branch. This is standard Microkit
   IRQ-handling boilerplate (ack once at registration, ack again after
   each handled interrupt to re-arm it) and not itself part of the sDDF
   signalling protocol — noted for completeness, not modelled.

## `notified()`: three branches, `ch` actually matters here

```c
void notified(sddf_channel ch)
{
    if (ch == device_resources.irqs[0].id) {
        handle_irq();
        sddf_deferred_irq_ack(ch);
    } else if (ch == config.virt_rx.id) {
        rx_provide();
    } else if (ch == config.virt_tx.id) {
        tx_provide();
    } else {
        LOG_DRIVER_ERR(...);
    }
}
```

Worth contrasting with every other PD read so far: `copy.c` and `virt_tx.c`
both **ignore** `ch` entirely (both of their notify sources land in the
same handler, no branching needed, per their own notes). This is the first
PD where `ch` is actually load-bearing — three genuinely different sources
land here and each needs different handling. The `#if
defined(CONFIG_ARCH_X86_64) ... ch == 16 ... #else ... ch ==
device_resources.irqs[0].id ... #endif` split (marked `@billn fix
ridiculousness` in the source — a known wart, not a design choice) is just
two different ways of naming "the hardware IRQ channel id" depending on
target architecture; functionally one branch.

**This note originally treated the IRQ branch — `handle_irq()` and
everything under it — as out of scope**, per the initial decision to defer
the hardware side; only the two sDDF-channel branches (`rx_provide()`,
`tx_provide()`) were read in signalling-protocol depth at first. That
deferral was later revisited: the IRQ branch's *virtio-ring mechanics*
(descriptor allocation, `virtio_avail_full_*`, feature/status negotiation)
stay out of scope, same as ever, but its *signalling structure* —
`tx_return()`/`rx_return()` being called, and something raising the
interrupt in the first place — is now modelled via a separate `Device`
template and an explicit IRQ channel, see "How the UPPAAL model handles
this" below. See "What's abstracted away" below for exactly what still
stays dropped, and `echo_server.md`'s Architecture section for how this
affects the diagram (the IRQ branch has no `net_virt_*` peer to draw an
edge to/from — its source is the NIC, outside the PD graph entirely).

## `rx_provide()` and `tx_provide()`: the sDDF-facing half, in protocol terms

Both follow the exact drain-arm-recheck idiom already documented in
`code_reading_copy.md`/`code_reading_virt_tx.md` — skipping re-derivation
of that shape. In protocol terms (ignoring virtio-ring mechanics, covered
below):

- **`rx_provide()`** (driver-facing side of the `drv_rx` pair): drains
  `rx_queue.free` (buffers `net_virt_rx` has returned), each one handed to
  the virtio RX ring so the device has somewhere to land the next received
  packet. Calls `net_request_signal_free(&rx_queue)` when done, matching
  the standard "arm before checking again" pattern.
- **`tx_provide()`** (driver-facing side of the `drv_tx` pair): drains
  `tx_queue.active` (buffers `net_virt_tx` has enqueued for transmission),
  each one handed to the virtio TX ring. Calls
  `net_request_signal_active(&tx_queue)` when done. This is the exact
  buffer that arrives via `notify_ch[tx2drv]!` in the existing `Tx_virt`
  template (its id23 transition) — this driver-side `tx_provide()` is the
  receiving end of that same notification.

Neither function notifies anyone *back* on success — `rx_provide()`/
`tx_provide()` only ever *consume* from their respective queue and push
into the (unmodelled) virtio ring; they never touch the *other* half of
their pair (`rx_queue.active`/`tx_queue.free`) and so never have anything
to signal a peer about. That's `rx_return()`/`tx_return()`'s job — and
both of those are reachable *only* from `handle_irq()`, i.e. only from the
branch this note defers.

## `rx_return()` and `tx_return()`: the completion half — and why it's gated on the IRQ branch

- **`tx_return()`**: walks the virtio TX ring's *used* entries (completions
  the device has reported), and for each one, enqueues the now-free buffer
  onto `tx_queue.free` and — if `net_require_signal_free(&tx_queue)` — calls
  `sddf_notify(config.virt_tx.id)`. This is the notification `Tx_virt`'s
  existing `Notified` location already waits for via `ch_notify[drv2tx]?`
  (id8) — i.e. `virt_tx.c`'s `tx_return()` and this file's `tx_return()`
  are literally the two ends of the same round trip: `virt_tx` hands a
  buffer to the driver (`tx_provide` → `notify_ch[tx2drv]!`), the driver
  eventually reports it transmitted (`tx_return` → `ch_notify[drv2tx]!`).
- **`rx_return()`**: symmetric, for the RX ring's used entries — enqueues
  newly-received packets onto `rx_queue.active`, notifies `net_virt_rx`
  (`config.virt_rx.id`) if armed.

**Both are called only from `handle_irq()`** (line 295-312), which is only
reachable from the `ch == <irq id>` branch. There is no other call site —
no periodic poll, no fallback. This means the entire "driver reports
completion" half of the protocol is, in the real system, driven
exclusively by the hardware interrupt this note originally deferred.
`handle_irq()`'s actual body, read in full once the deferral was revisited:

```c
static void handle_irq()
{
    uint32_t irq_status = virtio_transport_read_isr(&dev);
    if (irq_status & VIRTIO_IRQ_VQUEUE) {
        virtio_transport_write_isr(&dev, VIRTIO_IRQ_VQUEUE);
        // We don't know whether the IRQ is related to a change to the RX queue
        // or TX queue, so we check both.
        tx_return();
        tx_provide();
        rx_return();
    }
    ...
}
```

Two things this settles: **`rx_provide()` is never called from here** — only
`tx_return(); tx_provide(); rx_return();`, in that exact order — and **one
shared IRQ line covers both queues, unconditionally**, since the driver has
no way to know which ring actually completed and just checks both every
time. See "How the UPPAAL model handles this" below for how the deferred
IRQ branch was eventually brought into scope.

## How the UPPAAL model handles this

*(Corrected 2026-08-17 — this section previously described an earlier,
abandoned design iteration that no longer matches `echo_server.xml`. See
the "Design history" note at the end of this section.)*

The IRQ branch is no longer deferred, via a new, minimal `Device` template
— but the virtio ring's actual *contents* are deliberately not modelled at
all, on the reasoning that nothing outside `Driver`+`Device` ever observes
them and the entire virtio queue mechanism is already out of scope (see
"What's abstracted away" below). Concretely: **two** global transit-queue
pairs exist, touched by both `Driver` and `Device` — `hw_tx`/`hw_rx`
(submitted-to-device, awaiting completion) and `hw_tx_used`/`hw_rx_used`
(completed-by-device, named after virtio's own used-ring vocabulary,
awaiting `Driver`'s IRQ handler to drain). `Driver`'s `tx_provide_one()`/
`rx_provide_one()` submit by *transferring* a buffer out of the sDDF-facing
queue into `hw_tx`/`hw_rx` (`transfer(active[drv_tx], hw_tx)`,
`transfer(free[drv_rx], hw_rx)`) — nothing is fabricated, every buffer the
device can complete was actually handed to it. `Device` has no
control-flow beyond two independent self-loops on its single `Idle`
location — `!isEmpty(hw_tx) && !isFull(hw_tx_used)` →
`transfer(hw_tx, hw_tx_used)`, and the RX mirror — each paired with a
`notify_ch[irq_drv]!` on a single new, deliberately **unpaired** channel id
(no backing queue-pair index, no reverse direction, since IRQ acks are
already out-of-protocol-scope per this file). It also gives "the IRQ fires
but this particular direction had nothing new" for free: the two
self-loops are independent, so either can fire (raising the *same* shared
IRQ) while the other stays idle, and `Driver`'s `tx_return()`/`rx_return()`
(below) already tolerate finding their `_used` queue empty. No
`net_require_signal`/`net_cancel_signal` arming is modelled on `Device`'s
side either: real hardware interrupts aren't software-armed at this layer,
they fire on every completion, and the shared `Notify(id)` relay's own
idempotent-pending semantics already make redundant signalling harmless —
the same treatment as every other channel in this model.

**Conservation holds, by construction**: every buffer moves
`free/active[drv_tx|drv_rx]` → `hw_tx`/`hw_rx` → `hw_tx_used`/`hw_rx_used`
→ back to `free/active[drv_tx|drv_rx]`, always via `transfer()`, never
`enqueue()`-from-nothing — so the existing "total buffers conserved at
`CAP*N`" invariant `Tx_virt`'s/`Rx_virt`'s `select c` no-overflow argument
depends on (`code_reading_virt_tx.md`) still holds with `Driver`+`Device`
in scope. This is exactly what `uppaal/README.md`'s buffer-conservation
query checks (summing in `hw_tx`/`hw_tx_used` alongside every `free[]`/
`active[]` queue) and it passes.

`Driver`'s `tx_return()`/`rx_return()` functions match the real names,
each draining its `_used` queue **fully per call** (a bounded `for`-loop,
not a single-token step) — matching the real driver's per-call batch drain
of the virtio used ring, and naturally tolerating an empty `_used` queue
(the `if (!isEmpty(...))` inside the loop just does nothing).
`handle_irq()`'s exact sequence (`tx_return(); tx_provide(); rx_return();`)
is reproduced by threading a one-shot `in_irq` flag through the *existing*
`Tx_provide`/`Reprocess_tx_provide` locations (the same pattern already
used for the boot-time `booted` flag): entering via `ch_notify[irq_drv]?`
runs `tx_return()` and sets `in_irq`, which redirects
`Reprocess_tx_provide`'s exit through `Hw_rx_done` (running `rx_return()`)
before returning to `Notified`, instead of the ordinary
`ch_notify[tx2drv]?`-triggered path's direct exit. `Rx_provide` keeps its
only real trigger, `ch_notify[rx2drv]?` — matching `rx_provide()` never
being called from `handle_irq()`.

**Design history**: an earlier draft tried a simpler design — no `hw_tx`/
`hw_rx` submitted-side queue at all, `Device` fabricating a completion
onto `hw_tx_used`/`hw_rx_used` directly and unconditionally, fully
decoupled from whether `Driver` had actually submitted anything. That
broke the conservation invariant above (`Device` could hand out more
completions than were ever submitted) and, once fixed, was found to have
substantially *increased* the reachable state space (dropping `hw_tx`/
`hw_rx`'s capacity guard removed a source of backpressure, so `Driver`/
`Device` interleaved more freely) — a worse outcome on every axis, not a
useful simplification. Reverted back to the transfer-based design
described above, which is what's actually in `echo_server.xml` now.

## What's abstracted away (and why each one is safe to drop for a signalling-protocol model)

- **The entire virtio queue mechanism**: `struct virtq` (desc/avail/used
  rings), `ialloc_t` descriptor-slot allocators (`rx_ialloc_desc`/
  `tx_ialloc_desc`), the two-descriptors-per-packet header+payload chaining,
  `virtio_avail_full_rx/tx()`. This is real queueing, but it's the
  driver's *private* implementation detail for talking to one specific
  device type — none of it is visible to `net_virt_rx`/`net_virt_tx`, which
  only ever see the sDDF `net_queue_t` pair. A different board's driver
  (e.g. `drivers/network/meson/ethernet.c`) would replace all of this with
  completely different hardware-ring code and *still* present the same
  `rx_provide`/`tx_provide`/`rx_return`/`tx_return` shape to its sDDF
  neighbours — confirming this really is the hardware-specific part, not
  the protocol part.
- **`eth_setup()`'s virtio device negotiation** (status bits, feature
  bits, MAC address programming, queue geometry/offset arithmetic,
  `HW_RING_SIZE` layout). One-time device bring-up, no recurring protocol
  behaviour, nothing here changes on any later `notified()` call.
- **`handle_irq()`'s own virtio-specific plumbing**:
  `virtio_transport_read_isr`/`write_isr` (checking/acking which interrupt
  fired) and `sddf_deferred_irq_ack` (re-arming the IRQ controller) — real
  hardware-register interaction, no sDDF-signalling content. `tx_return()`/
  `rx_return()` themselves, and the fact that something raises this
  interrupt at all, are no longer abstracted away — see "How the UPPAAL
  model handles this" above.
- **`RX_COUNT`/`TX_COUNT` (both `512`, `#define`d in this file)**: these
  size the virtio hardware rings, a completely independent constant from
  the sDDF software queue capacities (`config.virt_rx.num_buffers`/
  `config.virt_tx.num_buffers`, which come from `net_queue_init`'s
  `capacity` argument, set by the system-description tool — `1024` for
  `tx`, confirmed in `code_reading_virt_tx.md`). **These two ring sizes
  don't have to match, and for `tx` they don't**: the software `tx_queue`
  can hold up to 1024 active buffers, but the driver only ever transfers
  512 of them into the virtio ring at a time (bounded by
  `virtio_avail_full_tx`), draining the rest as ring slots free up on a
  later `tx_provide()` call. Backpressure between the two differently-sized
  rings is handled entirely by the existing drain-arm-recheck idiom — no
  special-casing needed, but worth recording as a genuine architectural
  fact this file's constants reveal that no other PD's source shows.
- **PCI probe fields** (`dev.pci_bus`/`pci_dev`/`pci_func`/
  `pci_vendor_id`/etc. in `init()`) — how this driver *finds* the virtio
  device on the (virtual) PCI bus. Pure device-discovery plumbing, no
  protocol content.

## Sharpening an open question from `echo_server_notes.md` §5

§5's last bullet flags an unverified assumption: the UPPAAL model's
`Tx_virt` ownership-recovery (`select c`, see that template's `tx_return_one`)
implicitly needs the driver to return `tx_queue_drv` buffers in *some*
tractable order for the "any state reachable is reachable via a
relabelling" symmetry argument to line up with real behaviour — though the
note is careful that the model itself doesn't actually depend on FIFO
order (the `select c` argument holds regardless of order, precisely because
it doesn't try to recover *which* buffer, just *some* eligible client).
Reading `tx_return()` sharpens *where* the real order comes from, though:
it walks `tx_virtq.used->ring` from `tx_last_seen_used` to `curr_idx`, i.e.
strictly in whatever order **the virtio device (hardware) reports
completions**, not necessarily the order `tx_provide()` submitted them in
— the virtio 1.2 spec explicitly permits a device to complete descriptors
out of order relative to the avail ring. So the completion order this PD's
`tx_return()` presents to `virt_tx` is a property of the (unmodelled,
deferred) hardware/QEMU backend, not of any sDDF source file — confirming
§5's framing that this is a gap in what's *checked*, not something this
driver's C code could resolve even if fully read.
