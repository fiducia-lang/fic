# Datadiode Example

A one-way data diode, reference-faithful to the hand-written Microkit
implementation: frames enter on the Low side, cross a single forwarding
PD, and exit on the High side — never the reverse. Traffic is real,
driven from the host through QEMU virtio-net devices (data-diode#4); no
in-guest simulator PD.

```
host ──virtio──▶ eth_outer ──o2d──▶ dd ──d2i──▶ eth_inner ──virtio──▶ host
 (untrusted)      (Low NIC)       (diode)       (High NIC)      (trusted)
```

## Design (what this fixture exercises)

- **Control flow lives in the `.fi` programs**; `eth.h`/`channel.h` are
  narrow driver helpers with no `init()`/`notified()` of their own.
- **Communication types**: `Message`/`Slot` in `datadiode.fis` are the
  typed payload crossing `o2d`/`d2i` (typed channel buffers → typed
  receive binders in the generated C), backed by shared regions that are
  auto-mapped into both endpoints.
- **Real device driver**: `virtio_net.c` is a self-contained virtio-mmio
  net driver (adapted from sDDF). Each eth PD binds its own QEMU
  virtio-net NIC; the diode's own slot ring (`eth_outer_output` /
  `eth_inner_input` + `Slot`) is distinct from the NIC's virtqueues.

## Build

```bash
./target/debug/fic tests/datadiode --board qemu_virt_aarch64 \
    --build-profile debug
```

## Run (host-driven)

Launch QEMU with two virtio-net devices on dgram netdevs, then drive it:

```bash
qemu-system-aarch64 -machine virt,virtualization=on -cpu cortex-a53 \
  -serial mon:stdio -m size=2G -nographic \
  -device loader,file=tests/datadiode/datadiode.img,addr=0x70000000,cpu-num=0 \
  -global virtio-mmio.force-legacy=false \
  -device virtio-net-device,netdev=o,mac=52:54:00:00:00:01 \
  -netdev dgram,id=o,local.type=inet,local.host=127.0.0.1,local.port=5010,remote.type=inet,remote.host=127.0.0.1,remote.port=5011 \
  -device virtio-net-device,netdev=i,mac=52:54:00:00:00:02 \
  -netdev dgram,id=i,local.type=inet,local.host=127.0.0.1,local.port=5020,remote.type=inet,remote.host=127.0.0.1,remote.port=5021 &
python3 tests/datadiode/host/inject.py
```

`inject.py` sends foreign-destination frames into eth_outer's NIC and
checks they emerge on eth_inner's NIC (forwarding), and that a frame
injected on the inner NIC never reaches the outer NIC (the diode's
one-way property).

## Observable events (serial log)

Each pipeline step logs one line with a generic-timer timestamp (`t=`):

| Event | Line |
|---|---|
| receive | `eth_outer: Packet received len=… ethertype=…` |
| forward | `eth_outer: forward -> o2d len=… t=…` |
| diode pass | `dd: pass o2d -> d2i len=… t=…` |
| diode drop | `dd: can't pass buffer (no space for inner)` |
| deliver | `eth_inner: delivered len=… t=…` |
| reply/tx | `eth_outer: Packet sent to network len=… t=…` |

`dd: pass` lines only ever flow o2d → d2i; nothing on the inner side
sends toward the outer side.
