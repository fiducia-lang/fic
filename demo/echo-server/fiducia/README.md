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

## Faithful to sDDF

- **The numbers are sDDF's.** 512 buffers per pool. Each queue declares
  sDDF's capacity, `via q<Buf, NUM_BUFFERS>` (1024 for the driver's tx
  queues, which carry both clients' pools), in regions of sDDF's sizes:
  0x3000, and 0x5000 for the driver's tx queues.
- **A full virtq leaves buffers queued.** The driver's receives are
  guarded, `[eth.eth_rx_room()] drv_rx_free?d -> …`. While a virtq is full
  the descriptors stay in their queue, as sDDF's `rx_provide` and
  `tx_provide` leave them.
- **A client with no free buffer loses its own frames.** `copyN` receives
  a free client buffer or, if there is none, drops the frame and returns
  the rx buffer at once (`cliN_rx_free?c -> … default drop -> …`), as
  sDDF's copier does. A stalled client cannot hold the shared rx pool.

## Differences from sDDF

- Two clients that echo in C, not lwIP; no serial, timer or benchmark PDs.
- The data regions are mapped uncached, so no cache maintenance is needed.

## Running it

From the dev shell (`nix develop`, which sets `$SDDF`), or with `SDDF`
pointing at an sDDF checkout:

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
for it follows, more than its pool and the shared rx pool. Its copier
copies 511 into client 0's free buffers and drops the rest; client 1 must
answer pings throughout, and client 0 echoes its 511 once it resumes:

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
stall: client 1 answered 3 of 3 pings while client 0 stalled; client 0 echoed 511 of 1500 afterwards, its copier dropped the rest
RESULT: PASS
```

`fire build --target=xta` writes its UPPAAL model, buffered channels
included, but the echo server has no queries yet, so `fire verify` has
nothing to check.
