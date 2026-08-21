# sDDF echo_server: notes, open questions, and model-checking findings

Everything from the signalling-layer investigation that isn't a confirmed
bug in the real sDDF C source — those live in
[echo_server_audit.md](echo_server_audit.md) instead ("Finding N" below
refers to that report's numbering, which this file doesn't duplicate).
Same source pin: commit
[`ff1e68992f0097a874f33c1d79780f1a66110dff`](https://github.com/au-ts/sddf/tree/ff1e68992f0097a874f33c1d79780f1a66110dff)
for everything below.

## 1. Checked and confirmed safe (no bug, kept for contrast with Finding 2)

Several other unguarded `enqueue`-then-`assert` call sites look identical in
shape to `echo_server_audit.md`'s Finding 2 but are provably unreachable, by
a conservation argument: a queue pair's `free_occupancy + active_occupancy`
can never exceed its fixed `capacity`, so if a dequeue from one side of a
pair just succeeded, the other side's enqueue in the same step cannot be
full.

- `client0`'s `tx_active` full ([`lib_sddf_lwip.c:349`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L349)) and `rx_free` full ([`:268`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L268)) — both ruled out by `client0` owning exactly `capacity` (512) buffer slots per direction, always accounted for in exactly one place.
- `copy.c`'s `rx_queue_cli.active` full ([`copy.c:52`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c#L52)) — same argument, since this enqueue only runs immediately after a successful dequeue from `rx_queue_cli.free`.
- `virt_tx.c`'s `tx_queue_clients[client].free` full ([`virt_tx.c:110`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L110)) — same argument again, *provided* `extract_offset` recovered the right client (which it always does in the real system — this is exactly the fact our UPPAAL model can't rely on without its own capacity guard, see `code_reading_virt_tx.md`'s final section).
- `client0`'s `rx_active` empty ([`lib_sddf_lwip.c:374`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/lib_sddf_lwip/lib_sddf_lwip.c#L374)) — guarded by the loop's own condition, checked immediately before, single-threaded — nothing can drain it out from under itself.

Worth keeping distinct from the confirmed bugs: these `assert`s being
no-ops (`echo_server_audit.md` Finding 1) doesn't matter here, because the
conditions they'd catch can't arise in the first place.

## 2. Open gap, not a confirmed bug: `extract_offset`'s `assert(success)`

`virt_tx.c`'s `extract_offset` call
([`virt_tx.c:106-108`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L106-L108)):

```c
bool success = extract_offset(&buffer.io_or_offset, &client, &oid);
assert(success);
buffer.oid = oid;
```

Same "trust the invariant, no crash if it's wrong" shape as the confirmed
bugs (and per `echo_server_audit.md` Finding 1, genuinely a no-op here too)
— but unlike §1 above, this one isn't backed by a conservation argument. It
assumes every buffer the driver ever returns started as a rebase of some
registered client region. That should always hold for a correctly-
functioning driver, but there's no structural guarantee the way there is
for the free/active capacity arguments above — a compromised or buggy
driver returning a garbage address would silently corrupt `client`/`oid`
rather than fail loudly. Recorded as a gap, not a confirmed bug: haven't
found a reachable path to a bad address, but haven't proven one can't
exist either.

## 3. Design-quality suggestions (not correctness bugs)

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

## 4. Correct-by-contrast (not a bug — the right way to do what Finding 2b got wrong)

`virt_tx.c`'s own oid/offset validation
([`virt_tx.c:50-67`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/virt_tx.c#L50-L67))
checks the same class of thing as `copy.c`'s Finding 2b — but on failure,
explicitly `net_enqueue_free`s the buffer back onto *that same client's* own
free queue before `continue`, instead of dropping it. No leak. Worth noting
specifically because it shows the leak in Finding 2b isn't an inherent
limitation of this style of check — the sibling PD in the same codebase
does it correctly a few files away.

## 5. Unverified assumptions (not bugs — gaps in what's actually checked)

- `notify_rx`/`notify_tx` correctness ([code_reading_client.md](code_reading_client.md)) rests on lwIP's pbuf ref-counting always calling its free callback exactly once, and on no future code path enqueuing onto these queues without going through the two known call sites. Structurally true for this file today; not something the code itself verifies.
- The driver returning `tx_queue_drv` buffers in the same order it received them (assumed by our UPPAAL model's ownership-routing discussion, `code_reading_virt_tx.md`'s final section) is a property of the driver's own implementation, not something `virt_tx.c` enforces or checks. Sharpened in [code_reading_driver.md](code_reading_driver.md): `tx_return()` itself imposes no ordering — it drains the virtio *used* ring strictly in whatever order the hardware/QEMU backend reports completions, which the virtio 1.2 spec permits to be out of submission order. So the real order this assumption depends on lives entirely outside any sDDF source file.
