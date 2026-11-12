# Demo: Ethernet, ported from Microkit's `example/ethernet`

Two NICs joined through `pass`, which forwards every frame to the other
network and keeps a periodic timeout on a timer PD, `gpt`. It is Microkit's
[`example/ethernet`](https://github.com/seL4/microkit/tree/main/example/ethernet)
on QEMU's `virt` machine: virtio-net instead of the i.MX8's ENET, and the Arm
generic timer (as in [`demo/timer`](../timer/)) instead of the i.MX8's GPT.

Four PDs, at upstream's priorities:

| PD | Priority | Role |
|---|---|---|
| `eth_outer` | 99 | outer NIC (IRQ 79): received frames to `o2p`, frames from `p2o` transmitted |
| `eth_inner` | 98 | inner NIC (IRQ 78): the same with `i2p` and `p2i` |
| `pass` | 100 | forwards `o2p` → `p2i` and `i2p` → `p2o`; sets a one-second timeout on `gpt` by call |
| `gpt` | 254 | the timer (IRQ 30): answers `pass`'s call, notifies `pass` on `fired` when the timeout expires |

The four rings are buffered channels of `Frame`; `arm` is a `Sync
Chan<uint64>` (upstream's protected call with label 1), so this is the first
demo with a synchronous channel. `allow_wf2_cycles = true`: each NIC and
`pass`, and `pass` and `gpt`, form channel cycles, so deadlock freedom is
`fire verify`'s to decide.

## Running it

```
fire run demo/ethernet/              # boots it in QEMU
python3 demo/ethernet/inject.py     # in another terminal, once the NICs are up
```

`inject.py` sends four frames into each NIC and checks that all four come out
of the other one, payload unchanged, and none come back out of the one they
went in on:

```
outer -> inner: injected 4, received 4, 4 payload-identical
outer: nothing reflected
inner -> outer: injected 4, received 4, 4 payload-identical
inner: nothing reflected
RESULT: PASS
```

while `gpt` prints `timeout at <ns>` once a second.

## Contracts

`fire verify` proves 8 functions, 66 goals, with the absence of runtime
errors: `eth.c` (a frame read, tagged with its network, and transmitted with
its length clamped to its buffer) and `timer.c` (as in `demo/timer`, plus
`timer_stop`). Assumed (`fire.toml`'s `assume`): the virtio-net driver, as in
`demo/datadiode`, and the generic timer's register accesses, as in
`demo/timer`. fic's six memory routines are proved by fic.

## Verification status: deadlock freedom only, and only at a reduced cap

`spec/ethernet.q` holds one query, `A[] not deadlock`. The others (a frame
crosses each way, no lost wake-up on each ring, no reflection, the timeout
call) are in `unchecked.q`, outside `spec/`, because the state space is too
large to check them.

fic's model caps each ring at 3 values (`xta_backend::queue::MODEL_CAPACITY`;
these rings hold about a thousand frames). Deadlock freedom, on copies of the
emitted model with only that cap lowered (each queue's initialiser
`{ 0, false, 3 }`), with verifyta 5.0's default options on an Apple M4 Pro
with 48 GB:

| Model ring cap | Result | States explored | CPU time | Peak memory |
|---|---|---|---|---|
| 1 | satisfied | 50,032,709 | 283 s | 4.2 GB |
| 2 | satisfied | 215,342,487 | 1,358 s | 17.5 GB |
| 3 (as emitted) | not yet known | | | |

`model/ethernet.xta` is the model as `fire build --target=xta` emits it, at
cap 3, so the cap-3 run can be repeated on a machine with more memory without
building the demo:

```
verifyta -u demo/ethernet/model/ethernet.xta demo/ethernet/spec/ethernet.q
```

`-u` prints the state counts. Keep verifyta's default space optimisation
(`-S 1`): `-S 2` stores fewer states and re-explores some, so its counts do not
compare with the table above.

## Differences from upstream

- The devices: virtio-net and the Arm generic timer, which QEMU `virt` has.
- `gpt` keeps one deadline, for its one client; upstream keeps one per
  channel.
- Upstream's `pass` asks `gpt` for the time by call (label 0), which needs a
  reply value (fic #625): not ported; `gpt` prints the time of each timeout.
- Upstream's `pass` arms the first timeout from its `init`; fic rejects a call
  from `init` (as the formalism's boot rule), so `gpt`'s `init` notifies
  `pass` once, and `pass` arms on that.
- `eth.c` builds the frame it returns in a static buffer: on the stack it
  overflows Microkit's 8 KiB default stack, beside the generated code's own
  copies.
