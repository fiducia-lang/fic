# The echo server on fic's channels

sDDF's echo server ([au-ts/sddf `examples/echo_server`](https://github.com/au-ts/sddf/tree/main/examples/echo_server)),
its network subsystem rebuilt as a fic system: one virtio-net NIC, the
driver, the rx and tx virtualisers, and two clients, each with its own rx
copier.

```
rx: NIC → eth_driver ─drv_rx_active→ net_virt_rx ─copyN_rx_active→ copyN ─cliN_rx_active→ clientN
tx: clientN ─cliN_tx_active→ net_virt_tx ─drv_tx_active→ eth_driver → NIC
```

Each of these channels has a free queue back the other way
(`drv_rx_free`, `copyN_rx_free`, …), which returns the buffers. `N` is 0 or
1: sixteen channels in all.

## What is sDDF's and what is fic's

- **Each sDDF queue is a channel** (`--> via region<Buf>`), and each
  carries a descriptor, `Buf`. fic's ring replaces `net_queue`, and its
  signalling protocol replaces sDDF's `net_request_signal_*` and
  `net_require_signal_*`: a receive that finds its ring empty asks to be
  notified, and a send notifies only if asked. The programs carry none of
  it.
- **The queue loops are the programs.** sDDF's `rx_provide`, `rx_return`,
  `tx_provide` and `tx_return` drain one queue into another. Here each move
  of a descriptor is a transition: `drv_rx_active?b -> classify.b ->
  Route()`.
- **The C is sDDF's where it can be.** [`c/eth.c`](c/eth.c) is sDDF's
  virtio-net driver, split so each call moves one descriptor, over sDDF's
  virtio transport, virtq, `ialloc` and `printf`, which it compiles from
  `$SDDF` (`fire.toml`'s `project.include`). sDDF's `printf` prints
  through filib (`_sddf_putchar` in `c/eth.c`), so the driver's lines carry
  its PD's name as `dbg`'s do. [`c/virt.c`](c/virt.c) is
  sDDF's routing by MAC, its reference count on broadcast buffers, and its
  owner lookup for sent ones, over sDDF's `mac802.h`.
- **The clients are not lwIP.** [`c/echo.c`](c/echo.c) answers ARP for the
  client's address (client 0 is 10.0.7.10, client 1 10.0.7.11), ICMP echo,
  and UDP on port 7, each reply built in a free tx buffer.
- **One program per PD.** fic binds a PD to `<name>.fi`, so `copy0.fi` and
  `copy1.fi`, and `client0.fi` and `client1.fi`, differ only in the
  client's number.

## The conveyors

A buffer goes round a loop of queues, and `echo_server.fis` says so: a
`Belt` is the queues that hand a buffer on from one to the next, and a
`Conveyor` is the belts a buffer goes round.

| Conveyor | Belts | Buffers |
|---|---|---|
| `rx` | `rx_active`: `drv_rx_active`, then `copy0_rx_active` or `copy1_rx_active`; `rx_free`: back | 256 |
| `cli0_cpy`, `cli1_cpy` | `cliN_rx_active`; `cliN_rx_free` | 512 each |
| `tx` | `tx_active`: `cli0_tx_active` or `cli1_tx_active`, then `drv_tx_active`; `tx_free`: back | 128 a client |

fic checks each: no open end, every step with a way back, a bar where a
belt forks or merges, one payload type, no synchronous channel. Two things
follow.

- **There is no WF2 cycle left.** An active queue one way and its free
  queue back make their two PDs wait on each other, and since the driver,
  the copiers and the clients are each on two conveyors, longer chains of
  waits run through several, for example `eth_driver → net_virt_rx → copy0
  → client0 → net_virt_tx → eth_driver`. Every channel on them is a queue of
  a conveyor, which WF2 allows, so `fire.toml` no longer sets
  `allow_wf2_cycles`.
- **The driver's receives carry no guard.** Every queue of a conveyor holds
  every buffer that can be on it, so a buffer always has room on the next
  queue. The NIC's virtq is the smallest stop on `rx` and on `tx`: 256
  frames each way. So `rx` has 256 buffers, and `tx` has 128 a client, the
  two clients' together filling the driver's tx queues.

## The NIC's rings

The NIC's rings are queues of the two conveyors as well: on `rx` the driver
puts an empty buffer on the rx virtq's avail ring and takes a filled one off
its used ring; on `tx` the other way round. fic cannot declare them yet, a
channel's two ends being PDs, so they are regions the driver alone maps,
and `c/eth.c` moves the buffers (`rx_put`, `rx_take`, `tx_put`, `tx_take`).

Each virtq is in three regions of small pages, so that a ring has a region
of its own, as every other queue has:

| Region | Holds | Size | Written by | The driver maps it |
|---|---|---|---|---|
| `hw_rx_desc`, `hw_tx_desc` | the descriptor table, 512 of 16 bytes, then a virtio-net header a descriptor | 4 pages | the driver (the rx headers, the NIC) | `rw` |
| `hw_rx_avail`, `hw_tx_avail` | the avail ring, 1030 bytes | 1 page | the driver | `rw` |
| `hw_rx_used`, `hw_tx_used` | the used ring, 4102 bytes | 2 pages | the NIC | `r` |

sDDF lays all six out in one region; the device takes an address for each,
so they need not be together. A region of more than one page has to be
contiguous for the device: it was in the runs made, and nothing here checks
it.

### The two signals

Neither carries anything, and both are written in the driver's program. The
NIC's to the driver is the interrupt, `irq?79`, which does not say which
used ring changed, so the driver looks at both. The driver's to the NIC is
the *kick*, a write to the NIC's `QueueNotify` register, here an event of
its own after a buffer goes onto an avail ring:

```
        irq?79 -> ack -> TxReturn()
     [] drv_rx_free?d -> rx_put.d -> rx_kick -> Notified()
     [] drv_tx_active?d -> tx_put.d -> tx_kick -> Notified();
```

### Proposed: the rings as queues of the conveyor

Not implemented; written here for discussion. A virtq would be declared
once, beside the channels, with its owner in place of a channel's two ends:

```
Queue rx = eth_driver via virtq(hw_rx_desc, hw_rx_avail, hw_rx_used)<Buf, 256>;
Queue tx = eth_driver via virtq(hw_tx_desc, hw_tx_avail, hw_tx_used)<Buf, 256>;
```

It has two members, fixed by the layout as a mapping's `vaddr` and `paddr`
are: `rx.avail`, which the owner writes and the NIC reads, and `rx.used`,
the other way. A belt lists them, and the conveyor then closes through the
NIC and not at the driver:

```
Belt rx_active = { rx.used, drv_rx_active, copy0_rx_active | copy1_rx_active };
Belt rx_free   = { copy0_rx_free | copy1_rx_free, drv_rx_free, rx.avail };
```

A queue is not a channel, so the program does not send or receive on it.
The runtime library gives it an interface, with a contract on each
operation, and the driver's four events become calls to it:

```
evt rx_put.|d: Buf|: rx.avail.enq(d);
evt rx_take:         b = rx.used.deq();
...
        [!rx.used.empty] rx_take -> drv_rx_active!b -> RxReturn()
```

The declaration is of memory only. The two signals stay in the program and
name no memory, and the kick would be written as the interrupt is, a signal
to the NIC where `irq?79` is a signal from it, with the virtq's number:

```
        irq?79 -> ack -> TxReturn()
     [] drv_rx_free?d -> rx_put.d -> kick!0 -> Notified()
     [] drv_tx_active?d -> tx_put.d -> kick!1 -> Notified();
```

A kick never waits. Unlike an interrupt, which the platform delivers, it is
a write to one of the device's registers, so something has to say what
`kick!n` writes: the queue's layout, or the driver. What this would give: `fic` could check the
pools against the virtq's 256, and that the driver passes on every buffer
it takes; the driver would hold no buffer between invocations.

## Faithful to sDDF, and not

- **The numbers are not sDDF's.** sDDF has 512 buffers a pool and 1024
  places in the driver's tx queues, more than the virtq takes, and its
  driver leaves what does not fit in the queue before it
  (`rx_provide`, `tx_provide`). That needs a receive guarded by the virtq's
  room, which is not receive-headed. Here the pools fit the virtq instead.
  The regions keep sDDF's sizes; the rx and tx pools use the first part of
  theirs.
- **A client with no free buffer loses its own frames.** `copyN` receives
  a free client buffer or, if there is none, drops the frame and returns
  the rx buffer at once (`cliN_rx_free?c -> … default drop -> …`), as
  sDDF's copier does. A stalled client cannot hold the shared rx pool.

## What fic still warns about

`fic --check` gives six warnings, all of one kind: a receive off the head,
where two conveyors meet. A copier takes a full buffer from `rx` and then
an empty one from its client's conveyor (`Fill`, two warnings a copier: the
receive, and its branch having no guard); a client takes a frame and then
a free tx buffer for its reply (`Answer`, one a client). The second receive
is not at the head of `notified`.

