# The echo server on fic's channels

sDDF's echo server ([au-ts/sddf `examples/echo_server`](https://github.com/au-ts/sddf/tree/main/examples/echo_server)),
its network subsystem rebuilt as a fic system: one virtio-net NIC, the
driver, the rx and tx virtualisers, the rx copier, and one client that
echoes.

```
rx: NIC → eth_driver ─drv_rx_active→ net_virt_rx ─copy_rx_active→ copy ─cli_rx_active→ client
tx: client ─cli_tx_active→ net_virt_tx ─drv_tx_active→ eth_driver → NIC
```

Each of these channels has a free queue back the other way
(`drv_rx_free`, `copy_rx_free`, …), which returns the buffers.

## What is sDDF's and what is fic's

- **Each sDDF queue is a channel** (`--> via region<Buf>`), ten in all, and
  each carries a descriptor, `Buf`. fic's ring replaces `net_queue`, and
  its signalling protocol replaces sDDF's `net_request_signal_*` and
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
  `$SDDF` (`fire.toml`'s `project.include`). [`c/virt.c`](c/virt.c) uses
  sDDF's `mac802.h`.
- **The client is not lwIP.** [`c/echo.c`](c/echo.c) answers ARP for
  10.0.7.10, ICMP echo, and UDP on port 7, each reply built in a free tx
  buffer.

## Differences from sDDF

- One client, and no serial, timer or benchmark PDs.
- 64 buffers per pool (sDDF has 512): fewer than half of a virtq's 512
  descriptors, so a virtq never fills.
- Where sDDF's copier drops a frame when its client has no free buffer,
  `copy` waits for one.
- The data regions are mapped uncached, so no cache maintenance is needed.
- `Buf` spells out C's trailing padding (`pad`), because fic lays structs
  out packed (#360).

## Running it

From the dev shell (`nix develop`, which sets `$SDDF`):

```bash
fire run demo/echo-server/fiducia/
# in another terminal, once "client: init" is printed:
python3 demo/echo-server/fiducia/inject.py
```

`inject.py` drives frames into the NIC over the QEMU dgram netdev in
`fire.toml`. It checks that ARP, ping and UDP echo are answered exactly,
that a frame for another MAC or IP is not, and that a burst of 300
datagrams, several times each pool, all come back:

```
arp: 3 replies
ping: 3 replies
udp: 3 replies
other MAC: no reply, as expected
other IP: no reply, as expected
burst: 300 of 300 echoed
RESULT: PASS
```

`fire verify` cannot check it yet: the UPPAAL model does not translate
buffered channels (#355).
