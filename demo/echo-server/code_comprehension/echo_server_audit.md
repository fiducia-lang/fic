# sDDF echo_server: signalling-layer audit report

Consolidated findings from reading `echo.c`/`lib_sddf_lwip.c` (PD 1,
[code_reading_client.md](code_reading_client.md)), `copy.c` (PD 2,
[code_reading_copy.md](code_reading_copy.md)), and `virt_tx.c` (PD 3,
[code_reading_virt_tx.md](code_reading_virt_tx.md)). Same source pin as all
three: commit
[`ff1e68992f0097a874f33c1d79780f1a66110dff`](https://github.com/au-ts/sddf/tree/ff1e68992f0097a874f33c1d79780f1a66110dff).
Grouped by underlying cause, not by which PD they're in — several of these
are the same defect appearing more than once.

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

## 2. Confirmed bugs: silent, permanent buffer loss

Two independent, reachable places where a buffer is consumed from one queue
and never lands anywhere — not delivered, not returned to its source.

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

## 5. Checked and confirmed safe (no bug, included for contrast)

Several other unguarded `enqueue`-then-`assert` call sites look identical in
shape to Finding 2 but are provably unreachable, by a conservation argument:
a queue pair's `free_occupancy + active_occupancy` can never exceed its
fixed `capacity`, so if a dequeue from one side of a pair just succeeded,
the other side's enqueue in the same step cannot be full.

- `client0`'s `tx_active` full ([`lib_sddf_lwip.c:349`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L349)) and `rx_free` full ([`:268`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L268)) — both ruled out by `client0` owning exactly `capacity` (512) buffer slots per direction, always accounted for in exactly one place.
- `copy.c`'s `rx_queue_cli.active` full ([`copy.c:52`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L52)) — same argument, since this enqueue only runs immediately after a successful dequeue from `rx_queue_cli.free`.
- `virt_tx.c`'s `tx_queue_clients[client].free` full ([`virt_tx.c:110`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L110)) — same argument again, *provided* `extract_offset` recovered the right client (which it always does in the real system — this is exactly the fact our UPPAAL model can't rely on without its own capacity guard, see `code_reading_virt_tx.md`'s final section).
- `client0`'s `rx_active` empty ([`lib_sddf_lwip.c:374`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L374)) — guarded by the loop's own condition, checked immediately before, single-threaded — nothing can drain it out from under itself.

Worth keeping distinct from the confirmed bugs above: these `assert`s being
no-ops (Finding 1) doesn't matter here, because the conditions they'd catch
can't arise in the first place.

## 6. Same pattern, not yet known to be safe or unsafe

`virt_tx.c`'s `extract_offset` call
([`virt_tx.c:106-108`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L106-L108)):

```c
bool success = extract_offset(&buffer.io_or_offset, &client, &oid);
assert(success);
buffer.oid = oid;
```

Same "trust the invariant, no crash if it's wrong" shape as everything
above (and per Finding 1, genuinely a no-op here too) — but unlike Finding 5,
this one isn't backed by a conservation argument. It assumes every buffer
the driver ever returns started as a rebase of some registered client
region. That should always hold for a correctly-functioning driver, but
there's no structural guarantee the way there is for the free/active
capacity arguments above — a compromised or buggy driver returning a
garbage address would silently corrupt `client`/`oid` rather than fail
loudly. Recorded as a gap, not a confirmed bug: haven't found a reachable
path to a bad address, but haven't proven one can't exist either.

## 7. Design-quality suggestions (not correctness bugs)

- **Duplicated gated-notify logic, twice over.** `sddf_lwip_maybe_notify()`'s
  `curr == -1 ? defer : ...` arbitration between its two notify candidates
  leaks Microkit's internal single-slot resource contention
  (`microkit_have_signal`/`microkit_signal_cap`) into application code
  ([code_reading_client.md](code_reading_client.md)'s "Third suggestion").
  Separately, `handle_empty_tx_free_default()`
  ([`lib_sddf_lwip.c:202-211`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L202-L211))
  re-implements the identical two-part gate a second time, tied to a
  different trigger ("Fourth suggestion"). A shared helper would remove both
  instances of the duplication at once.
- **Dead copy of queue handles in `echo.c`.** `net_rx_handle`/`net_tx_handle`
  are built, seeded, and handed to `sddf_lwip_init()` by value — never
  referenced again. `sddf_state`'s copy (inside `lib_sddf_lwip.c`) is the
  only one actually used at runtime.

## 8. Correct-by-contrast (not a bug — the right way to do what Finding 2b got wrong)

`virt_tx.c`'s own oid/offset validation
([`virt_tx.c:50-67`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L50-L67))
checks the same class of thing as `copy.c`'s Finding 2b — but on failure,
explicitly `net_enqueue_free`s the buffer back onto *that same client's* own
free queue before `continue`, instead of dropping it. No leak. Worth noting
specifically because it shows the leak in Finding 2b isn't an inherent
limitation of this style of check — the sibling PD in the same codebase
does it correctly a few files away.

## 9. Unverified assumptions (not bugs — gaps in what's actually checked)

- `notify_rx`/`notify_tx` correctness ([code_reading_client.md](code_reading_client.md)) rests on lwIP's pbuf ref-counting always calling its free callback exactly once, and on no future code path enqueuing onto these queues without going through the two known call sites. Structurally true for this file today; not something the code itself verifies.
- The driver returning `tx_queue_drv` buffers in the same order it received them (assumed by our UPPAAL model's ownership-routing discussion, `code_reading_virt_tx.md`'s final section) is a property of the driver's own implementation, not something `virt_tx.c` enforces or checks.