## Differences from sDDF

- Two clients that echo in C, not lwIP; no serial, timer or benchmark PDs.
- The data regions are mapped uncached, so no cache maintenance is needed.

## Running it

With `SDDF` pointing at an sDDF checkout, from the dev shell (`nix develop`):

```bash
fire run demo/echo-server/fiducia/
# in another terminal, once "client1: init" is printed:
python3 demo/echo-server/fiducia/inject.py
```

`inject.py` drives frames into the NIC over the QEMU dgram netdev in
`fire.toml`. It checks, for each client, that ARP, ping and UDP echo are
answered exactly and only by that client. A frame for another MAC or IP
gets nothing. A burst of 300 datagrams split across the clients must all
come back, and so must 100 broadcast ARPs, whose buffers return to the
driver only once both copiers free them. Last, isolation: a `STALL`
datagram makes client 0 spin for about 6.5 s, and a flood of 1500 frames
for it follows, more than its pool and the shared rx pool. Client 1 must
answer pings throughout, and client 0 echoes what its copier copied once
it resumes:

```
client 0 arp: 3 replies
client 0 ping: 3 replies
client 0 udp: 3 replies
client 1 arp: 3 replies
client 1 ping: 3 replies
client 1 udp: 3 replies
other MAC: no reply, as expected
other IP: no reply, as expected
client 0's MAC, client 1's IP: no reply, as expected
burst: 300 of 300 echoed
broadcast: 100 of 100 ARPs answered by their owner
stall: client 1 answered 3 of 3 pings while client 0 stalled; client 0 echoed 766 of 1500 afterwards, its copier dropped the rest
RESULT: FAIL stall
```

**The last check fails, and is left failing.** `inject.py` expects client 0
to echo at most its pool, 512: with sDDF's numbers the whole flood passes
the copier during the stall, which copies 511 and drops the rest. With the
pools sized to the virtq, 766 or 767 came back in each of the four runs
made (2026-12-08):
part of the flood was still on its way when the stall ended. Client 1 was
answered throughout, which is what the stall is there to show; why the
flood is slower has not been looked into.

`fire build --target=xta` writes its UPPAAL model, buffered channels
included, but the echo server has no queries yet, so `fire verify` has
nothing to check.
