# Minimal queues, example 4: the copier that drops

The copier of sDDF's echo server as sDDF has it today: a frame that finds
no free client buffer is dropped, and its rx buffer goes straight home.
Like the copier of [`../example-in-place`](../example-in-place/) it holds
nothing between invocations. It differs in what it waits for: frames only.

```
wire --arrived--> virt --rx_active--> copy --cli_active--> client
wire <--again---- virt <--rx_free---- copy <--cli_free---- client
```

Two rx buffers and one client buffer go round for ever. `wire` stands for
the network card's interrupt: it tells `virt` that a burst of frames has
arrived, and `virt` puts a frame in each rx buffer that is home.

## The copier

```
@bind(microkit.notified)
proc Notified() {
    rx_active?f -> Have(f);
}

proc Have(f: uint8) {
        [cli_free.ready] cli_free?c -> copy_frame.f.c -> cli_active!c -> rx_free!f -> Notified()
     [] [!cli_free.ready] drop.f -> rx_free!f -> Notified();
}
```

The head is an ordinary unguarded receive. After it comes a *take*: a
receive off the head, on a ring whose `ready` stands in its own guard.
`cli_free.ready` says whether the ring holds a value, without taking it,
and off the head it only looks: it asks for no wake-up. Under
`[cli_free.ready]` the receive cannot wait, because only the copier empties
that ring. So the copier never sleeps on `cli_free`, and a free buffer that
arrives while it sleeps changes nothing until the next frame, whose arrival
wakes it.

sDDF's copier is the same in this: it asks to be woken for active buffers
from the virtualiser and for nothing else
([`network/components/copy.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c)).

Both guards of `Have` read the ring once, together: the generated C looks
at `cli_free` once on entering `Have` and decides both branches on that
look, so the two can never both be closed.

## The virtualiser

```
@bind(microkit.notified)
proc Notified() {
    [arrived.ready && rx_free.ready]
        arrived?t -> rx_free?b -> fill.b -> rx_active!b -> More(t);
}

proc More(t: uint8) {
        [rx_free.ready] rx_free?b -> fill.b -> rx_active!b -> again!t -> Notified()
     [] [!rx_free.ready] again!t -> Notified();
}
```

A join at the head, as in example 3: a burst and a buffer to put its first
frame in. Then a take: the burst's second frame, if a second buffer is
home. A buffer that comes home between bursts waits in `rx_free`.

Why a `wire` at all: a copier that drops holds nobody back. If `virt` sent
a new frame the moment a buffer came home, it and the copier, the two
highest priorities, would keep each other busy for ever, the client would
never run, and every frame would be dropped. That system does not deadlock
either, and fic would accept it: the rule below is about deadlock, not
about every PD getting its turn. As the lowest priority, `wire` runs only
when the other three are idle, so each burst arrives once the last is
dealt with.

## What fic says

Nothing: `fic --check` accepts the program with no warning, and `fire.toml`
does not set `allow_wf2_cycles`.

**The take.** A receive in `notified` waits only at the head. A take is
the receive fic accepts off it, because it does not wait: its ring's
`ready` is a conjunct of its guard. One test promises one value; a second
receive on the same ring needs its own test, as `More`'s has.

**Carried cycles.** `wire` and `virt` are a cycle of two rings, and so are
`virt` and the copier. Both are carried: each PD waits for its ring of the
cycle at its head and sends on the next before it is back there, and
`wire` and `virt` each send into their cycle whatever happens in `Init`.
The copier and the client are no cycle at all: the copier only takes from
`cli_free`, never waits for it, so it does not depend on the client.

The rules and the proof that an accepted system cannot deadlock are in the
book, under *Ring Tests and Carried Cycles*
([`book/src/checks/carried-cycles.md`](../../../book/src/checks/carried-cycles.md));
it is a proof on paper, not a mechanised one.

## What the model checker says

[`spec/queues.q`](spec/queues.q):

```
Q1  A[] not deadlock                                                  PASS
Q2  A[] not (!copy.awake && !pend_rx_active && q_rx_active.length > 0)  PASS
Q3  A[] not (!virt.awake && !pend_arrived && !pend_rx_free
             && q_arrived.length > 0 && q_rx_free.length > 0)         PASS
Q4  A[] not (!client.awake && !pend_cli_active
             && q_cli_active.length > 0)                              PASS
Q5  A[] not (!wire.awake && !pend_again && q_again.length > 0)        PASS
Q6  E<> (!copy.awake && !pend_cli_free && q_cli_free.length > 0)      PASS
Q7  E<> copy.copied                                                   PASS
Q8  E<> copy.dropped                                                  PASS
Q9  E<> client.got                                                    PASS
Q10 E<> virt.refilled                                                 PASS
Q11 E<> wire.burst                                                    PASS
```

Nothing ever stops (Q1). No wake-up is lost: no PD sleeps, with no signal
pending, while it could run; in particular the copier never sleeps with a
frame queued (Q2 to Q5). A free buffer can sit in `cli_free` while the
copier sleeps, and nothing is lost by it (Q6). The copier copies, and it
drops (Q7, Q8). Buffers and bursts go round (Q9 to Q11).

The model takes every interleaving of the four PDs; it does not know their
priorities. The run below depends on them, the queries do not.

## Run

```
demo/minimal-queues-example/example-drop/run.sh
```

It builds `fic` and `fire` with cargo, so run it outside `nix develop`. It
prints the copier and what `fic --check` says, and, with `VERIFYTA` set to
UPPAAL's `verifyta`, the results of the queries above.

`fire run demo/minimal-queues-example/example-drop/`, in the dev shell,
prints without end:

```
virt: a frame in rx buffer 0
virt: a frame in rx buffer 1
copy: rx buffer 0 dropped: no client buffer
copy: rx buffer 1 dropped: no client buffer
virt: a frame in rx buffer 0
virt: a frame in rx buffer 1
copy: rx buffer 0 into client buffer 0
copy: rx buffer 1 dropped: no client buffer
client: a frame in client buffer 0
virt: a frame in rx buffer 0
virt: a frame in rx buffer 1
copy: rx buffer 0 into client buffer 0
copy: rx buffer 1 dropped: no client buffer
client: a frame in client buffer 0
...
```

The first two frames are dropped because the client, the lower priority,
has not yet handed over its buffer. After that the client has one buffer
and frames come two at a time: one is copied and one is dropped, and both
rx buffers are home before the next burst.
