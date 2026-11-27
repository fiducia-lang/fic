# Minimal queues, example 1: the copier with an internal buffer

The smallest piece of sDDF's echo server in which what a component does
with one queue depends on another: the copier. It needs a frame from the
virtualiser and a free buffer from its client before it can do anything
with either. This demo is that copier, with a PD on each side of it, written
so that `fic` reports nothing and `fire verify` proves it never gets stuck.
It keeps what it takes in its own variables, a small internal buffer.

Example 2,
[`../example-copier-fails-checks`](../example-copier-fails-checks/), is
the copier written the other way, so that `fic` warns.

```
virt --rx_active--> copy --cli_active--> client
virt <--rx_free---- copy <--cli_free---- client
```

There are two pools: two rx buffers, which travel between `virt` and
`copy`, and one client buffer, which travels between `copy` and `client`. A
buffer is its number and there is no frame data: what a queue carries is the
descriptor, as sDDF passes a buffer by reference.

## The problem

sDDF's copier (`network/components/copy.c`, read line by line in
[`code_reading_copy.md`](../../echo-server/code_comprehension/code_reading_copy.md))
reads the client's free queue while it handles a frame. In outline:

```c
while (!net_queue_empty_active(&rx_queue_virt)) {
    if (!net_queue_empty_free(&rx_queue_cli)) {
        net_dequeue_free(&rx_queue_cli, &cli_buffer);
        net_dequeue_active(&rx_queue_virt, &virt_buffer);
        /* copy, then */
        net_enqueue_active(&rx_queue_cli, cli_buffer);
        net_enqueue_free(&rx_queue_virt, virt_buffer);
    } else {
        /* no free client buffer: the frame is dropped */
        net_dequeue_active(&rx_queue_virt, &virt_buffer);
        net_enqueue_free(&rx_queue_virt, virt_buffer);
    }
}
```

What it does with one queue depends on the state of the other: a free
buffer is taken only when a frame needs it, and the frame is copied or
dropped by a test of the free queue.

`fic` proves deadlock freedom of programs in which every receive is at the
head of `notified` and carries no guard: a PD that is notified takes what
is there. `fic` has no test of a queue, so the nearest it can say to sDDF's
copier takes a frame and then waits for a free buffer inside the handler,

```
proc Notified() {
    rx_active?f -> hold.f -> Fill();
}

proc Fill() {
    cli_free?c -> copy_frame.c -> cli_active!cli -> rx_free!rx -> Notified();
}
```

That copier builds and runs, and `fic` says what it costs:

```
warning: process `Fill`: a receive (`cli_free?…`) outside the head of the notified body:
a message is taken only where the kernel's invocation starts — receive there, and decide
by guards after; a program that breaks this rule is outside the deadlock freedom fic
guarantees
```

That is example 2, in
[`../example-copier-fails-checks`](../example-copier-fails-checks/).

## How it is done here

The copier takes whatever arrives, from either queue, and holds it in its
own variables. sDDF's test of the free queue becomes a test of the copier's
own count. No guard looks at a queue, so nothing has to wake the copier when
a queue changes: the buffer it was waiting for arrives as a message, and
that wakes it. From [`copy.fi`](copy.fi):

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

A frame that finds no free buffer is kept until one comes back, where sDDF
drops it: the harder of the two, since nothing may be lost. This needs no
unbounded store, and no check before a dequeue, because buffers are
conserved:

- The copier never holds more than `RX_BUFS` frames or `CLI_BUFS` free
  buffers: that is all there are.
- Each ring has a slot for every buffer of the pool that travels on it
  (`via q_rx_free<uint8, RX_BUFS>`). So when the copier returns an rx buffer
  or passes a client buffer on, the ring has room, whatever the other PDs
  have or have not done yet.

A copier that drops as sDDF's does is this one without the store for
frames: with no free buffer held, it sends the rx buffer straight back.

## Run

```
fire run demo/minimal-queues-example/example-internal-buffer/
```

prints (after each PD's `init`)

```
virt: frame 1 in rx buffer 0
virt: frame 2 in rx buffer 1
copy: rx buffer 0 into client buffer 0
virt: frame 3 in rx buffer 0
client: frame 1 in client buffer 0
copy: rx buffer 1 into client buffer 0
virt: frame 4 in rx buffer 1
client: frame 2 in client buffer 0
copy: rx buffer 0 into client buffer 0
virt: frame 5 in rx buffer 0
client: frame 3 in client buffer 0
copy: rx buffer 1 into client buffer 0
virt: frame 6 in rx buffer 1
client: frame 4 in client buffer 0
copy: rx buffer 0 into client buffer 0
virt: rx buffer 0 is home
client: frame 5 in client buffer 0
copy: rx buffer 1 into client buffer 0
virt: rx buffer 1 is home
client: frame 6 in client buffer 0
```

`virt` sends `FRAMES` frames, six, and then keeps the rx buffers that come
back. Two frames are in flight and there is one client buffer, so the second
frame always waits in the copier for the client to give its buffer back.

## Verify

```
fire build --target=xta demo/minimal-queues-example/example-internal-buffer/
fire verify demo/minimal-queues-example/example-internal-buffer/
```

Each active queue and its free queue are a channel cycle, which WF2 flags,
so as in `demo/pingpong` and `demo/ethernet` the queries in
[`spec/queues.q`](spec/queues.q) decide deadlock freedom. All seven hold, on
79,440 states:

- The run stops only at its intended end: all six frames with the client,
  both rx buffers home with `virt`, the client buffer free with the copier.
  A buffer lost at a full ring, or a PD asleep with a value queued, would
  stop it short of that. Every run gets there.
- The copier waits both ways in its own state: both frames taken with no
  client buffer (sDDF drops them), and the client buffer taken with no
  frame (sDDF leaves it in the free queue).
- No lost wake-up: a parked copier with a value in either queue is always
  notified.

The first two fail, as they should, if a ring is declared smaller than its
pool (`via q_rx_free<uint8, 1>`): a buffer is lost at the full ring and
never comes home.

## What this does and does not show

- **It is provisioning.** A component's own store and its output rings are
  sized by the pools, which a `.fis` fixes. That fits a system with a fixed
  number of clients. A component that merges many clients' buffers into one
  queue needs that queue sized for all of them, and a number of clients
  decided at run time is out of reach.
- **It is not conditional dequeue.** A component here cannot decline a
  message. Declining, on a guard over its own variables or over another
  queue, is outside the rule `fic` proves deadlock freedom for.
- **Another ring would not change it.** Whether a component may leave a
  value queued is a question about the program, not about how the ring
  detects full and empty.
- **Two variables, because `fic` has no arrays.** `copy.fi` holds its two
  frames in `oldest` and `newest`. A larger pool wants a PD-local FIFO in C;
  the processes and their guards stay as they are, reading a count.
