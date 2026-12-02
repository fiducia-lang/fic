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

## Verification results

Measured as in the evaluation table of *Fiducia: The Program Is the Model*, with fic 2.80.0. The
contracts: Frama-C 33.0 (WP, Z3 4.16.0) on an Apple M4 Pro (48 GB). The model
checking: verifyta on a 64-core workstation with 1007 GiB of RAM
([below](#the-machine)).

One row per ring cap in the model, as the paper's table would list them.
The case study is the same in every row: 4 PDs; 4 buffered one-way channels,
1 synchronous, 1 signalling; 3 IRQs. Only the model checking differs.

| Model ring cap | SLOC | Goals proved | Proof time | States explored | Model-checking time | Peak memory |
|---|---|---|---|---|---|---|
| 1 | 129 + 422 | 66 | 2.9 s | 50,032,709 | 321 s | 4.6 GiB |
| 2 | 129 + 422 | 66 | 2.9 s | 215,342,487 | 1,461 s | 19.6 GiB |
| 3 (as emitted) | 129 + 422 | 66 | 2.9 s | 4,106,491,705 | 29,537 s | 351 GiB |

- **SLOC**: 129 CoreFi (`ethernet.fis`, the four `.fi`) + 422 C: `eth.c`,
  `timer.c` and their headers (117, proved) and the assumed driver code,
  `virtio_net` and `generic_timer` with their headers (305).
- **Goals proved**: 66/66, with `-wp-rte`, over 8 contracted functions; 13
  functions assumed; fic's 6 memory routines proved by fic. The contracts do not depend
  on the cap.
- **Proof time**: median of five runs (Frama-C on the four C files as
  `fire verify` runs it, WP cache off).
- **States explored, model-checking time, peak memory**: deadlock freedom,
  the only query checked. The check ran to the end at every cap, so the
  count is the whole state space. CPU time and peak resident memory, one
  run each.

SLOC counts code lines (`scc` for the C, non-blank non-comment lines for the
CoreFi): all the foreign code the case study runs, drivers included, with
comments, contracts and the code fic generates left out, as the paper's
table counts every case study. `timer.c` is `demo/timer`'s with `timer_stop` added.

Where the proofs sit in `eth.c`: its two contracts, in `eth.h`, are the ones
the model uses, `eth_poll`'s choice and the origin `eth_frame` sets. Memory
safety at the device boundary is proved through the assumed driver's
preconditions, which WP proves at each call: `eth_send_frame_value` reads
only inside the frame's buffer whatever length the sender wrote, and
`eth_frame`'s copy stays in bounds whatever length the device reported. What
is transmitted rests on the assumed driver, whose contracts do not model the
device.

## Verification status: deadlock freedom only

`spec/ethernet.q` holds one query, `A[] not deadlock`. The others (a frame
crosses each way, no lost wake-up on each ring, no reflection, the timeout
call) are in `unchecked.q`, outside `spec/`, because the state space is too
large to check them.

fic's model caps each ring at 3 values (`xta_backend::queue::MODEL_CAPACITY`;
these rings hold about a thousand frames). Deadlock freedom at that cap, and
on copies of the emitted model with only the cap lowered (each queue's
initialiser `{ 0, false, 3 }`), with verifyta's default options:

| Model ring cap | Result | States explored | Wall time | CPU time | Peak resident memory |
|---|---|---|---|---|---|
| 1 | satisfied | 50,032,709 | 337 s | 321 s | 4.6 GiB |
| 2 | satisfied | 215,342,487 | 1,544 s | 1,461 s | 19.6 GiB |
| 3 (as emitted) | satisfied | 4,106,491,705 | 8 h 51 min | 8 h 12 min (29,537 s) | 351 GiB (376 GB) |

Caps 1 and 2 are for scale only: the cap a project gets is fic's 3. The
states grow 4.3× from cap 1 to cap 2 and 19× from cap 2 to cap 3.

### The machine

| Item | Spec |
|---|---|
| Board | Gigabyte W771-Z00 (workstation, ASPEED BMC graphics only, no GPU) |
| CPU | AMD Ryzen Threadripper PRO 3995WX, 64 cores / 128 threads, 1 socket, up to 4.31 GHz |
| Caches | L1d 2 MiB, L2 32 MiB, L3 256 MiB (16 × 16 MiB) |
| NUMA | 2 nodes, 516 GB each |
| RAM | 1,056,644,380 kB = 1007 GiB usable, swap 0, transparent hugepages "always" |
| OS | Debian forky/sid, kernel 7.2.11+deb14-amd64, gcc 16.2.0 |
| Root disk | Samsung PM9A3 1.9 TB NVMe, 1.6 TB free |
| Scratch | two Dell PM1725 3.2 TB NVMe in md RAID, LVM thin pool, `/scratch` 1 TB xfs local |
| Other storage | 1.7 TB MegaRAID 9364-8i volume; `/tmp` is tmpfs in RAM |
| Home | NFS v4, 5.8 TB share, 3.7 TB free |

On an Apple M4 Pro with 48 GB, caps 1 and 2 give the same counts (283 s and
4.2 GB; 1,358 s and 17.5 GB), and cap 3 does not finish: stopped at 4 h 14 min,
thrashing, at 51.1 GB.

### Running the cap-3 check

`model/ethernet.xta` is the model exactly as `fire build --target=xta
demo/ethernet/` emits it (ring cap 3), so it can be checked without building
the demo or installing fic:

```
verifyta -u demo/ethernet/model/ethernet.xta demo/ethernet/spec/ethernet.q
```

or, from a fic checkout with the toolchain, `fire build --target=xta
demo/ethernet/ && fire verify demo/ethernet/`, which emits the same model and
runs the same query, after proving the contracts.

The settings, and why:

- **UPPAAL 5.0.0** (`verifyta`, academic licence), the version used for every
  number above.
- **`-u`**: prints the summary, including *states explored*, the number we
  compare across caps.
- **Default options otherwise**, in particular the default space
  optimisation `-S 1` (conservative) and breadth-first search. Under `-S 1`
  states stored and explored nearly agree (cap 2: 215,342,420 and
  215,342,487), so explored is the state space. `-S 2` (aggressive) saves
  memory by storing fewer states and re-exploring others, so its counts are
  not the state space and do not compare with the table.
- **One query, `A[] not deadlock`**: the others would each explore the space
  again; they wait in `unchecked.q`.
- **No time limit.** Memory is what limits it: cap 3 needs 351 GiB. Record
  states explored, CPU time and peak memory (`/usr/bin/time -l` on macOS,
  `/usr/bin/time -v` on Linux).

What the model contains (fire's emission, unchanged): each ring is a queue of
at most 3 frames, a frame being its length and the network it came in on (its
bytes stay in the C); the environment raises each of the three IRQs for ever,
masked until its PD acks it; `eth_poll`'s contract makes every poll a choice
of frame or none, so a driver may drain any number of frames per interrupt.
Those choices are what multiply the states.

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
