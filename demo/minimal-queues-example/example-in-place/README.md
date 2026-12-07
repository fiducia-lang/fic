# Minimal queues, example 3: the copier that waits in place

The copier of sDDF's echo server, written as Courtney Darville proposed:
it holds nothing between invocations. A frame stays in its queue until
there is room for it, and only then does the copier take the frame and a
free buffer together. This is the shape Gernot Heiser describes for
LionsOS's I/O components. A component that moves a buffer from queue C to
queue P can make progress only when C is not empty and P has room, and
outside that critical section it holds nothing, so it can be restarted at
any time.

```
virt --rx_active--> copy --cli_active--> client
virt <--rx_free---- copy <--cli_free---- client
```

Two rx buffers and one client buffer go round for ever: `virt` puts a frame
in each rx buffer that comes home, and the client gives its buffer back
after each frame.

## The copier

```
@bind(microkit.notified)
proc Notified() {
    [rx_active.ready && cli_free.ready]
        rx_active?f -> cli_free?c -> copy_frame.f.c -> cli_active!c -> rx_free!f -> Notified();
}
```

`c.ready` says whether `c`'s ring holds a value, without taking it; only
the ring's receiver may read it. This head is a *join*: its guard is the
`ready` of exactly the rings the branch then takes from, one after another.
While either ring is empty the branch is closed, and the copier sleeps at
its head with what has arrived still in its queue. Once both hold a value
it takes one of each. Neither receive can wait, because only the copier
empties these rings: a value it has seen stays until it takes it.

Before it sleeps the copier asks to be woken, on the first of the two rings
it finds empty, as sDDF's `net_request_signal` does. That is enough: when
that ring fills it is woken, tests again, and asks on the other if that one
is the empty one now.

sDDF's copier
([`network/components/copy.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c))
drops a frame when its client has no free buffer, which is Gernot's case
of a receive path whose consumer may never catch up; that copier is
[`../example-drop`](../example-drop/). This one waits instead, which is his
transmit-path case: here it is safe, because the client always gives its
buffer back.

## What fic says

Nothing: `fic --check` accepts the program with no warning, and `fire.toml`
does not set `allow_wf2_cycles`. Two rules do the work.

**The join.** A receive in `notified` is at the head, where the kernel's
invocation starts, and unguarded. A join is the one guarded receive fic
accepts there: the guard is nothing but `ready`s joined by `&&`, it names
exactly the rings the branch takes from next, each once, and no ring is in
two branches of the head. The receives after the first are *takes*: steps,
not waits. So the copier still waits only at its head.

**Carried cycles.** Each active queue and its free queue are a cycle in the
channel dependency graph, which WF2 used to refuse outright. fic now
accepts a cycle of rings when it is *carried*:

1. every channel on it is a ring;
2. every PD on it waits for its ring of the cycle at its head, and sends on
   its next ring of the cycle before it is back at its head, on every path;
3. some PD on it sends into the cycle on every path of its `init`, and no
   PD on it receives from the cycle in `init`.

Here `virt` and the client each start their cycle by sending their first
buffer whatever happens (`Init`), and all three PDs pass on what they
receive. So there is always a buffer on each cycle, in a ring or in a PD
that is running, and the system cannot come to rest. The argument is in the
book, under *Ring Tests and Carried Cycles*
([`book/src/checks/carried-cycles.md`](../../../book/src/checks/carried-cycles.md));
it is a proof on paper, not a mechanised one.

A program that breaks either rule is still warned about. Two variants,
each checked once:

| Variant | fic | Model |
|---|---|---|
| `virt` stops after six frames and keeps the buffers that come home | ``WF2 violation … this one is not: `virt` does not pass on: after `rx_free?` it can be back at its head without `rx_active!` `` | `A[] not deadlock` fails: the run ends |
| the copier takes twice from `cli_free` after one test (`… -> cli_free?c -> cli_free?d -> …`) | ``a receive (`cli_free?…`) outside the head of the notified body`` | `A[] not deadlock` fails, with the copier asleep off its head |

## What the model checker says

[`spec/queues.q`](spec/queues.q) checks on the model what the rules promise,
and that the copier does wait in place:

```
Q1  A[] not deadlock                                                  PASS
Q2  A[] not (!copy.awake && !pend_rx_active && !pend_cli_free
             && q_rx_active.length > 0 && q_cli_free.length > 0)      PASS
Q3  A[] not (!virt.awake && !pend_rx_free && q_rx_free.length > 0)    PASS
Q4  A[] not (!client.awake && !pend_cli_active
             && q_cli_active.length > 0)                              PASS
Q5  A[] (copy.L2 imply q_cli_free.length > 0)                         PASS
Q6  E<> (!copy.awake && !pend_rx_active && q_rx_active.length > 0)    PASS
Q7  E<> (!copy.awake && !pend_cli_free && q_cli_free.length > 0)      PASS
Q8  E<> copy.copied                                                   PASS
Q9  E<> client.got                                                    PASS
Q10 E<> virt.refilled                                                 PASS
```

Nothing ever stops (Q1). No wake-up is lost: no PD sleeps, with no signal
pending, while it could run (Q2 to Q4). The join's second receive never
waits (Q5). The copier does wait in place: a frame sits in `rx_active`
while it sleeps for a free buffer (Q6), and a free buffer sits in
`cli_free` while it sleeps for a frame (Q7). Buffers go round (Q8 to Q10).

Q1 and Q2 depend on the request for a wake-up: with it taken out of the
model's park, both fail.

## Run

```
demo/minimal-queues-example/example-in-place/run.sh
```

It builds `fic` and `fire` with cargo, so run it outside `nix develop`. It
prints the copier and what `fic --check` says, and, with `VERIFYTA` set to
UPPAAL's `verifyta`, the results of the queries above.

`fire run demo/minimal-queues-example/example-in-place/`, in the dev shell,
prints without end, every frame copied:

```
virt: a frame in rx buffer 0
virt: a frame in rx buffer 1
copy: rx buffer 0 into client buffer 0
virt: a frame in rx buffer 0
client: a frame in client buffer 0
copy: rx buffer 1 into client buffer 0
virt: a frame in rx buffer 1
client: a frame in client buffer 0
copy: rx buffer 0 into client buffer 0
...
```

The second frame waits in `rx_active` each time, until the client has
given its one buffer back.
