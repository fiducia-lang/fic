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

Measured as in the fic-v2 paper's evaluation table, on an Apple M4 Pro
(48 GB), fic 2.80.0, Frama-C 33.0 (WP, Z3 4.16.0), UPPAAL 5.0.0.

One row per ring cap in the model, as the paper's table would list them.
The case study is the same in every row: 4 PDs; 4 buffered one-way channels,
1 synchronous, 1 signalling; 3 IRQs. Only the model checking differs.

| Model ring cap | SLOC | Goals proved | Proof time | States explored | Model-checking time | Peak memory |
|---|---|---|---|---|---|---|
| 1 | 129 + 422 | 66 | 2.9 s | 50,032,709 | 283 s | 4.2 GB |
| 2 | 129 + 422 | 66 | 2.9 s | 215,342,487 | 1,358 s | 17.5 GB |
| 3 (as emitted) | 129 + 422 | 66 | 2.9 s | not finished: stopped at 4 h 14 min, 80,189,202 waiting | 13,032 s, stopped | 51.1 GB |

- **SLOC**: 129 CoreFi (`ethernet.fis`, the four `.fi`) + 422 C: `eth.c`,
  `timer.c` and their headers (117, proved) and the assumed driver code,
  `virtio_net` and `generic_timer` with their headers (305).
- **Goals proved**: 66/66, with `-wp-rte`, over 8 contracted functions; 13
  functions assumed; fic's 6 memory routines proved by fic. The contracts do not depend
  on the cap.
- **Proof time**: median of five runs (Frama-C on the four C files as
  `fire verify` runs it, WP cache off).
- **States explored, model-checking time, peak memory**: deadlock freedom,
  the only query checked. At caps 1 and 2 it holds, so the count is the whole
  state space. CPU time, one run each: at these sizes, five runs were not
  repeated. The cap-3 run was stopped unfinished (below), so it has no
  verdict and no explored count, only what was still waiting.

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
| 3 (as emitted) | not finished, see below | not reported | 13,032 s, stopped | 51.1 GB |

Caps 1 and 2 are for scale only: the cap a project gets is fic's 3, and the
case study is verified when cap 3 is.

### Status of the cap-3 run (2026-11-12)

Not finished on the machine above. It ran deadlock freedom only, from 13:09
to 17:23 AEDT (15,212 s wall clock), and was stopped once it was thrashing.

- **Memory**: within an hour it had outgrown the 48 GB of RAM and spilled
  into compressed memory and swap. At the end it held about 25 GB compressed
  and 18 GB in swap, a peak footprint of 51.1 GB.
- **Throughput**: about 175,000 states/s at first, about 30,000 at 1 h 40 min,
  and 2,600–7,000 at the end, with verifyta getting a fifth of a core.
- **CPU time**: 13,032 s, of which 8,519 s was system time, mostly paging.
- **Progress**: 80,189,202 states were still waiting to be explored when it
  was stopped. verifyta reports states explored only when a check finishes,
  so this run has no explored count.

From cap 1 to cap 2 the states grew 4.3×. At that rate cap 3 explores
roughly 900 million states and needs roughly 75 GB, an extrapolation, not a
measurement. At the rate it reached, that is days. Cap 3 is left to a
collaborator's larger machine, with the settings below.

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
- **No time limit.** Memory is what limits it: give it as much RAM as
  possible, and enough free disk for swap. Run it with nothing else heavy,
  and record states explored, CPU time and peak memory (`/usr/bin/time -l` on
  macOS, `/usr/bin/time -v` on Linux) whatever the outcome; a run that stops
  short is also a result: how far it got.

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
