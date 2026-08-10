# sDDF echo_server: TX virtualiser PD (`net_virt_tx`)

PD 3 in the reading-notes chain, following on from
[code_reading_client.md](code_reading_client.md) (PD 1) and
[code_reading_copy.md](code_reading_copy.md) (PD 2). Same source pin,
commit
[`ff1e68992f0097a874f33c1d79780f1a66110dff`](https://github.com/au-ts/sddf/tree/ff1e68992f0097a874f33c1d79780f1a66110dff).

The whole PD is one file:
[`network/components/virt_tx.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c)
(152 lines). Deliberately kept shorter than the copy.c notes — `net_queue_init`,
the drain-arm-recheck idiom, and the notify-skip protocol are all the exact
same mechanisms already covered there; this note only calls them out where
they differ, and focuses on the parts that are genuinely new.

## Where this PD sits, and the one topology difference that matters

`net_virt_tx` is **shared across all clients** — one instance for the whole
system, not one-per-client like the copier. There is no TX copier: each
client transmits directly into `net_virt_tx`'s per-client queue pair, so
`net_virt_tx` is both the multiplexer (N clients → one driver) and the
demultiplexer (one driver's returns → N clients).

```
client0 --\
client1 ---+--> net_virt_tx --> eth_driver
client2 --/
```

This is the whole reason a "which client does this belong to" problem exists
at all — the RX copier never had one, because it's instantiated per-client
and only ever touches that one client's queues.

## The config struct: `net_virt_tx_client_config_t.regions[]` is new

From
[`include/sddf/network/config.h:33-49`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/config.h#L33-L49):

```c
typedef struct net_virt_tx_data_region {
    device_region_resource_t data;
    uint32_t num_buffers;
} net_virt_tx_data_region_t;

typedef struct net_virt_tx_client_config {
    net_connection_resource_t conn;
    net_virt_tx_data_region_t regions[SDDF_NET_MAX_CLIENTS];
    uint8_t num_regions;
} net_virt_tx_client_config_t;

typedef struct net_virt_tx_config {
    char magic[SDDF_NET_MAGIC_LEN];
    net_connection_resource_t driver;
    net_virt_tx_client_config_t clients[SDDF_NET_MAX_CLIENTS];
    uint8_t num_clients;
} net_virt_tx_config_t;
```

Two arrays worth being precise about, since the reverse-lookup section below
depends on exactly this shape:

- `config.clients[SDDF_NET_MAX_CLIENTS]` — one entry per client PD.
- `config.clients[c].regions[SDDF_NET_MAX_CLIENTS]` — one entry per **TX data
  region that client `c` has**. In `echo_server` each client has exactly one
  (`num_regions == 1`), but the field exists so a client with multiple TX
  buffer pools is expressible.
- `device_region_resource_t.io_addr` (from
  [`include/sddf/resources/device.h:19-22`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/resources/device.h#L19-L22))
  is the field that makes the reverse lookup possible: every region this PD
  maps has a physical/IO base address recorded alongside its `vaddr`, and
  ranges across different clients' regions never overlap.

Concrete values for `net_virt_tx` in the `echo_server` example build
(`qemu_virt_aarch64`), read directly out of `network_virt_tx.elf` with
`lldb` (same technique as PD 1/PD 2 — see [[sddf-config-blob-inspection]]):

```
num_clients : 2                                   // this build runs two clients, echo0/echo1

driver.free_queue    : vaddr=0x20000000 size=0x5000   // .../queue/net_virt_tx/driver/free
driver.active_queue  : vaddr=0x20005000 size=0x5000   // .../queue/net_virt_tx/driver/active
driver.num_buffers   : 1024
driver.id            : 0                              // <channel> net_virt_tx <-> eth_driver

clients[0].conn.free_queue   : vaddr=0x2000a000 size=0x3000   // .../queue/client0/net_virt_tx/free
clients[0].conn.active_queue : vaddr=0x2000d000 size=0x3000   // .../queue/client0/net_virt_tx/active
clients[0].conn.num_buffers  : 512
clients[0].conn.id           : 1                              // <channel> client0 <-> net_virt_tx
clients[0].num_regions       : 1
clients[0].regions[0].data.region.vaddr : 0x20010000 size=0x100000  // client0's own TX data region
clients[0].regions[0].data.io_addr      : 0x5fdf0000
clients[0].regions[0].num_buffers       : 512

clients[1].conn.free_queue   : vaddr=0x20110000 size=0x3000   // .../queue/client1/net_virt_tx/free
clients[1].conn.active_queue : vaddr=0x20113000 size=0x3000   // .../queue/client1/net_virt_tx/active
clients[1].conn.num_buffers  : 512
clients[1].conn.id           : 2                              // <channel> client1 <-> net_virt_tx
clients[1].num_regions       : 1
clients[1].regions[0].data.region.vaddr : 0x20116000 size=0x100000  // client1's own TX data region
clients[1].regions[0].data.io_addr      : 0x5fcf0000
clients[1].regions[0].num_buffers       : 512

clients[2..63] : all zero — unused (num_clients is 2 in this build)
```

Two things worth being concrete about, now that `extract_offset`'s reverse
lookup has real numbers to check against:

- **The `io_addr` ranges genuinely don't overlap.** `clients[0]`'s TX region
  is `[0x5fdf0000, 0x5fe70000)` (`512 * NET_BUFFER_SIZE` past its base —
  `NET_BUFFER_SIZE` is `0x1000` here), `clients[1]`'s is
  `[0x5fcf0000, 0x5fd70000)` — client 1's range sits entirely *below*
  client 0's, with a real gap between them. `extract_offset`'s linear scan
  over both clients' ranges has exactly one match for any valid address,
  confirming the "ranges never overlap" claim isn't just a comment — it's
  how this specific build's memory map actually looks.
- **Each client's `conn` (the `tx_cli`/`cli2tx`/`tx2cli` side in our model)
  uses a different channel id** — `1` for client0, `2` for client1 — while
  `driver` (`drv_tx` in our model) is channel `0`. This confirms `net_virt_tx`
  really does need `N` independent channel ids on the client-facing side
  (our `tx_cli[N]`/`cli2tx[N]`/`tx2cli[N]` arrays) plus one more, singular,
  channel id for the shared driver side (`drv_tx`) — exactly the asymmetry
  our model's declaration already reflects.

## `init()`: no buffer seeding at all — that's the client's job here

```c
net_queue_init(&state.tx_queue_drv, ...);
for (int i = 0; i < config.num_clients; i++) {
    net_queue_init(&state.tx_queue_clients[i], ...);
}
tx_provide();
```

Just handle wiring, same as every other PD — nothing new here. The side-effect
worth flagging is what's *absent*: unlike the copier's `net_buffers_init`
(which assigns the client's fixed RX slot offsets), `virt_tx` never seeds any
free queue with buffer descriptors. TX buffer offsets are owned by the client
itself — it's the client's own init that seeds its TX free queue and hands
itself the first slot (matches `Client::init_client()` in our model: seed
`free[tx_cli]`, then immediately `transfer` one into `active[tx_cli]` for the
boot-time send). `virt_tx` only ever moves descriptors it's handed; it never
manufactures one.

The trailing `tx_provide()` call is a genuine boot-order-dependent no-op or
real drain, not a fixed no-op: whether it does anything depends on whether
the client(s) it's serving have already run their own `init()` (which queues
the boot-time send) by the time this one runs. Microkit guarantees every
PD's `init()` completes before any PD's `notified()` fires, but not a
relative order *between* different PDs' inits — so this call either finds
nothing (client hasn't init'd yet, will notify `virt_tx` later once it does)
or drains the client's already-queued boot packet immediately. Both are
safe; it's just worth knowing the call isn't dead code.

## `notified()` runs both halves, unconditionally, in a fixed order

```c
void notified(sddf_channel ch)
{
    tx_return();
    tx_provide();
}
```

Same "ignore `ch`, two independent triggers land in the same handler" pattern
as the copier, but here it's *two* functions per call instead of one, always
in this order: return buffers to clients first, then provide new work to the
driver. The two don't actually depend on each other (`tx_return` only touches
`tx_queue_drv.free` and the per-client free queues; `tx_provide` only touches
the per-client active queues and `tx_queue_drv.active`) — so this ordering is
a style choice ("make room before taking more work"), not a correctness
requirement. Worth confirming if we ever want to justify modelling it as one
atomic step vs. two, the way we did for `Client::process_one_rx_packet()`.

## `tx_provide()`: per-client drain, two validations, then the address rebase

Structurally identical to `rx_return()`'s drain-arm-recheck loop, just wrapped
in an outer `for` over every client — skipping re-explanation of that idiom.
Per buffer popped off a client's active queue, in order:

1. **`buffer.oid >= config.clients[client].num_regions`** (line 50) — bounds
   check on which of *this client's own* regions the buffer claims to be in.
2. **offset alignment/bounds check** (line 59), same shape as the copier's
   check.
3. **`cache_clean(buffer_vaddr, ...)`** (line 71) — a real side effect the RX
   path never needed: the buffer's content was written by the client's own
   CPU writes, and the driver will read it via DMA, so the cache has to be
   flushed before the driver can see coherent data. No observable effect on
   any queue state, so — like `!sddf_lwip_pbuf_pool_empty()` in PD 1 — this
   is a candidate for "real, but deliberately out of scope for a
   queue-protocol model" unless cache semantics themselves become something
   we want to verify.
4. **The rebase** (line 73):
   ```c
   buffer.io_or_offset = buffer.io_or_offset
                        + config.clients[client].regions[buffer.oid].data.io_addr;
   ```
   This is the line that matters most for the next section. Up to here,
   `buffer.io_or_offset` was relative to *this client's own* region. After
   this line it's an absolute IO address in the shared physical address
   space the driver operates in — and it's the only thing that survives the
   round trip through `tx_queue_drv`. `client` (the loop variable) and
   `buffer.oid` are not carried along in any field the driver preserves;
   they simply stop being available the moment this descriptor is handed to
   `net_enqueue_active(&state.tx_queue_drv, buffer)`.

Both validation failures (1) and (2) explicitly `net_enqueue_free` the buffer
back onto *that same client's* free queue before `continue` — worth
contrasting with the copier's equivalent check: copy.c's malformed-offset
branch drops the buffer with no requeue at all (a genuine leak, flagged in
its own notes). This one does the correct thing. Don't model this path the
same way we modelled copy's leak.

## `tx_return()` and `extract_offset()`: reconstructing who owns a buffer

This is the tricky part. `tx_queue_drv` is **one shared ring** — by the time
a transmitted buffer comes back on its free side, all that's left is an
absolute IO address and a length; nothing in the descriptor says which
client it came from.

```c
bool extract_offset(uintptr_t *phys, uint8_t *client, uint8_t *oid)
{
    for (uint8_t c = 0; c < config.num_clients; c++) {
        for (uint8_t i = 0; i < config.clients[c].num_regions; i++) {
            if (*phys >= config.clients[c].regions[i].data.io_addr
                && *phys < config.clients[c].regions[i].data.io_addr
                               + config.clients[c].regions[i].num_buffers * NET_BUFFER_SIZE) {
                *phys = *phys - config.clients[c].regions[i].data.io_addr;
                *client = c;
                *oid = i;
                return true;
            }
        }
    }
    return false;
}
```

A linear scan over every client's every region, testing whether the absolute
address falls in that region's `[io_addr, io_addr + num_buffers*NET_BUFFER_SIZE)`
range. On a match it does three things at once: rewrites `*phys` back into a
client-relative offset (undoing `tx_provide`'s rebase exactly), and writes out
both which client (`*client`) and which of that client's regions (`*oid`,
same meaning as `tx_provide`'s `buffer.oid` — client `c`'s own region index,
recomputed rather than trusted). Called at line 106:

```c
bool success = extract_offset(&buffer.io_or_offset, &client, &oid);
assert(success);
buffer.oid = oid;
```

Same "trust the invariant" pattern PD 1 and PD 2 both hit, this time without
the conservation argument that makes those safe — see
[echo_server_audit.md](echo_server_audit.md)'s §6.

Once ownership is recovered, `tx_return()` enqueues the buffer onto
`state.tx_queue_clients[client].free` and defers a per-client notify flag
(`notify_clients[client] = true`) — the fan-out mirror of `tx_provide`'s
fan-in: N independent notify decisions at the end instead of one.

## A bug that changes the severity of every "trusting an assert" finding so far

`assert()` in sddf compiles to a no-op outside `CONFIG_DEBUG_BUILD`, which
`echo_server`'s `Makefile` never defines — so every `assert(!err)` in this
file (and the other two PDs) silently does nothing if its condition is ever
false, rather than crashing. Concretely, for `tx_provide()`'s
`net_enqueue_active(&state.tx_queue_drv, buffer); assert(!err);` (line 74):
if `tx_queue_drv.active` is full, the client's already-dequeued buffer lands
nowhere and is silently, permanently lost. Full writeup, root-cause code, and
why the equivalent call in `tx_return()` (line 110) is actually safe:
[echo_server_audit.md](echo_server_audit.md)'s §1 and §2a.

## How the UPPAAL model resolves this (settled, not open anymore)

Our `queue` struct is a pure `head`/`tail` counter pair — no payload, no
buffer identity, deliberately (same abstraction Promela's `head`/`tail`
bitfields already used). That's exactly what makes `extract_offset`'s trick
unavailable to us: the real code recovers ownership from the buffer's
*address*, and our queues don't carry addresses, or anything else that could
stand in for one.

Two approaches were considered and rejected before landing on the one in the
model:

1. **An ownership FIFO** (push `c` whenever a buffer moves `active[tx_cli[c]]
   → active[drv_tx]`, pop in the same order on the way back) — recovers exact
   ownership without modelling addresses. Rejected: it's data-plane modelling
   under a different name, and sized wrong to boot — real `drv_tx` capacity is
   `N*CAP` (confirmed via `lldb`: `driver.num_buffers=1024` for 2 clients at
   512 each), so a faithful per-slot tag would need to span that whole range,
   landing on a future `Driver` template that has no other reason to carry it.
2. **Unconstrained nondeterministic choice** (pick any client) — simpler, but
   unsound in a way worse than just "imprecise": it can violate a real safety
   invariant, since a client's own `active+free` can never exceed `CAP` in
   reality (a physical memory limit), and misrouting could push it over.

**What the model actually does**: `select c`, constrained to clients with
spare capacity (`active[tx_cli[c]] + free[tx_cli[c]] < CAP`). Always
satisfiable when it fires (total system buffers are conserved at `CAP*N`, so
`free[drv_tx]` being non-empty means not every client can already be full),
never overflows a client's queue, and — because clients are fully symmetric —
any state it reaches is also reachable via correctly-routed, relabelled
clients, so it can't produce a false positive on deadlock-freedom or
no-lost-signal. The one thing it doesn't prove: a per-client-*named* liveness
property ("client 0 specifically always gets back what it sent") isn't
guaranteed, since an adversarial search could route around one eligible
client forever — the same shape of gap as this whole model's existing
no-fair-scheduler caveat, not a new one. See
`echo_server_audit.md` for the full writeup.
