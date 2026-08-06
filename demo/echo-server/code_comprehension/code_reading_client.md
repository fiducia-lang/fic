# sDDF echo_server: client PD

Notes from reading the real sDDF echo_server implementation. Source:
[au-ts/sddf](https://github.com/au-ts/sddf), pinned to commit
`ff1e68992f0097a874f33c1d79780f1a66110dff`.

## Where a client's config comes from

[`echo.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/examples/echo_server/echo.c#L27)
declares:

```c
__attribute__((__section__(".net_client_config"))) net_client_config_t net_config;
```

This is reserved, zero-filled space at compile time — `echo.c` is compiled
generically, with no knowledge of the concrete system topology it'll be
dropped into. The actual values are computed later by the system-description
tool (`sdfgen`, driven by `meta.py`), serialised to a raw binary blob (e.g.
`net_client_client0.data`), and patched into the ELF's `.net_client_config`
section with `objcopy --update-section` — all before the seL4/Microkit
loader ever runs.

## `net_client_config_t` — the struct

From
[`include/sddf/resources/common.h`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/resources/common.h#L11-L14):

```c
typedef struct region_resource {
    void *vaddr;
    uint64_t size;
} region_resource_t;
```

and from
[`include/sddf/network/config.h`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/config.h#L85-L94):

```c
typedef struct net_connection_resource {
    region_resource_t free_queue;
    region_resource_t active_queue;
    uint16_t num_buffers;
    uint8_t id;                     // channel id to notify
} net_connection_resource_t;

typedef struct net_client_config {
    char magic[5];
    net_connection_resource_t rx;
    region_resource_t rx_data;      // packet payload region for RX
    net_connection_resource_t tx;
    region_resource_t tx_data;      // packet payload region for TX
    mac_addr_t mac_addr;
} net_client_config_t;   // sizeof == 128 bytes on aarch64
```

Concrete values for `client0` in the `echo_server` example build
(`qemu_virt_aarch64`), read directly out of `net_client_client0.data`:

```
rx.free_queue   : vaddr=0x20012000 size=0x3000   // .../queue/client0_net_copier/client0/free
rx.active_queue : vaddr=0x20015000 size=0x3000   // .../queue/client0_net_copier/client0/active
rx.num_buffers  : 512                            // derived: rx_data.size / NET_BUFFER_SIZE = 0x100000 / 0x800 = 512
rx.id           : 3                              // <channel> client0_net_copier <-> client0
rx_data         : vaddr=0x20018000 size=0x100000 // .../net/rx/data/client/client0
tx.free_queue   : vaddr=0x20118000 size=0x3000   // .../queue/net_virt_tx/client0/free
tx.active_queue : vaddr=0x2011b000 size=0x3000   // .../queue/net_virt_tx/client0/active
tx.num_buffers  : 512                            // n/a — not a memory_region
tx.id           : 4                              // <channel> net_virt_tx <-> client0
tx_data         : vaddr=0x2011e000 size=0x100000 // .../net/tx/data/client/client0
mac_addr        : 8e:13:e0:a3:78:13              // n/a — not a memory_region
```

(region names abbreviated above; each is prefixed
`virtio_mmio@a000000/net` in the actual `echo_server.system` file. Note
`echo_server.system` is a generated build artifact under `build/`, excluded
from the public repo by
[`.gitignore`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/.gitignore#L4)
— you'll only see it after running the example's build.)

The **free** and **active** queues are two separate regions (each `0x3000`
— a ring of descriptors), distinct from the packet-payload data region
(`rx_data`/`tx_data`, each `0x100000`). A descriptor in the ring is
`{io_or_offset, len, oid}` (16 bytes) and only holds an *offset* into the
payload region — the ring never carries packet bytes directly.

## How this config becomes live protocol state (`sddf_state`)

### What `rx_queue` actually is: an index/handle onto the shared ring

`net_config->rx` is just static configuration data — raw `vaddr`/`size`
numbers baked in at build time, as described above. `rx_queue`
(`net_queue_handle_t`) is a different thing: it's the runtime handle
`echo.c`/`lib_sddf_lwip.c` actually use to *operate* the ring — a pair of
pointers to the live shared `net_queue_t` structures plus a `capacity`,
which is the modulus used everywhere the code indexes into the descriptor
array (`queue->free->buffers[head % capacity]`, see
[`net_enqueue_free`/`net_dequeue_active`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/queue.h#L133-L224)).
So `rx_queue` isn't a config record you read fields out of — it's the thing
you pass into every queue operation from here on.

It's built once, in `echo.c`'s `init()`, by handing `net_config.rx`'s raw
vaddrs/count to `net_queue_init()`, which turns them into that indexable
handle:

```c
net_queue_init(&net_rx_handle, net_config.rx.free_queue.vaddr, net_config.rx.active_queue.vaddr,
               net_config.rx.num_buffers);
```

Worth being explicit about what "rx" concretely *is* here, for `client0`:
this is the queue shared with `client0_net_copier` (`net_copier0`), **not**
with `net_virt_rx` directly — we established earlier that `net_config.rx`
just means "my upstream neighbour's queue," and for this topology (client
behind a copier) that neighbour is the copier, not the RX virtualiser. The
field name `rx` doesn't encode that distinction; you have to know the
topology to know who's actually on the other end.

`net_connection_resource_t` (`net_config->rx`) holds raw `vaddr`/`size`
region descriptors plus `num_buffers`/`id`. `net_queue_handle_t`
(`net_rx_handle`, passed in as the `rx_queue` parameter) holds typed
`net_queue_t *` pointers plus a `capacity`:

```c
typedef struct net_queue_handle {
    net_queue_t *free;
    net_queue_t *active;
    uint32_t capacity;
} net_queue_handle_t;
```

`net_queue_init()` is the conversion step: it takes `net_config.rx`'s raw
`vaddr`s/count and populates `net_rx_handle.{free,active}` (cast to
`net_queue_t *`) and `.capacity`. So the chain is:

```
net_config->rx (net_connection_resource_t)
    --[net_queue_init(), in echo.c]-->
net_rx_handle (net_queue_handle_t)
    --[passed as the rx_queue parameter]-->
sddf_state.rx_queue
```

### Setup the sddf state

At `init()`, `sddf_lwip_init()` copies the parts of `net_config` (and the
already-converted queue handles) that the runtime protocol logic needs into
a separate `sddf_state` struct inside
[`network/lib_sddf_lwip/lib_sddf_lwip.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L52-L71),
the full definition:

```c
typedef struct sddf_state {
    net_queue_handle_t rx_queue;
    net_queue_handle_t tx_queue;
    sddf_channel rx_ch;
    sddf_channel tx_ch;
    uintptr_t rx_buffer_data_region;
    uintptr_t tx_buffer_data_region;
    bool notify_rx;
    bool notify_tx;
    sddf_channel timer_ch;
} sddf_state_t;
```

`sddf_lwip_init()` ([:464-471](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L464-L471)) only populates 7 of these 9 fields:

```c
sddf_state.rx_queue              = rx_queue;   // net_queue_handle_t, converted from net_config.rx (see above)
sddf_state.tx_queue              = tx_queue;   // net_queue_handle_t, converted from net_config.tx
sddf_state.rx_ch                 = net_config->rx.id;       // 3
sddf_state.tx_ch                 = net_config->tx.id;       // 4
sddf_state.rx_buffer_data_region = net_config->rx_data.vaddr;
sddf_state.tx_buffer_data_region = net_config->tx_data.vaddr;
// notify_rx, notify_tx: not set here — see below
sddf_state.timer_ch              = timer_config->driver_id;  // unrelated to net signalling — lwIP's periodic tick channel
```

`echo.c`'s `notified(sddf_channel ch)` is a thin dispatcher — it just
forwards to `sddf_lwip_process_rx()` / `sddf_lwip_maybe_notify()` in this
file; none of the actual queue dequeue/enqueue or notify-decision logic
lives in `echo.c` itself.

### Where `notify_rx`/`notify_tx` actually get set

Both default to `false` (zero-initialized global) and are set later, at
runtime, as a side effect of lwIP's own internal callbacks — not by any
sddf code deciding to notify:

- `notify_rx = true` in `interface_free_buffer()`
  ([:270](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L270)) —
  lwIP's pbuf custom free callback, invoked automatically once a received
  pbuf's refcount hits zero (the stack/app finished with a received packet).
- `notify_tx = true` in `lwip_eth_send()`
  ([:352](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L352)) —
  installed as `netif->linkoutput`
  ([:420](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L420)),
  invoked automatically whenever lwIP hands a frame to this interface for
  transmission.

These two flags are exactly what `sddf_lwip_maybe_notify()` checks on every
invocation.

**Is this part of the signalling protocol?** No. The signalling protocol —
what the Spin models verify — is the shared `consumer_signalled` bit
mechanism between two PDs (below). `notify_rx`/`notify_tx` sit *in front of*
that: they're a local, single-PD latch that gates whether
`sddf_lwip_maybe_notify()` even bothers checking `net_require_signal_*` at
all. The models start from "a queue operation happened"; they say nothing
about whether this component correctly *noticed* that one happened.

**Can we trust it always happens correctly?** Structurally, yes, for what's
in this file today: each direction has exactly one call site that produces
a buffer toward the neighbour (`net_enqueue_free` on rx, `net_enqueue_active`
on tx), and each unconditionally sets the corresponding flag right there —
no second, easy-to-forget call site exists. But that trust rests on two
assumptions this file doesn't itself verify — if you choose to model the
signalling protocol assuming `notify_rx`/`notify_tx` always correctly
reflect reality, that's a reasonable simplifying assumption, but it is an
assumption, not something covered by the existing verification, and worth
recording explicitly as a gap between the model and the real system.

#### Unverified assumptions behind that trust

1. lwIP's own pbuf ref-counting always calls the free callback exactly once
   per received buffer, with no leaks or double-frees.
2. No future code path is added that enqueues onto these queues without
   going through one of these two functions.

## The `net_queue` data structure: rings, descriptors, and who owns what

### `net_buff_desc_t` — the data-plane cargo

```c
typedef struct net_buff_desc {
    uint64_t io_or_offset;  // offset into a known data region, OR a raw IO/DMA address
    uint16_t len;
    uint8_t oid : 6;        // which memory region this buffer belongs to (only meaningful with a vswitch)
} net_buff_desc_t;   // 16 bytes on aarch64
```
([include/sddf/network/queue.h:16-41](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/queue.h#L16-L41))

This is the payload carried by one ring slot — it says *where the bytes
are*, nothing about whether anyone should be told about them. `io_or_offset`
is genuinely dual-purpose: an offset added to a known base vaddr at the
client/copier level (e.g. `lwip_eth_send()`'s
`frame = buffer.io_or_offset + sddf_state.tx_buffer_data_region`), or a raw
IO/DMA address once it reaches driver-facing code that talks to real
hardware.

### `net_queue_t` — the ring header

```c
typedef struct net_queue {
    uint16_t tail;
    uint16_t head;
    uint32_t consumer_signalled;  // 0 = consumer wants a signal ("armed"), 1 = already signalled
    net_buff_desc_t buffers[];
} net_queue_t;
```
([include/sddf/network/queue.h:45-54](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/queue.h#L45-L54))

`head`/`tail` are plain circular-buffer indices into `buffers[]` (modulo the
paired `net_queue_handle_t.capacity`). `consumer_signalled` is the
notify-skip flag, covered next.

### `free` vs `active`: same shape, opposite roles depending on direction

A `net_queue_handle_t` pairs two of these rings. Same structural meaning in
both directions:
- **`free`** — descriptors for slots holding **no meaningful payload** —
  empty, reusable.
- **`active`** — descriptors for slots holding **real data** the other side
  needs to act on.

But who produces/consumes each ring flips between RX and TX — one row per
PD, one column per queue, verified against the actual call sites:

| | `rx_active` | `rx_free` | `tx_active` | `tx_free` |
|---|---|---|---|---|
| `client0` | consumer — `sddf_lwip_process_rx`, [:374](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L374) | producer — `interface_free_buffer`, [:268](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L268) | producer — `lwip_eth_send`, [:349](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L349) | consumer — `lwip_eth_send`, [:338](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L338); **+ initial seed at boot** — `net_buffers_init()`, [echo.c:69](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/examples/echo_server/echo.c#L69) |
| `client0_net_copier` | producer — `rx_return`, [copy.c:52](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L52) | consumer — `rx_return`, [copy.c:30](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L30); **+ initial seed at boot** — `net_buffers_init()`, [copy.c:105](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L105) | -- | -- |
| `net_virt_tx` | -- | -- | consumer — `tx_provide`, [virt_tx.c:47](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L47) | producer — `tx_return`, [virt_tx.c:110](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L110), once the driver confirms transmission |

So `client0` is always "active-consumer / free-producer" on RX, and
"active-producer / free-consumer" on TX — same two rings, mirrored roles,
because RX and TX are opposite data flows through the same client. Note the
two "initial seed" entries: unlike every other producer action, which reacts
to something (a freed buffer, a completed transmission), these two are
one-off, boot-time bootstraps — `client0` seeds its own `tx_free` and the
copier seeds `client0`'s `rx_free`, each giving their *own later consumer
role* something to work with before any real traffic has flowed.

### Control-plane vs data-plane

The signalling protocol — what the Spin models verify, and what
`consumer_signalled`/`net_require_signal_*` implement below — only ever
touches the ring **header** (`tail`/`head`/`consumer_signalled`). It's
completely agnostic to what a `net_buff_desc_t` contains. `net_buff_desc_t`
is the data-plane cargo riding through the ring; the signalling protocol is
the control-plane mechanism deciding *when it's worth looking*. Two
orthogonal concerns sharing the same shared-memory region.

## The notify-skip mechanism — `consumer_signalled`

Producer/consumer pattern, using the `consumer_signalled` field above:
- Consumer, on finding its queue empty: sets `consumer_signalled = 0`
  (arms itself).
- Producer, after enqueuing: only notifies if `consumer_signalled == 0`
  (`net_require_signal_*`), then immediately sets it back to `1`
  (`net_cancel_signal_*`) *before* actually notifying, to avoid a
  missed-wakeup race.

This is why most enqueues in this system skip notification entirely — the
consumer only re-arms once it actually goes idle.

## `echo.c`'s `init()`: what actually fires before `notified()` ever runs

```c
void init(void)
{
    serial_queue_init(&serial_tx_queue_handle, ...);
    serial_putchar_init(serial_config.tx.id, &serial_tx_queue_handle);

    net_queue_init(&net_rx_handle, ...);
    net_queue_init(&net_tx_handle, ...);
    net_buffers_init(&net_tx_handle, 0);              // seeds client0's own tx.free — see the producer/consumer table

    sddf_lwip_init(&lib_sddf_lwip_config, &net_config, &timer_config, net_rx_handle, net_tx_handle, NULL, NULL,
                   netif_status_callback, NULL, NULL, NULL);   // :71 — see below

    setup_udp_socket();
    setup_utilization_socket(&benchmark_config);
    setup_tcp_socket();

    sddf_lwip_maybe_notify();                          // :79
}
```
([echo.c:59-80](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/examples/echo_server/echo.c#L59-L80))

**Line 71 is the one that matters.** `sddf_lwip_init()` runs the following
chain synchronously, *before this call even returns*:

```
init()
 └─ sddf_lwip_init()
     ├─ netif_add(&netif, ..., ethernet_init, ethernet_input)
     │    └─ ethernet_init() sets netif->flags |= NETIF_FLAG_LINK_UP   (lib_sddf_lwip.c:421, unconditional)
     ├─ netif_set_up(&netif)
     └─ if (!ip_string) dhcp_start(&netif)          // ip_string is NULL in echo.c's call
          └─ dhcp_start(): sees netif_is_link_up() == true (already set above)
              └─ calls dhcp_discover(netif) synchronously   (dhcp.c:874)
                  └─ udp_sendto_if_src(...)                  (dhcp.c:1059, sends the DHCPDISCOVER)
                      └─ ...lwIP's internal IP output...
                          └─ netif->linkoutput(netif, p) = lwip_eth_send(netif, p)
```

The reason `dhcp_start()` sends immediately instead of deferring: it only
waits for the link if `netif_is_link_up()` is false
([dhcp.c:865-869](https://github.com/au-ts/sddf/blob/main/network/ipstacks/lwip/src/core/ipv4/dhcp.c#L865-L869)),
but `ethernet_init()` marks the link up unconditionally the moment the
netif is created, so that branch never triggers here. `lwip_eth_send()`
dequeues a TX free buffer, copies the DHCPDISCOVER packet into it, and
enqueues it onto `tx_active`, setting **`sddf_state.notify_tx = true`**
([lib_sddf_lwip.c:352](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L352)).
This is the very first packet the whole system ever sends — a DHCPDISCOVER,
carried over UDP, broadcast to `255.255.255.255:67`.

The three `setup_*_socket()` calls only register PCBs/callbacks — none of
them transmit anything, so neither flag changes again before line 79.
`notify_rx` never becomes `true` during `init()` — nothing has been
received yet.

**Consequence at line 79:** only the TX branch of `sddf_lwip_maybe_notify()`
fires (`notify_tx == true`, `notify_rx == false`). It sets
**`sddf_state.notify_tx` back to `false`**, disarms `net_virt_tx`'s
`consumer_signalled` bit on `client0`'s `tx.active` ring, and sends a
notification on **channel `4`** (`sddf_state.tx_ch`, i.e. `net_virt_tx`) —
the wake-up that gets the DHCPDISCOVER moving toward the wire.

## `notified()`'s RX entry point: the full success-path trace

This is the happy path only — every queue operation below assumes it
succeeds (nothing empty/full along the way). That assumption is exactly
what's explored next.

`notified(ch)` with `ch == net_config.rx.id` calls `sddf_lwip_process_rx()`,
whose inner loop drives the entire receive→echo→retransmit round trip, one
iteration per packet:

```c
while (!net_queue_empty_active(&sddf_state.rx_queue) && !sddf_lwip_pbuf_pool_empty()) {
    net_buff_desc_t buffer;
    int err = net_dequeue_active(&sddf_state.rx_queue, &buffer);   // :374 — rx_active dequeue
    assert(!err);

    struct pbuf *p = create_interface_buffer(buffer.io_or_offset, buffer.len);   // :377
    assert(p != NULL);
    if (lwip_state.netif.input(p, &lwip_state.netif) != ERR_OK) {   // :379 — hands off into lwIP
        lwip_state.err_output("LWIP|ERROR: unknown error inputting pbuf into network stack\n");
        pbuf_free(p);
    }
}
```
([lib_sddf_lwip.c:372-383](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L372-L383))

For a UDP echo packet, line `:379`'s `netif.input()` call (= `ethernet_input`)
runs the entire chain below **synchronously**, within this same call stack,
before the loop moves to its next iteration:

```
ethernet_input(p, netif)                              [ethernet.c:81]
  → ip4_input(p, netif)                                [ethernet.c:186]
  → udp_input(p, inp)                                  [ip4.c:737]
  → pcb->recv(...) = lwip_udp_recv_callback(...)        [udp.c:404]
      → udp_sendto(pcb, p, addr, port)                  [udp_echo_socket.c:22]
          → ... (IP routing, ARP resolution)
          → netif->linkoutput = lwip_eth_send(netif, p)  [ethernet.c:320]
              → net_dequeue_free(&sddf_state.tx_queue, &buffer);   // :338 — tx_free dequeue
              → net_enqueue_active(&sddf_state.tx_queue, buffer);  // :349 — tx_active enqueue
              → sddf_state.notify_tx = true;                        // :352
      → pbuf_free(p)                                    [udp_echo_socket.c:24]
          → interface_free_buffer(p)
              → net_enqueue_free(&sddf_state.rx_queue, buffer);    // :268 — rx_free enqueue
              → sddf_state.notify_rx = true;                        // :270
```

So one full iteration of the inner loop, on success, touches all four
queues exactly once, in this order: **`rx_active` dequeue → `tx_free`
dequeue → `tx_active` enqueue → `rx_free` enqueue.** The loop repeats this
for every packet in `rx_active` until it's drained (or the pbuf pool runs
dry — see the livelock caveat below). Once the loop exits,
`sddf_lwip_maybe_notify()` runs and decides whether either neighbour
actually needs telling about the `notify_rx`/`notify_tx` this iteration set.

## What if one of the four queues is empty/full along that path?

Dequeues fail on empty, enqueues fail on full. Of the four touch points in
the trace above, two matter; the other two don't.

### `rx_active` empty (`:374`) — unreachable

```c
while (!net_queue_empty_active(&sddf_state.rx_queue) && !sddf_lwip_pbuf_pool_empty()) {
    ...
    int err = net_dequeue_active(&sddf_state.rx_queue, &buffer);   // :374
    assert(!err);
```

The dequeue is guarded by the loop's own condition, checked immediately
before it, in the same single-threaded execution — nothing else can run in
between to drain the queue out from under it. `assert(!err)` is purely
defensive here; it can never actually fire.

### `tx_free` empty (`:338`, guarded at `:333`) — the one real case

```c
if (net_queue_empty_free(&sddf_state.tx_queue)) {                        // :333
    return sddf_err_to_lwip_err(lwip_state.handle_empty_tx_free(p));      // :334
}
int err = net_dequeue_free(&sddf_state.tx_queue, &buffer);               // :338
```

Genuinely reachable — happens if `net_virt_tx` has fallen behind returning
previously-transmitted buffers (its own doc comment says as much:
*"possibly due to the Tx virtualiser not being scheduled"*). Handled
gracefully by `handle_empty_tx_free_default()`
([:202-211](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L202-L211)):
fires an **immediate** (not deferred) `sddf_notify(sddf_state.tx_ch)` to
nudge `net_virt_tx`, then returns `SDDF_LWIP_ERR_NO_BUF`. That error
propagates all the way back up through `ethernet_output` → `etharp_output`
→ `ip4_output_if_src` → `udp_sendto_if_src_chksum` → `udp_sendto()` to
`lwip_udp_recv_callback()`, which just logs it — **the echo reply for this
one packet is silently dropped.**

No knock-on effect to the RX side: `pbuf_free(p)` still runs right after,
unconditionally, so `rx_free` still gets its enqueue exactly as in the
success path — the RX buffer is recycled fine regardless. No error
propagates further, nothing blocks, no assert fires — the loop simply moves
on to its next iteration (if any) having lost one reply.

### `tx_active` full (`:349`) and `rx_free` full (`:268`) — both structurally unreachable

Neither call site has a full-check guard at all:
```c
err = net_enqueue_active(&sddf_state.tx_queue, buffer);   // :349 — no guard
assert(!err);
```
```c
int err = net_enqueue_free(&(sddf_state.rx_queue), buffer);   // :268 — no guard
assert(!err);
```
Both are ruled out by the same conservation argument, on each side: `client0`
owns exactly `capacity` (512) real buffer slots per direction, always
accounted for in exactly one place — `free`, `active`, or "elsewhere"
(in flight with the neighbour, or, on RX, held by lwIP itself, e.g. TCP
buffering). `free_occupancy + active_occupancy` can therefore never exceed
512 on either side. For `tx_active`/`rx_free` to be full, the *other* ring
on that side would already have to be empty — and for TX, that emptiness is
checked (and gracefully handled) strictly *before* this enqueue, in the
same call. So this can only ever fire as a symptom of the invariant itself
being violated elsewhere (a leaked or double-counted descriptor) — see the
"unverified assumptions" list above — not as a normal, reachable code path.

## A caveat about trusting asserts as invariants

`sddf_lwip_init()` contains
([:462](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L462)):

```c
assert(lib_config.num_pbufs >= sddf_state.rx_queue.capacity);

/* Initialise sddf state */
sddf_state.rx_queue = rx_queue;
```

`sddf_state.rx_queue` isn't assigned from the function's `rx_queue`
parameter until three lines *after* this assert. `sddf_state` is a
file-scope global, zero-initialized, so at this point
`sddf_state.rx_queue.capacity` is always `0` — the check reduces to
`num_pbufs >= 0`, which is always true and can never fire, regardless of
whether the real invariant (enough pbufs for the RX queue's actual
capacity) holds. In this build it happens to hold anyway
(`num_pbufs = 1024 >= 512`), but that's the system-description tool's
sizing choice, not something this assert verifies.

## Another caveat: `echo.c`'s own queue handles are a dead copy

`echo.c`'s `net_rx_handle`/`net_tx_handle` are only ever used to build and
seed the handle, then handed off by value into `sddf_lwip_init()` — no
reference to either exists anywhere in the example after that call. From
then on, `sddf_state.rx_queue`/`tx_queue` (inside `lib_sddf_lwip.c`) is the
only copy actually used at runtime. `echo.c` doesn't strictly need to keep
its own copy at all — `sddf_state`'s copy could in principle be constructed
directly from `net_config`.

## Third suggestion: hide the deferred-notify arbitration behind a helper

`sddf_lwip_maybe_notify()`'s `curr == -1 ? defer : (curr != ch ? notify : ...)`
dance leaks Microkit's internal single-slot resource contention
(`microkit_have_signal`/`microkit_signal_cap`) into application code, just
to arbitrate between its two notify candidates (RX/TX). A
`sddf_notify_or_defer(ch)` helper — expressible purely from the existing
`sddf_deferred_notify_curr`/`sddf_deferred_notify`/`sddf_notify`
primitives, no backend-specific logic needed — belongs in `os/sddf.h`
(both `include/microkit/os/sddf.h` and `include/extern/os/sddf.h` declare
the same primitive set), not in `libmicrokit` itself, which is an external
SDK shared by every Microkit-based system.

## Fourth suggestion: the same gated-notify pattern is duplicated, not just once

`handle_empty_tx_free_default()` ([:202-211](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L202-L211))
checks `sddf_state.notify_tx && net_require_signal_active(&sddf_state.tx_queue)`
— the identical two-part gate `sddf_lwip_maybe_notify()`'s TX branch checks
— then does the same `net_cancel_signal_active` / clear-the-flag / notify
sequence. It isn't bypassing the gate (a first read might suggest that,
since it fires from deep inside `lwip_eth_send()` rather than from the
usual end-of-`notified()` checkpoint) — it re-implements the exact same
gate a second time, tied to a different trigger (`tx_free` found empty,
mid-loop) instead of the natural end-of-handler point. The only real
difference from `maybe_notify()`'s version is which send primitive it
calls: always immediate `sddf_notify()`, never the deferred path.

This is the same underlying problem as the Third suggestion above —
gated-notify logic scattered across call sites instead of centralized —
just a second, independent instance of it. A shared helper covering both
(parameterised on immediate-vs-deferred, or just always immediate since
firing mid-loop has no natural "end of handler" to defer to anyway) would
remove the duplication in both places at once.

## A livelock risk in `sddf_lwip_process_rx()`

```c
while (!net_queue_empty_active(&sddf_state.rx_queue) && !sddf_lwip_pbuf_pool_empty()) {
    ...
}
net_request_signal_active(&sddf_state.rx_queue);
reprocess = false;
if (!net_queue_empty_active(&sddf_state.rx_queue)) {   // only checks the queue, not the pbuf pool
    net_cancel_signal_active(&sddf_state.rx_queue);
    reprocess = true;
}
```
([lib_sddf_lwip.c:371-392](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L371-L392))

The inner loop can stop for two different reasons — the queue is empty, or
the local pbuf pool is exhausted — but the re-check that decides whether to
loop again only looks at the queue. If the pbuf pool runs dry while
`rx.active` still has entries, this spins forever: arm, re-check (queue
still non-empty), disarm, loop, immediately fail the pbuf-pool condition
again, repeat — nothing inside this call can free a pbuf to break the
cycle, since freeing only happens via `interface_free_buffer()`, which
needs `netif.input()` to run, which this spin never reaches again.

This ties directly to the vacuous assert above: `create_interface_buffer()`
([:377](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L377))
consumes one pbuf per packet, and on the success path nothing frees it back
in this function — ownership passes into lwIP, which may hold it a while
(TCP buffering, reordering) before ever calling `pbuf_free()`. So `num_pbufs
>= rx queue capacity` is exactly the invariant that keeps this reachable
livelock from ever actually triggering — and it's exactly the invariant the
broken assert fails to verify.

This is a defect in the shared `lib_sddf_lwip.c`, not something specific to
`echo_server` — every consumer of `sddf_lwip_init()` (also
`examples/vswitch/client.c`) shares the same code path. Whether it actually
triggers is per-deployment: it depends on the configured `num_pbufs`/
capacity ratio (generous for `echo_server` — 1024 vs 512) and on how
quickly that particular application frees pbufs (`echo_server`'s UDP path
frees synchronously, about as fast as possible — a slower or more
buffering-heavy lwIP client would be more exposed).
