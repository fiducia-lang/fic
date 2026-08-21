# sDDF echo_server: signalling-layer audit report

Consolidated findings from reading `echo.c`/`lib_sddf_lwip.c` (PD 1,
[code_reading_client.md](code_reading_client.md)), `copy.c` (PD 2,
[code_reading_copy.md](code_reading_copy.md)), `virt_tx.c` (PD 3,
[code_reading_virt_tx.md](code_reading_virt_tx.md)), and `virt_rx.c` (PD 5,
[code_reading_virt_rx.md](code_reading_virt_rx.md)). Same source pin as all
four: commit
[`ff1e68992f0097a874f33c1d79780f1a66110dff`](https://github.com/au-ts/sddf/tree/ff1e68992f0097a874f33c1d79780f1a66110dff).
Grouped by underlying cause, not by which PD they're in — several of these
are the same defect appearing more than once. **Scope: confirmed findings
in the real sDDF C source only** (bugs, dead code, anything established as
fact by reading/tracing the code) — unverified assumptions, open
questions, design suggestions, not-a-bug contrast examples, and bugs/gaps
found in our own UPPAAL model (rather than the C source) live in
[echo_server_notes.md](echo_server_notes.md) instead: skepticism goes to
notes, confirmations go here. A C-source bug surfaced *via* model checking
still belongs here, if one ever is; none of the findings below were found
that way yet.

## 1. Root cause: `assert()` is compiled out in every release build

[`include/sddf/util/util.h:67-79`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/util/util.h#L67-L79):

```c
#ifndef CONFIG_DEBUG_BUILD
#define assert(expr) _unused(expr)
#else
#define assert(expr) do { if (!(expr)) _assert_fail(...); } while(0)
#endif
```

sddf has its own `assert`, not libc's. Outside `CONFIG_DEBUG_BUILD` it
doesn't evaluate its argument meaningfully at all. `echo_server`'s own
`Makefile` never defines `CONFIG_DEBUG_BUILD` — so in the actual deployed
build, **every `assert(!err)`/`assert(success)` in this codebase is a
no-op.** This is listed first because it changes how every other finding
below should be read: not "this would crash if the invariant broke," but
"this silently proceeds on corrupted state, with no crash at all, if the
invariant broke." Confirmed by reading `util.h`/`assert.c` directly, not
assumed from libc conventions.
> **Response from Courtney**: confirmed the understanding is correct. But also she said such asserted case would not actually happen in reality.

## 2. Confirmed bugs: silent, permanent buffer loss

Two independent, reachable places where a buffer is consumed from one queue
and never lands anywhere — not delivered, not returned to its source.

> **Response from Courtney**: those buffer addresses are client(untrusted) provided, at the boundary (copier and tx) will always need to validate buffer address for safety reason, if that address is not within the trusted region, dropping it could be the best defence.

### 2a. `virt_tx.c`'s `tx_provide()`: full `tx_queue_drv` swallows a client's buffer

[`virt_tx.c:73-76`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L73-L76):

```c
buffer.io_or_offset = buffer.io_or_offset + config.clients[client].regions[buffer.oid].data.io_addr;
err = net_enqueue_active(&state.tx_queue_drv, buffer);
assert(!err);
```

`net_enqueue_active`
([`queue.h:156-169`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/queue.h#L156-L169))
checks fullness internally and returns `-1` without touching `tail` if
`tx_queue_drv.active` is full — the queue itself stays consistent. But
thanks to Finding 1, the caller never sees that `-1`; it falls straight
through to `enqueued = true`. The client's buffer was already dequeued from
its own active queue earlier in the same loop iteration (line 47) — it now
exists nowhere. Reachable whenever `N` clients' combined send rate outpaces
the driver draining `tx_queue_drv` (real capacity is `1024 = 2*512` for this
build's 2 clients — confirmed via `lldb` — so it needs genuine simultaneous
pressure from multiple clients, not a single misbehaving one).

### 2b. `copy.c`'s `rx_return()`: bad offset leaks a client buffer

[`copy.c:30-38`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L30-L38):

```c
int err = net_dequeue_free(&rx_queue_cli, &cli_buffer);
assert(!err);

if (cli_buffer.io_or_offset % NET_BUFFER_SIZE
    || cli_buffer.io_or_offset >= NET_BUFFER_SIZE * rx_queue_cli.capacity) {
    sddf_dprintf(...);
    continue;
}
```

Different mechanism from 2a (an explicit `continue`, not an ignored assert
failure) but the same outcome: `cli_buffer` is already dequeued from
`rx_queue_cli.free` and is never re-enqueued anywhere. Permanent shrink of
`client0`'s own free-buffer pool by one, per bad descriptor. Reachable only
if the client itself hands back a corrupted descriptor (a bug in the client,
or a compromised/misbehaving one in a less-trusting deployment) — offsets
are fixed-assigned once at boot by `net_buffers_init` and never touched
again by this PD, so this shouldn't happen with a well-behaved client.

## 3. Confirmed bug: a vacuous assert that checks nothing

[`lib_sddf_lwip.c:462`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L462),
inside `sddf_lwip_init()`:

```c
assert(lib_config.num_pbufs >= sddf_state.rx_queue.capacity);

/* Initialise sddf state */
sddf_state.rx_queue = rx_queue;
```

`sddf_state.rx_queue` isn't assigned until three lines *after* this check.
`sddf_state` is a zero-initialized file-scope global, so at the point the
assert runs, `sddf_state.rx_queue.capacity` is always `0` — the check
reduces to `num_pbufs >= 0`, trivially true regardless of whether the real
invariant holds. Independent of Finding 1 (this one's broken by ordering,
not by being compiled out — it would still be vacuous even in a debug
build). Happens to hold in this build anyway (`num_pbufs = 1024 >= 512`),
but that's the system-description tool's sizing choice, not something this
assert verifies.

> **Response from Courtney**: Confirmed an issue.

## 4. Confirmed bug: a livelock enabled by Finding 3

[`lib_sddf_lwip.c:371-392`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L371-L392):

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

The drain loop can stop for two different reasons (queue empty, or the local
pbuf pool exhausted), but the re-check that decides whether to loop again
only looks at the queue. If the pbuf pool runs dry while `rx.active` still
has entries: arm, re-check (queue still non-empty), disarm, loop, instantly
fail the pbuf-pool condition again — forever. Nothing inside this call can
free a pbuf to break the cycle (that only happens via `interface_free_buffer()`,
which needs `netif.input()` to run, which this spin never reaches again).
This is exactly the invariant Finding 3's broken assert was supposed to
guarantee (`num_pbufs >= rx_queue.capacity`) — a working version of that
assert is what keeps this reachable livelock from ever actually triggering.
Defect in shared `lib_sddf_lwip.c`, not `echo_server`-specific — every
consumer of `sddf_lwip_init()` (also `examples/vswitch/client.c`) shares it.
Whether it triggers in practice depends on the `num_pbufs`/capacity ratio
(generous here — 1024 vs 512) and how fast the application frees pbufs
(`echo_server`'s UDP path frees synchronously; a more buffering-heavy lwIP
client would be more exposed).

>**Response from Courtney**: it won't be an issue if Finding 3's assert works (which !net_queue_empty_active(&sddf_state.rx_queue) implies !sddf_lwip_pbuf_pool_empty()), but she will fix this issue anyways.

## 5. Confirmed dead code: a redundant `continue` in `virt_rx.c`'s `rx_return()`

Not a behavior-changing bug like Findings 1-4 above — removing it changes
nothing. Confirmed dead control flow, not a stylistic guess, so it
belongs here rather than in `echo_server_notes.md`'s design-quality
section.

[`virt_rx.c:84-97`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L84-L97):

```c
if (client == BROADCAST_ID) {
    ...
    for (int i = 0; i < config.num_clients; i++) {
        err = net_enqueue_active(&state.rx_queue_clients[i], buffer);
        assert(!err);
        notify_clients[i] = true;
    }
    continue;
} else if (client >= 0) {
    ...
```

The `continue` targets the enclosing `while (!net_queue_empty_active(&state.rx_queue_drv))`
loop (`:65-112`) — but since the three branches (`BROADCAST_ID`/`client >= 0`/else)
are an exhaustive `if`/`else if`/`else` chain, control already falls
through to the end of that same loop body with or without it. Removing the
`continue` changes nothing. Likely defensive style — guarding against a
future edit adding shared cleanup code after the `if`/`else if`/`else`
chain that shouldn't run for the broadcast case — but as written today,
dead control flow.

> **Response from Courtney**: confirmed but not critical.

## 6. Confirmed bug (Finding 1 family, worse consequence): unchecked client offset in `virt_rx.c`'s `rx_provide()` drives an out-of-bounds DMA write into the driver's RX buffer

[`virt_rx.c:136-155`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L136-L155):

>**Response from Courtney**: not an issue because sddf network components are trusted and copier will guard on that checking.

```c
int err = net_dequeue_free(&state.rx_queue_clients[client], &buffer);
assert(!err);
assert(!(buffer.io_or_offset % NET_BUFFER_SIZE)
       && (buffer.io_or_offset < NET_BUFFER_SIZE * state.rx_queue_drv.capacity));

int ref_index = buffer.io_or_offset / NET_BUFFER_SIZE;
assert(buffer_refs[ref_index] != 0);
buffer_refs[ref_index]--;
...
buffer.io_or_offset = buffer.io_or_offset + config.data.io_addr;
err = net_enqueue_free(&state.rx_queue_drv, buffer);
```

Same root cause as Finding 1 (`assert()` compiled out, so the bounds check on
line 139-140 never runs), but a different, more severe consequence class than
Findings 2a/2b's silent buffer loss: this path ends in an **out-of-bounds
physical write**, not just a dropped buffer.

`buffer.io_or_offset` here is entirely client-supplied — `rx_free` is shared
memory the client PD writes directly (no marshaling boundary), and unlike
`copy.c`'s equivalent check (Finding 2b, a real `if`/`continue`), this one has
no runtime effect at all. Contrast with `virt_tx.c`'s equivalent check
([virt_tx.c:59-61](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L59-L61)),
which is a real `if (...) { log; requeue; continue; }` — RX and TX are
asymmetric here, and only TX's guard is live.

If the offset escapes unchecked: (1) `ref_index = offset / NET_BUFFER_SIZE`
can index `buffer_refs[]`
([`virt_rx.c:24`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c#L24))
out of bounds inside the virtualizer's own memory; (2) if that doesn't crash,
the offset is rebased (`+ config.data.io_addr`) into an absolute physical
address and hits the driver's free queue with zero further validation — the
driver will program the NIC to DMA the next received packet's bytes to that
address.

Two things confirmed make this a real, not just theoretical, out-of-bounds
write: RX uses a single shared `data` region for all clients
([`config.h:57-74`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/include/sddf/network/config.h#L57-L74),
`net_virt_rx_config_t.data`), so there's no secondary per-client check to
catch a bad offset either; and this `echo_server` build's system description
(`examples/echo_server/meta.py`) configures no IOMMU/SMMU — every DMA-facing
region is a plain `MemoryRegion(paddr=...)` with no hardware address
translation, so nothing outside this one dead `assert()` stands between a
corrupted offset and an actual physical write. Reachable only if the client
PD itself is compromised or buggy (e.g. a memory-safety bug in its own lwIP
stack) — well-behaved client code (`lib_sddf_lwip.c`'s
`interface_free_buffer()`) only ever echoes back offsets it was originally
handed by the virtualizer, so this isn't triggerable by network input alone
without such a bug in the client.

