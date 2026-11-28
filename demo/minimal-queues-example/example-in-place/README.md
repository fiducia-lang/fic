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

The system is that of example 1,
[`../example-internal-buffer`](../example-internal-buffer/): two rx
buffers, one client buffer, six frames. Only [`copy.fi`](copy.fi) differs.

## The copier

```
@bind(microkit.notified)
proc Notified() {
    [rx_active.ready && cli_free.ready]
        rx_active?f -> cli_free?c -> copy_frame.f.c -> cli_active!c -> rx_free!f -> Notified();
}
```

`c.ready` is new on this branch. It says whether `c`'s ring holds a value,
without taking it, and only the ring's receiver may read it. While either
ring is empty no branch is enabled, so the copier goes back to sleep and
leaves what has arrived in its queue. Once both hold a value it takes one
of each, and both receives succeed at once. Its one variable, `copied`,
counts copies for the printout and holds no buffer.

sDDF's copier
([`network/components/copy.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c))
drops a frame when its client has no free buffer, which is Gernot's case
of a receive path whose consumer may never catch up. This copier waits
instead, which is his transmit-path case: here it is safe, because the
client always gives its buffer back.

## What fic says

```
warning: process `Notified` bound to `microkit.notified` is not receive-headed:
each path at its head must begin with an unguarded receive (`c?x`) or IRQ
await (`irq?N`) ...
warning: process `Notified`: a receive (`cli_free?…`) outside the head of the
notified body ...
```

Both warnings come from fic's rule on receives, which this copier breaks
on purpose. The rule makes a sleeping PD's input queues empty, and this
copier sleeps with a frame in `rx_active`, or a free buffer in `cli_free`,
whenever the other one is missing. WF2 flags its channel cycles too, as
it does for examples 1 and 2, so `fire.toml` sets `allow_wf2_cycles`.

## What the model checker says

[`spec/queues.q`](spec/queues.q):

```
Q1  A[] (deadlock imply (client.got == FRAMES && virt.home == RX_BUFS))  PASS
Q2  A<> (client.got == FRAMES && virt.home == RX_BUFS)   PASS
Q3  A[] not (!copy.awake && q_rx_active.length > 0 && !pend_rx_active)  FAIL
Q4  A[] not (!copy.awake && q_cli_free.length > 0 && !pend_cli_free)  FAIL
Q5  A[] not (!copy.awake && !pend_rx_active && !pend_cli_free
             && q_rx_active.length > 0 && q_cli_free.length > 0)  PASS
```

Every run ends with every frame delivered (Q1, Q2). Q3 and Q4 fail by
design: they are the states fic's rule keeps out, and waiting in place
means being in them. Q5 is what holds instead: the copier never sleeps,
with no signal pending, while it could copy. Whatever waits in one queue
is waiting for the other.

This depends on one detail. When `c.ready` finds the ring empty, it asks
the sender for a notification, just as an empty receive does and as sDDF's
`net_request_signal` does. Without that request, the copier can sleep with
a frame queued and never be woken: with the request removed from the model,
Q1, Q2 and Q5 all fail.

## What fic would need

This branch adds the ring test. The rule on receives, which this copier
breaks, is unchanged. To accept this copier, fic would need a weaker rule:
a PD may sleep with a value queued as long as it is waiting for another
queue (Q5), together with a condition on the whole system that the queue
it waits for is eventually refilled, which is where Gernot's conveyor belt
comes in. Designing that rule, and proving deadlock freedom from it, is
the open question.

## Run

```
demo/minimal-queues-example/example-in-place/run.sh
```

It builds `fic` and `fire` with cargo, so run it outside `nix develop`. It
prints the copier and what `fic --check` says, and, with `VERIFYTA` set to
UPPAAL's `verifyta`, the results of the queries above.
`fire run demo/minimal-queues-example/example-in-place/`, in the dev shell,
prints all six frames reaching the client and both rx buffers coming home.
