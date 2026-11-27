# Minimal queues, example 2: the copier that fails fic's checks

The smallest piece of sDDF's echo server in which what a component does
with one queue depends on another: the copier. It needs a frame from the
virtualiser and a free buffer from its client before it can do anything
with either. Here the copier is written so that `fic` warns. Example 1,
[`../example-internal-buffer`](../example-internal-buffer/), is the same
system with a copier that passes. Side by side, the two show what `fic`'s
rule on receives rules out, and what it buys.

```
virt --rx_active--> copy --cli_active--> client
virt <--rx_free---- copy <--cli_free---- client
```

There are two pools: two rx buffers, which travel between `virt` and
`copy`, and one client buffer, which travels between `copy` and `client`. A
buffer is its number and there is no frame data: what a queue carries is the
descriptor, as sDDF passes a buffer by reference.

## The copier

The copier takes a frame, then waits for a free buffer, which is how CSP
would write the conjunction. From [`copy.fi`](copy.fi):

```
proc Notified() {
    rx_active?f -> hold.f -> Fill();
}

proc Fill() {
    cli_free?c -> copy_frame.c -> cli_active!cli -> rx_free!rx -> Notified();
}
```

sDDF's copier
([`network/components/copy.c`](https://github.com/au-ts/sddf/blob/ff1e68992f0097a874f33c1d79780f1a66110dff/network/components/copy.c))
tests the free queue at that point instead, and drops the frame when it is
empty. `fic` has no test of a queue, so a receive in the middle of the
handler is the nearest it can say.

In example 1 the copier takes either one at its head and holds it in its
own variables, a small internal buffer. Whether it can copy is then a guard
on those variables:

```
proc Notified() {
        rx_active?f -> Hold(f)
     [] cli_free?c -> keep.c -> Pair();
}

proc Pair() {
        [frames > 0 && spares > 0] copy_frame -> cli_active!cli -> rx_free!rx -> Pair()
     [] [frames == 0 || spares == 0] Notified();
}
```

## Run

```
demo/minimal-queues-example/example-copier-fails-checks/run.sh
```

It builds `fic` and `fire` with cargo, so run it outside `nix develop`. It
then checks this copier, and example 1's when it is beside it. With
`VERIFYTA` set to UPPAAL's `verifyta`, it also model-checks them. For this
copier, `fic` says

```
warning: process `Fill`: a receive (`cli_free?…`) outside the head of the notified body:
a message is taken only where the kernel's invocation starts — receive there, and decide
by guards after; a program that breaks this rule is outside the deadlock freedom fic
guarantees
```

and for example 1 it says nothing. WF2, the other check, flags both alike,
since each active queue and its free queue form a channel cycle. So both
set `allow_wf2_cycles` in `fire.toml` and leave deadlock freedom to the
model checker, and the rule on receives is the check that tells them apart.

## Why the rule is there

A send puts the value in a ring and signals the receiver. The signal is
used up once the receiver's handler runs, so a value that the handler leaves
in the ring is taken only if some later signal arrives. CSP has no such
gap: there an event that is not accepted simply does not happen, and its
sender waits.

This copier leaves values in rings both ways. While it waits in `Fill` for a
free buffer, the next frame sits in `rx_active`. While it waits at its head
for a frame, the free buffer sits in `cli_free`. In each case it goes on
only because another PD happens to send again. That holds in this small
system, and the model checker confirms it, but showing it needs the other
PDs as well as the copier. [`spec/queues.q`](spec/queues.q):

```
Q1  A[] (deadlock imply (client.got == FRAMES && virt.home == RX_BUFS))  PASS
Q2  A<> (client.got == FRAMES && virt.home == RX_BUFS)   PASS
Q3  A[] not (!copy.awake && q_rx_active.length > 0 && !pend_rx_active)  FAIL
Q4  A[] not (!copy.awake && q_cli_free.length > 0 && !pend_cli_free)  FAIL
```

Q3 and Q4 fail by design: each finds the copier asleep with a value queued
and no signal pending. The same two queries hold for example 1's copier
(its Q6 and Q7), which never sleeps with a value queued.

`fire run demo/minimal-queues-example/example-copier-fails-checks/`, in the
dev shell, prints exactly what example 1 prints. This copier works here, and
the warning does not say otherwise. It says that `fic` cannot vouch for it
on its own.
