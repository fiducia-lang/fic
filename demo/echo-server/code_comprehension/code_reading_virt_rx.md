# sDDF echo_server: RX virtualiser PD (`net_virt_rx`)

PD in the reading-notes chain, alongside
[code_reading_client.md](code_reading_client.md) (PD 1),
[code_reading_copy.md](code_reading_copy.md) (PD 2),
[code_reading_virt_tx.md](code_reading_virt_tx.md) (PD 3), and
[code_reading_driver.md](code_reading_driver.md) (PD 4). Same source pin:
commit
[`ff1e68992f0097a874f33c1d79780f1a66110dff`](https://github.com/au-ts/sddf/tree/ff1e68992f0097a874f33c1d79780f1a66110dff).

The whole PD is one file:
[`network/components/virt_rx.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_rx.c)
(206 lines).

## Where this PD sits, and the structural mirror to `virt_tx`

`net_virt_rx` is **shared across all clients** — one instance for the whole
system, like `net_virt_tx`. It's the demultiplexer for the RX direction:
one driver's incoming packets → N clients (via `Copy`), the reverse
topology of `virt_tx`'s N clients → one driver.

```
eth_driver --> net_virt_rx --+--> copy0
                              +--> copy1
                              +--> ...
```

Once you line the two virtualisers up, the shapes mirror exactly —
`rx_provide()` has the same *shape* as `virt_tx.c`'s `tx_provide()` (a
per-client sweep, fanning **in** from N sources to one shared driver-facing
queue, one combined notify at the end), and `rx_return()` has the same
*shape* as `tx_return()` (draining the one shared driver-facing queue,
fanning **out** to N clients, per-client notify decisions at the end) —
just with `free`/`active` swapped, since RX and TX move data in opposite
directions relative to the driver:

| | `virt_tx.c` | `virt_rx.c` | Shape |
|---|---|---|---|
| Per-client fan-in to shared driver queue | `tx_provide()` (drains `active[tx_cli[c]]` → `active[drv_tx]`) | `rx_provide()` (drains `free[rx_cpy[c]]` → `free[drv_rx]`) | N→1, deterministic per-client loop, one combined notify |
| Shared driver queue fanning out to clients | `tx_return()` (drains `free[drv_tx]`, routes to clients) | `rx_return()` (drains `active[drv_rx]`, routes to clients) | 1→N, per-item destination decision, per-client notify |

This symmetry is exact enough that the UPPAAL template for this PD reuses
`Tx_virt`'s template shape directly (see "How the UPPAAL model handles
this" below) rather than being designed from scratch.

## The one thing `virt_tx` never has to deal with: broadcast

This is the real new content in this file. `rx_return()`'s per-buffer
dispatch (`virt_rx.c:60-128`) is a **three**-way branch, not two:

```c
int client = get_mac_addr_match((ether_hdr_t *)buffer_vaddr);
if (client == BROADCAST_ID) {
    // fan out ONE buffer to ALL clients simultaneously, refcounted
    ...
} else if (client >= 0) {
    // unicast: route to exactly one client
    ...
} else {
    // no match at all: hand the buffer straight back to the driver
    ...
}
```

`get_mac_addr_match()` (`:43-58`) checks the packet's destination MAC
against every client's registered MAC(s) (`config.clients[c].mac_addrs[]`)
first, then falls back to checking for the broadcast MAC
(`mac802_addr_is_bcast`), returning `BROADCAST_ID` (`-2`), a client index
(`>=0`), or `-1` for none of the above.

**Broadcast** (`:84-97`): the *same* buffer is enqueued into **every**
client's `active` queue at once (`for (int i = 0; i < config.num_clients;
i++) { net_enqueue_active(&state.rx_queue_clients[i], buffer); }`) — one
physical buffer, N logical references. `buffer_refs[ref_index]` (a
byte-per-buffer array sized to the driver queue's capacity, the
`buffer_metadata` region — see `config.h:57-74`) is set to
`config.num_clients` up front. The buffer can only go back to the driver's
free queue once **every** client has released its reference — tracked in
`rx_provide()` (`:142-149`): each client's return decrements the shared
refcount, and only the client whose decrement brings it to exactly `0`
actually forwards the buffer back to `state.rx_queue_drv.free`
(`:147-157`). Every other client's return is a silent no-op past the
decrement (`continue`).

**Unicast** (`:98-105`): ordinary case, refcount set to `1`, enqueued into
exactly one client's `active` queue.

**No match** (`:106-111`): the buffer never reaches any client at all —
`rx_return()` immediately re-enqueues it onto `state.rx_queue_drv.free`
itself (rebasing the offset back to an IO address first, same rebase
direction as the unicast/broadcast enqueue paths), setting `notify_drv =
true`. No refcount bookkeeping needed since it was never handed to a
client. This is a real, reachable path in the real deployment (ARP
requests without a client-side handler, unrecognised multicast, etc.), not
a defensive-only branch.

## `rx_provide()`: per-client drain, refcount-aware forward

Structurally the per-client sweep already described above. Per buffer
popped off `state.rx_queue_clients[client].free` (`:135-157`):

1. Bounds-check the offset (`:139-140`), same shape as the copier's and
   `virt_tx`'s equivalent checks.
2. Decrement `buffer_refs[ref_index]` (`:145`).
3. If still nonzero (another client hasn't released its copy of a
   broadcast buffer yet), `continue` — this client's return is done, but
   the buffer stays "in flight" system-wide (`:147-149`).
4. Only once the refcount actually reaches `0` (either it was a unicast
   buffer with refcount `1` to begin with, or it's the *last* client
   releasing a broadcast buffer) does the buffer get rebased and handed
   back to `state.rx_queue_drv.free` (`:155-157`).

The `assert(buffer_refs[ref_index] != 0)` at `:143` (before the
decrement) is the same "trust the invariant" shape as every other PD's
`assert`s in this codebase — genuinely a no-op outside
`CONFIG_DEBUG_BUILD` (`echo_server_audit.md` Finding 1) — so a client
double-returning the same buffer, or returning one it was never given,
would silently underflow the `uint8_t` refcount rather than crash.

## `notified()`: same "ignore `ch`, run both halves unconditionally" pattern as `virt_tx`

```c
void notified(sddf_channel ch)
{
    rx_return();
    rx_provide();
}
```

Identical shape to `virt_tx.c`'s `notified()` — two independent triggers
(driver notifying "new packets", a client notifying "buffer returned")
land in the same handler, always both functions run, always in this order
(return first, then provide — "make room/deliver before asking for more",
same style choice `virt_tx.c` makes, not a correctness requirement, since
`rx_return()` only touches `active[drv_rx]`/each client's `active` queue,
and `rx_provide()` only touches each client's `free` queue and
`free[drv_rx]` — disjoint state, no ordering dependency between them).

## `init()`: the one PD that seeds `free[drv_rx]` — and why that's not actually an exception once you look at who's producing what

```c
for (int i = 0; i < config.num_clients; i++) {
    net_queue_init(&state.rx_queue_clients[i], ...);
}
net_queue_init(&state.rx_queue_drv, ...);
net_buffers_init(&state.rx_queue_drv, config.data.io_addr);   // :199

if (net_require_signal_free(&state.rx_queue_drv)) {
    net_cancel_signal_free(&state.rx_queue_drv);
    sddf_deferred_notify(config.driver.id);
}
```

`echo_server.md`'s free-ring table flags `rx_drv`'s free ring as "seeded by
its producer, not consumer" — an exception to the general pattern where
each PD seeds only the free ring it's the *consumer* side of. Reading this
file resolves *why* it's not really an exception at all: for the
`driver`↔`net_virt_rx` pair, **`net_virt_rx` is the free-ring producer in
steady-state operation**, not the driver — every ordinary `rx_provide()`
call and every `rx_return()` "no match" branch enqueues onto
`state.rx_queue_drv.free`, never the driver itself (the driver only ever
*drains* its own free ring, to hand buffers to hardware). So `net_virt_rx`
seeding that same ring once at boot, via `net_buffers_init`, is `net_virt_rx`
doing at boot exactly the role it already has for the rest of the run — the
apparent exception was really just a naming trap (assuming "the driver's
queue" implies "the driver produces its free ring"), not an inconsistency
in the real protocol. Confirms the model's existing `2*1+1=rx2drv`
("rx_virt→driver: I returned a free buffer") channel-index convention
already had this right.

Also notable: `init()` fires its own boot-time notify-check
(`net_require_signal_free`/`net_cancel_signal_free`/`sddf_deferred_notify`)
immediately after seeding — matching the same "boot-order-dependent,
possibly redundant" pattern already documented for `virt_tx`'s trailing
`tx_provide()` call and the driver's `eth_setup()` chain: whether the
driver has already run its own `init()` by this point determines whether
this notify is strictly necessary or gets picked up "for free" once the
driver eventually looks.

## How the UPPAAL model handles this

**Broadcast is out of scope**, deliberately, the same way hardware/IRQ
timing is out of scope for `Driver`. Our queues are pure token counters
with no per-token identity or payload — broadcast's refcounted
one-buffer-many-owners semantics has no representation in that abstraction
at all (it would require splitting one token into N simultaneously-live
references, fundamentally unlike every other `transfer()` in this model,
which always moves exactly one token from exactly one place to exactly
one other place). Modelling it faithfully would need a real extension to
the token abstraction, not a small addition — deferred, not attempted.

**Unicast and no-match are both modelled**, and both fit the existing
idiom exactly:

- *Unicast fan-out* (`rx_return`'s destination choice) uses the identical
  `select c` pattern already established and audited for `Tx_virt`'s
  `tx_return_one()` (`code_reading_virt_tx.md`'s final section): `c` is
  chosen freely, constrained to clients with spare capacity
  (`size(active[rx_cpy[c]]) + size(free[rx_cpy[c]]) < CAP`), which is
  always satisfiable when it fires and can't overflow any client's queue,
  by the same conservation argument (total per-client buffers conserved at
  `CAP`, so `active[drv_rx]` being non-empty means not every client can
  already be full). Same caveat as `Tx_virt`'s: doesn't prove a
  per-client-*named* liveness property, only that the protocol itself
  can't deadlock or overflow regardless of which client the model
  "guesses."
- *No-match* becomes its own transition: `transfer(active[drv_rx],
  free[drv_rx])` — dequeue from the shared active side, enqueue directly
  back onto the shared free side of the *same* pair. This is a completely
  ordinary use of the existing generic `transfer()` helper (nothing
  special needed for a same-index active→free move) and stays within that
  pair's own conservation — no tokens created or destroyed.

**`rx_provide()`'s refcount logic collapses to nothing**, given broadcast
is out of scope: every buffer's refcount is implicitly `1` for the two
paths we do model, so the decrement-then-check-zero dance in the real code
always immediately proceeds — modelled as a plain per-client drain of
`free[rx_cpy[c]]` into `free[drv_rx]`, no refcount bookkeeping at all,
matching `Tx_virt.tx_provide()`'s already-built shape exactly (same
drain-arm-recheck loop, same "one combined notify to driver at the end").

**`init()`'s `rx_drv` boot-seed** is modelled directly: `Rx_virt`'s own
`Init` transition calls `initQ(free[drv_rx])`, mirroring `net_buffers_init`
— the one queue besides `Client`'s own `free[tx_cli]` that gets seeded at
boot rather than starting empty. Until this template exists, nothing seeds
`free[drv_rx]` at all, so `Driver`'s own `Rx_provide` loop has never had
anything to actually drain in any run so far — this is the piece that
finally makes that side of the model do something.
