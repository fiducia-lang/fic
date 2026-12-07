# Demo: the copier, with its queues in shared memory

The receive path of sDDF's echo server, cut down: a virtualiser, a copier and
one client, with an active queue and a free queue between each pair of
neighbours.

```
virt --- rx_active (2 slots) --> copy --- cli_active (1 slot) --> client
virt <-- rx_free   (2 slots) --- copy <-- cli_free   (1 slot) --- client
```

The queues are where sDDF has them: in shared memory, worked by C
(`include/ring.h`). The Fiducia channels carry no data. `rx_sig` and `cli_sig`
only wake a neighbour, so every receive is an unguarded signal at the head of
`notified`, and `fic` raises no warning about receives. What the copier does
with a frame is still written in Fiducia.

A fourth PD, `wire`, stands in for the network card's interrupt: it tells
`virt` that frames have arrived. As the lowest priority it runs only when the
other three are idle, so frames arrive two at a time, each pair once the last
is dealt with.

## The copier

```
@bind(microkit.notified)
proc Notified() {
        rx_sig? -> Skip
    []  cli_sig? -> Skip;
    Drain();
    WakeClient();
    WakeVirt();
    Notified();
}

proc Drain() {
    look -> Skip;
        [has_frame && has_buf] take_both -> copy_frame -> Drain()
    []  [has_frame && !has_buf && WAIT == 0] drop -> Drain()
    default Skip;
}
```

Woken by either neighbour, it looks at `rx_active` and `cli_free` without
taking from either (`ring_ready`). With a frame and a free client buffer it
takes both, copies, passes the client buffer on and sends the rx buffer home.
With a frame and no buffer it does what `WAIT` in `copier.fis` says:

| `WAIT` | A frame that finds no free client buffer | As in |
|---|---|---|
| `0` (default) | is dropped, and its rx buffer goes straight home | sDDF's copier since July 2025 |
| `1` | stays in `rx_active`, its rx buffer with it, until a buffer comes back | sDDF's copier before that |

It then wakes each neighbour whose queue it added to, once. It holds nothing
between one wake-up and the next: a frame it did not copy is still in its
queue, or has been dropped.

## Run

```
fire run demo/copier/
```

prints, with `WAIT = 0`:

```
virt: frame 1 in rx buffer 0
virt: frame 2 in rx buffer 1
copy: frame 1: rx buffer 0 into client buffer 0
copy: frame 2 dropped: rx buffer 1 goes home
client: frame 1 in client buffer 0
virt: frame 3 in rx buffer 0
virt: frame 4 in rx buffer 1
copy: frame 3: rx buffer 0 into client buffer 0
copy: frame 4 dropped: rx buffer 1 goes home
client: frame 3 in client buffer 0
virt: frame 5 in rx buffer 0
virt: frame 6 in rx buffer 1
copy: frame 5: rx buffer 0 into client buffer 0
copy: frame 6 dropped: rx buffer 1 goes home
virt: rx buffer 0 is home
virt: rx buffer 1 is home
client: frame 5 in client buffer 0
```

The client has one buffer, and as the lowest of the three it has not run when
the copier reaches the second frame of a pair: that frame is dropped. Three
frames of six arrive, and both rx buffers are home after every pair.

With `const WAIT: uint8 = 1;` it prints:

```
virt: frame 1 in rx buffer 0
virt: frame 2 in rx buffer 1
copy: frame 1: rx buffer 0 into client buffer 0
client: frame 1 in client buffer 0
copy: frame 2: rx buffer 1 into client buffer 0
client: frame 2 in client buffer 0
virt: frame 3 in rx buffer 0
virt: frame 4 in rx buffer 1
copy: frame 3: rx buffer 0 into client buffer 0
client: frame 3 in client buffer 0
copy: frame 4: rx buffer 1 into client buffer 0
client: frame 4 in client buffer 0
virt: frame 5 in rx buffer 0
virt: frame 6 in rx buffer 1
copy: frame 5: rx buffer 0 into client buffer 0
virt: rx buffer 0 is home
client: frame 5 in client buffer 0
copy: frame 6: rx buffer 1 into client buffer 0
virt: rx buffer 1 is home
client: frame 6 in client buffer 0
```

The second frame of a pair waits in `rx_active` until the client gives its
buffer back and wakes the copier. All six arrive, and rx buffer 1 is away
from `virt` for as long as the client takes.

## Files

| File | Role |
|---|---|
| `copier.fis` | System: the four PDs, the four queue regions, the three signal channels, `const WAIT` |
| `copy.fi` | The copier |
| `virt.fi` | Puts a frame in each rx buffer it has when the wire says frames have arrived |
| `client.fi` | Hands over its one buffer at boot; uses each frame and gives the buffer back |
| `wire.fi` | The network card's interrupt |
| `include/ring.h`, `src/ring.c` | The queue: a single-producer single-consumer ring, three calls, assumed |
| `spec/copier.q` | The queries `verifyta` checks |

## What is checked, and what is not

`fire verify demo/copier/` checks twelve queries, and they pass with `WAIT`
at `0` and at `1`:

- no PD is ever stuck half way: when none can run, all four wait at their
  heads with no signal pending;
- a PD that waits has woken every neighbour it put something out for;
- the copier takes a frame and a client buffer only after it has seen both;
- it ends a pass only when it saw no frame or, with `WAIT = 1`, a frame and
  no buffer; it can leave a frame queued only with `WAIT = 1`, and drop one
  only with `WAIT = 0`;
- `virt` never sends more than `FRAMES`.

The model does not hold the queues. `ring_ready` carries the contract
`\result == 0 || \result == 1`, which the model reads as a free choice: a
ring may or may not hold a value, whatever was put on it. The queries
therefore hold for every answer the rings could give, and say nothing about
the frames themselves: that a frame put on a queue comes off it, that none is
copied twice, that a buffer is in one place at a time. Of those there are
only the two runs above.

## Can a frame wait while every PD sleeps?

With `WAIT = 0`, no. The argument has three steps, two of them checked:

1. `virt` wakes the copier in every wake-up in which it put a frame on
   `rx_active` (checked: the queries on what a waiting PD has done).
2. Microkit keeps a notification pending until `notified` runs for it, so a
   signal sent while the copier is running is not lost: the copier runs
   again.
3. The copier ends a pass only after a look that saw no frame, or with
   `WAIT = 1` a frame and no buffer (checked), and the look is right about
   the ring (assumed, with the ring calls).

A frame is on the queue before `virt` signals for it, so the pass that signal
starts sees it, and with `WAIT = 0` that pass copies it or drops it. The
copier needs no wake-up from the client for this. A free buffer that arrives
while it sleeps changes nothing until the next frame, and that frame's
arrival wakes it. sDDF's copier is the same: it asks to be woken for active
buffers from the virtualiser and for nothing else
([`copy.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c)).

With `WAIT = 1` a frame can wait while every PD sleeps, but only while the
client holds the one buffer; the client's signal, when it gives the buffer
back, is what restarts that frame. That is why `client` signals the copier.

The model checks steps 1 and 3 and cannot check the conclusion, since it
does not hold the queues.

Three more limits:

- The ring calls are assumed, not proved (`fire.toml`'s `assume`): they reach
  shared memory through a raw address, which WP does not model. `fire verify`
  lists them as `ASSUMED`.
- The signalling is simpler than sDDF's. A PD wakes a neighbour once for each
  wake-up in which it added to that neighbour's queue. sDDF's flag, by which
  a PD says whether it wants to be woken, is not here.
- The model takes every interleaving of the four PDs; it does not know their
  priorities. The traces above depend on them, the queries do not.
