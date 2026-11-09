# Ring

A buffered channel: `tx` sends five values through a ring, `rx` receives
them.

```
fire run demo/ring/
```

prints

```
rx: got 1 sum 1
rx: got 2 sum 3
rx: got 3 sum 6
rx: got 4 sum 10
rx: got 5 sum 15
```

`Chan c = tx --> rx via ring<uint64>` is a one-way, buffered channel. Its
region is mapped into both PDs and `fic` runs filib's ring on it
(`filib/src/ring.rs`): `c!v` copies `v` into the next free slot and notifies
`rx`; `c?v` copies the head into `v` and frees the slot. A value goes in and
out by copy, so a channel that passes a reference is one whose payload is an
address.

`tx` sends all five in `Init`, before `rx` runs. A Microkit notification is a
single pending bit, so `rx` is woken once for five values. `fic` turns a
receive on a buffered channel into a test of the ring, not of the
notification, and the generated `notified` repeats until the ring is empty:
that is why all five arrive.

With the ring full a send is lost and the sender goes on, as CoreFi's Loss
rule says; a receive on an empty ring waits. This ring holds 511 values (a
4 KiB page: the 8-byte header, then 8-byte slots), so the demo does not reach
Loss; the ring's own unit tests do.

`ack` is a signal `rx` never sends. Microkit requires every PD's `notified` to
start with a receive, and `tx` has no other channel to receive on; the two
channels are a cycle, so `fire.toml` sets `allow_wf2_cycles`.
