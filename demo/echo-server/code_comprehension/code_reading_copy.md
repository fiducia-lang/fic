# Code reading: the RX copy component (`client0_net_copier`)

This is PD 2 in the `client0` chain, following on from
[code_reading_client.md](code_reading_client.md) (PD 1, `echo.c` /
`lib_sddf_lwip.c`). Same ground rules: all sddf source links are pinned to
commit
[`ff1e68992f0097a874f33c1d79780f1a66110dff`](https://github.com/au-ts/sddf/tree/ff1e68992f0097a874f33c1d79780f1a66110dff),
and we're reading the C implementation, not relating it to `.fi`/`.fis`
models yet.

The whole PD is one file:
[`network/components/copy.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c)
(107 lines). It only handles RX — there is no TX copier in this topology;
`client0` transmits directly into the Tx virtualiser's queues.

## Where this PD sits

From
[`examples/echo_server/meta.py:320-347`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/examples/echo_server/meta.py#L320-L347):

```
net_virt_rx  <-- rx_queue_virt -->  client0_net_copier  <-- rx_queue_cli -->  client0 (lib_sddf_lwip)
```

`net_system.add_client_with_copier(client0, client0_net_copier)` wires this
up. One copier is instantiated per client (`client0_net_copier`,
`client1_net_copier`, ...) — it is not shared, so there's no cross-client
mutual exclusion to worry about inside this PD.

**Why a copier exists at all:** `net_virt_rx`'s RX data region is where the
Ethernet driver DMAs incoming frames — a region a single client PD must
never be allowed to map, since a vswitch-capable virt_rx may hold frames
belonging to *other* clients in that same region at the same time. The
copier is the trust boundary: it maps both `net_virt_rx`'s shared RX data
region and `client0`'s own private RX data region, and its only job is to
`memcpy` bytes from the former to the latter so that `client0` itself only
ever needs to map memory that belongs to it.

## `net_copy_config_t` — the struct

`net_connection_resource_t` and `region_resource_t` are the same structs PD 1
already showed in full (`code_reading_client.md`'s struct section) — not
repeating them here. The only new struct is `net_copy_config_t` itself, from
[`include/sddf/network/config.h:76-83`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/config.h#L76-L83):

```c
typedef struct net_copy_config {
    char magic[SDDF_NET_MAGIC_LEN];
    net_connection_resource_t rx;
    region_resource_t rx_data[SDDF_NET_MAX_CLIENTS];

    net_connection_resource_t client;
    region_resource_t client_data;
} net_copy_config_t;
```

Two connections, same shape as `net_client_config_t`'s `rx`/`tx` from PD 1,
but both are RX-flavoured here:

- **`rx`** — the connection *up* to `net_virt_rx`. `free_queue`/`active_queue`
  are the shared rings; `id` is the channel used to notify virt_rx.
- **`rx_data[SDDF_NET_MAX_CLIENTS]`** — an *array* of data regions, indexed
  by a buffer's `oid`, not a single region. In the plain (non-vswitch)
  topology used by `echo_server` there's effectively one entry in use, but
  the array exists because a vswitch-backed virt_rx can hand the copier
  buffers that live in more than one underlying region (see the `oid`
  comment on `net_buff_desc_t` below) — the copier has to be able to resolve
  "which region does this buffer's offset apply to" per-buffer, not once
  for the whole queue.
- **`client`** — the connection *down* to `client0`. This is *literally the
  same shared free/active queue pair* that `client0`'s own
  `net_client_config_t.rx` points at — `client.free_queue`/`client.active_queue`
  and `client0`'s `rx.free_queue`/`rx.active_queue` are the same physical
  memory, mapped into two different PDs. `id` is the channel used to notify
  `client0`.
- **`client_data`** — a single region: `client0`'s private RX data region,
  mapped into the copier's address space so it can write into it directly.

Concrete values for `client0_net_copier` in the `echo_server` example build
(`qemu_virt_aarch64`), read directly out of `network_copy0.elf` with `lldb`
(confirmed to be `client0_net_copier`'s ELF, not `client1`'s, by diffing its
`.net_copy_config` section against `net_copy_client0_net_copier.data` — see
[[sddf-config-blob-inspection]]):

```
rx.free_queue    : vaddr=0x20000000 size=0x3000   // .../queue/net_virt_rx/client0_net_copier/free
rx.active_queue  : vaddr=0x20003000 size=0x3000   // .../queue/net_virt_rx/client0_net_copier/active
rx.num_buffers   : 512
rx.id            : 0                              // <channel> net_virt_rx <-> client0_net_copier
rx_data[0]       : vaddr=0x2000c000 size=0x100000 // .../net/rx/data/device, phys_addr=0x5fef0000
rx_data[1..63]   : all zero — unused (no vswitch in this build)

client.free_queue   : vaddr=0x20006000 size=0x3000   // .../queue/client0_net_copier/client0/free
client.active_queue : vaddr=0x20009000 size=0x3000   // .../queue/client0_net_copier/client0/active
client.num_buffers  : 512
client.id           : 1                              // <channel> client0_net_copier <-> client0
client_data         : vaddr=0x2010c000 size=0x100000 // .../net/rx/data/client/client0
```

(region names abbreviated as before; each is prefixed
`virtio_mmio@a000000/net` in `echo_server.system`.)

Two things worth being concrete about, now that both ends of the shared
rings have been dumped:

- **`rx_data[0]` is the actual DMA region**, `virtio_mmio@a000000/net/rx/data/device`
  — `phys_addr=0x5fef0000` — the same physical memory the Ethernet driver
  writes received frames into and that `net_virt_rx` itself maps. The copier
  maps it too, purely to read bytes back out during the `memcpy` in
  `rx_return()`. `oid` is always `0` in this build (no vswitch), so
  `rx_data[1..63]` — reserved for a vswitch's other client regions — sit
  unused, all-zero, exactly as PD 1's `net_client_config_t.rx_data`/`tx_data`
  never touch a vswitch path either.
- **The vaddr mismatch is the point, not a discrepancy.** PD 1's dump
  recorded `client0`'s own view of this *same physical queue pair* as
  `rx.free_queue: vaddr=0x20012000` / `rx.active_queue: vaddr=0x20015000`
  (`code_reading_client.md`). Here, the copier's `client.free_queue`/
  `client.active_queue` are `0x20006000`/`0x20009000` — different numbers,
  same underlying `virtio_mmio@a000000/net/queue/client0_net_copier/client0/{free,active}`
  region, just mapped at whatever vaddr each PD's own address space happened
  to get assigned. This is exactly why `net_buff_desc_t.io_or_offset` has to
  be a region-relative *offset*, never a raw vaddr — a raw vaddr baked into
  a descriptor would be meaningless the instant it crossed into the other
  PD's address space.

## `init()`: one real state change

```c
net_queue_handle_t rx_queue_virt;
net_queue_handle_t rx_queue_cli;

void init(void)
{
    assert(net_config_check_magic(&config));
    net_queue_init(&rx_queue_cli, config.client.free_queue.vaddr, config.client.active_queue.vaddr,
                   config.client.num_buffers);
    net_queue_init(&rx_queue_virt, config.rx.free_queue.vaddr, config.rx.active_queue.vaddr, config.rx.num_buffers);

    net_buffers_init(&rx_queue_cli, 0);
}
```

The two `net_queue_init` calls just wire up handles — pointers + `capacity`,
no shared memory touched. `rx_queue_virt` is the copier's *upstream* handle
(shared with virt_rx); `rx_queue_cli` is its *downstream* handle (shared
with client0) — same generic `net_queue_handle_t`/`net_queue_init` API used
everywhere else in the network stack
([`queue.h`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/queue.h)).

`net_buffers_init(&rx_queue_cli, 0)`
([`queue.h:246-256`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/queue.h#L246-L256))
is the only call that actually changes shared state: it writes `capacity`
descriptors, `{ io_or_offset = i * NET_BUFFER_SIZE, len = 0 }`, into
`rx_queue_cli.free` — the same physical ring as `client0`'s own `rx.free`.
This is the copier *assigning* client0's fixed RX buffer-slot offsets, once,
at boot: offsets into `client0`'s private RX data region that keep
circulating between free and active for the life of the system, never
reassigned. It's the mechanism behind PD 1's finding that `client0`'s RX
"pbuf pool" is really just `capacity` fixed-size slots passed back and
forth — this line is where that fixed mapping actually gets created.

And that's it — `rx_queue_virt.free` isn't touched here, and unlike
`echo.c`'s `init()`, nothing runs afterward that would touch anything
indirectly either: there's no equivalent of `sddf_lwip_init()`'s nested
`dhcp_start()`, no notify call at the end of this function. So this one
`net_buffers_init` call *is* the entire state change `init()` causes:
`rx_queue_cli.free` goes from `0` to `512`, and the function returns. (Why
`rx_queue_virt.free` is never seeded at all, by anyone, is covered in the
table just below.)

## The four queues around this PD: who produces, who consumes

Same table style as PD 1's producer/consumer table, scoped to the two rings
this PD actually touches. One row per PD, one column per queue, verified
against call sites in both `copy.c` and `virt_rx.c`:

| | `rx_queue_virt.active` | `rx_queue_virt.free` | `rx_queue_cli.active` | `rx_queue_cli.free` |
|---|---|---|---|---|
| `net_virt_rx` | producer — `rx_return`, [virt_rx.c:93,103](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L93) | consumer — `rx_provide`, [virt_rx.c:137](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L137) | -- | -- |
| `client0_net_copier` | consumer — `rx_return`, [copy.c:41,63](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L41) | producer — `rx_return`, [copy.c:57,66](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L57) | producer — `rx_return`, [copy.c:52](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L52) | consumer — `rx_return`, [copy.c:30](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L30); **+ initial seed at boot** — `net_buffers_init()`, [copy.c:105](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L105) |
| `client0` | -- | -- | consumer — `sddf_lwip_process_rx`, [lib_sddf_lwip.c:374](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L374) | producer — `interface_free_buffer`, [lib_sddf_lwip.c:268](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L268) |

`rx_queue_cli` is, unsurprisingly, the exact same queue as PD 1's
`rx_active`/`rx_free` columns — this table's last column and PD 1's table's
first two columns describe the same physical rings from the two different
PDs sharing them. The one genuinely new row here is `net_virt_rx`, and the
one asymmetry worth noting: `client0_net_copier` gets an "initial seed at
boot" on `rx_queue_cli.free` (it owns that assignment, as covered above),
but there's no equivalent seed anywhere for `rx_queue_virt.free` — nobody
pre-populates it; it only ever fills reactively, as this PD hands buffers
back after either copying or dropping them.

## `rx_return()`: the whole PD in one function

```c
void notified(sddf_channel ch)
{
    rx_return();
}
```

`notified()` ignores `ch` entirely — this PD has exactly one job (move RX
data from virt down to the client) and two independent events can trigger
it, on two different channels:

- **`net_virt_rx` → copier**, on the copier's `rx.id` channel — **`0`**, per
  the concrete dump above — when it fills an active buffer for this client:
  `sddf_notify(config.clients[client].conn.id)` in `virt_rx.c`'s `rx_return()`
  ([`virt_rx.c:120-124`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L120-L124)).
- **`client0` → copier**, on the copier's `client.id` channel — **`1`**, per
  the concrete dump above — when it frees an RX buffer back onto
  `rx_queue_cli.free`: the rx branch of `sddf_lwip_maybe_notify()`
  ([`lib_sddf_lwip.c:519-527`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L519-L527)),
  gated on `notify_rx && net_require_signal_free(&sddf_state.rx_queue)` —
  `sddf_state.rx_queue` there is this same `rx_queue_cli`.

Both land in the same `rx_return()` call regardless of which channel fired,
since either one means "something changed that this drain might be able to
act on."

```c
void rx_return(void)
{
    bool client_enqueued = false;
    bool virt_enqueued = false;
    bool reprocess = true;

    while (reprocess) {
        while (!net_queue_empty_active(&rx_queue_virt)) {
            if (!net_queue_empty_free(&rx_queue_cli)) {
                net_buff_desc_t cli_buffer, virt_buffer = { 0 };
                int err = net_dequeue_free(&rx_queue_cli, &cli_buffer);
                assert(!err);

                if (cli_buffer.io_or_offset % NET_BUFFER_SIZE
                    || cli_buffer.io_or_offset >= NET_BUFFER_SIZE * rx_queue_cli.capacity) {
                    sddf_dprintf(...);
                    continue;
                }

                err = net_dequeue_active(&rx_queue_virt, &virt_buffer);
                assert(!err);

                void *cli_addr = config.client_data.vaddr + cli_buffer.io_or_offset;
                assert(config.rx_data[virt_buffer.oid].vaddr != 0);
                void *virt_addr = config.rx_data[virt_buffer.oid].vaddr + virt_buffer.io_or_offset;

                memcpy(cli_addr, virt_addr, virt_buffer.len);
                cli_buffer.len = virt_buffer.len;

                err = net_enqueue_active(&rx_queue_cli, cli_buffer);
                assert(!err);
                err = net_enqueue_free(&rx_queue_virt, virt_buffer);
                assert(!err);

                client_enqueued = true;
            } else {
                net_buff_desc_t virt_buffer = { 0 };
                int err = net_dequeue_active(&rx_queue_virt, &virt_buffer);
                assert(!err);
                err = net_enqueue_free(&rx_queue_virt, virt_buffer);
                assert(!err);
            }
            virt_enqueued = true;
        }

        net_request_signal_active(&rx_queue_virt);
        reprocess = false;
        if (!net_queue_empty_active(&rx_queue_virt)) {
            net_cancel_signal_active(&rx_queue_virt);
            reprocess = true;
        }
    }

    if (client_enqueued && net_require_signal_active(&rx_queue_cli)) {
        net_cancel_signal_active(&rx_queue_cli);
        sddf_notify(config.client.id);
    }
    if (virt_enqueued && net_require_signal_free(&rx_queue_virt)) {
        net_cancel_signal_free(&rx_queue_virt);
        sddf_deferred_notify(config.rx.id);
    }
}
```

### The success path

For each filled buffer sitting in `rx_queue_virt`'s active ring, provided
`client0` currently has a free buffer available:

1. Pop `cli_buffer` off `rx_queue_cli.free` — one of the fixed slots
   `net_buffers_init` assigned at boot.
2. Pop `virt_buffer` off `rx_queue_virt.active` — a filled buffer, addressed
   by `(oid, io_or_offset)` into one of `config.rx_data[]`'s regions.
3. `memcpy` from `virt_addr` (virt_rx's/driver's region) to `cli_addr`
   (client0's private region) — this copy *is* the isolation boundary; it's
   the only place packet bytes cross from shared/DMA-visible memory into a
   client's private memory.
4. Push the now-filled `cli_buffer` onto `rx_queue_cli.active` — this is
   what `client0`'s `sddf_lwip_process_rx()` will dequeue.
5. Push `virt_buffer` back onto `rx_queue_virt.free` — recycling the virt
   slot back to virt_rx, **without resetting its `len` field**. The comment
   at
   [`copy.c:55-56`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L55-L56)
   explains why: in a vswitch topology, a buffer freed back to virt_rx may
   actually get reused as a Tx buffer with its content/length still valid,
   so the length is deliberately preserved rather than zeroed. In the plain
   `echo_server` topology (no vswitch) this just means the recycled
   descriptor's `len` is stale/irrelevant until the driver overwrites it.

### The backpressure path (client has no free buffer)

If `rx_queue_cli.free` is empty when a filled `virt_buffer` is seen, the
`else` branch runs: pop it off `rx_queue_virt.active` and immediately push
it straight back onto `rx_queue_virt.free`. No `memcpy`, no enqueue onto
`rx_queue_cli.active` — **the packet is silently dropped**. This is the
natural drop-on-backpressure behaviour when `client0` (or its lwIP stack)
is behind on returning RX buffers: the copier can't manufacture more client
buffers, so it just recycles the virt slot and moves on. `client_enqueued`
is *not* set in this branch, but `virt_enqueued` still is — a virt free-ring
enqueue happened either way.

### The arm/recheck loop

The outer `while (reprocess)` is the same drain-arm-recheck idiom as PD 1's
`sddf_lwip_process_rx()` loop — see PD 1's notify-skip section for the
mechanism itself. PD 1's livelock caveat (re-check missing a secondary
resource, not just queue emptiness) doesn't transfer here: this loop's
re-check condition is purely `net_queue_empty_active`, with no second
resource like a pbuf pool to fall out of sync with it.

### The two notifies at the end, and why they're not both `sddf_deferred_notify`

Two independent decisions, each gated by that side's own `consumer_signalled`
flag (the notify-skip protocol from PD 1 — `net_require_signal_*` /
`net_cancel_signal_*`, unchanged here):

- **Client got data → `sddf_notify(config.client.id)`.** Immediate.
- **Virt got a free buffer back → `sddf_deferred_notify(config.rx.id)`.**
  Deferred to the Microkit runtime's return path.

PD 1 already flagged *why* this pairing matters — its "hide the
deferred-notify arbitration behind a helper" suggestion names
`microkit_have_signal`/`microkit_signal_cap` as Microkit's single-slot
resource, shared across a whole `notified()` invocation, not a queue.
`rx_return()` is a second, concrete instance of that same constraint: it has
two notify candidates per call, and only one of them can safely take the
deferred path — hence one immediate `sddf_notify` and one
`sddf_deferred_notify`, never both deferred. It's correct today because this
function never has more than one deferred candidate per call, but it's a
sharp edge: adding a third notify target here without noticing the
single-slot constraint would silently drop a notification rather than fail
loudly.

## A caveat: the bad-offset `continue` leaks a client buffer

```c
if (cli_buffer.io_or_offset % NET_BUFFER_SIZE
    || cli_buffer.io_or_offset >= NET_BUFFER_SIZE * rx_queue_cli.capacity) {
    sddf_dprintf(...);
    continue;
}
```

`cli_buffer` has already been popped off `rx_queue_cli.free` by this point.
If its offset fails the alignment/bounds check, `continue` jumps back to
the `while (!net_queue_empty_active(&rx_queue_virt))` condition — but
`cli_buffer` itself is never pushed back onto any ring. It's just dropped.
Since offsets are fixed-assigned once at boot by `net_buffers_init` and
never touched again by this PD, this should be unreachable in practice —
the only way to trigger it is `client0` itself handing back a corrupted
descriptor into its own free ring. But if that ever happens (bug in
`client0`, or a compromised/misbehaving client in a less trusting
deployment), the effect is a **permanent shrink of `client0`'s own
free-buffer pool by one, per bad descriptor** — not a cross-client issue
(this copier only ever touches one client's queues), but a caveat worth
flagging the same way PD 1 flagged trusting asserts as invariants: this
`continue` is silently discarding state rather than either dropping the
*virt* buffer too (matching the backpressure path) or asserting.
