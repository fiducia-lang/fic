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
./target/debug/fic demo/datadiode --board qemu_virt_aarch64 \
    --build-profile debug
```

## Run (host-driven)

Launch QEMU with two virtio-net devices on dgram netdevs, then drive it:

```bash
qemu-system-aarch64 -machine virt,virtualization=on -cpu cortex-a53 \
  -serial mon:stdio -m size=2G -nographic \
  -device loader,file=demo/datadiode/datadiode.img,addr=0x70000000,cpu-num=0 \
  -global virtio-mmio.force-legacy=false \
  -device virtio-net-device,netdev=o,mac=52:54:00:00:00:01 \
  -netdev dgram,id=o,local.type=inet,local.host=127.0.0.1,local.port=5010,remote.type=inet,remote.host=127.0.0.1,remote.port=5011 \
  -device virtio-net-device,netdev=i,mac=52:54:00:00:00:02 \
  -netdev dgram,id=i,local.type=inet,local.host=127.0.0.1,local.port=5020,remote.type=inet,remote.host=127.0.0.1,remote.port=5021 &
python3 demo/datadiode/inject.py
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

## Comparison against the hand-written baseline

[`exp/`](exp/) compares this fic-generated system against the original
hand-written Microkit implementation (`https://github.com/fiducia-lang/data-diode`) on
execution conformance, performance, code size, and build time.

```bash
# needs: qemu-system-aarch64, MICROKIT_SDK, GCC/LD, and the baseline
# repo checked out (default ~/Development/data-diode).
./demo/datadiode/exp/run.sh          # writes exp/results/report.md
RUN_SECS=20 DATADIODE_BASELINE=/path ./demo/datadiode/exp/run.sh
```

`run.sh` builds both images (timed), runs each against identical
host-driven virtio-net traffic (`inject.py`), then `analyze.py` checks
conformance invariants and writes the report — a sample from a real run
is committed as [`exp/sample-report.md`](exp/sample-report.md).

Headline findings: the fic-generated system matches the hand-written
baseline's observable behaviour (conformance invariants below) while
its model is far smaller — 108 lines of `.fis`/`.fi` plus 679 lines of
narrow driver helpers (787 total hand-authored) versus the baseline's
1098 lines of hand-written dispatch, protocol, and SDF — see
[`exp/sample-report.md`](exp/sample-report.md) for the full,
reproducible breakdown (code size, per-PD ELF/image size, conformance,
per-frame diode-traversal latency, and build time).

QEMU timing is indicative only, and both sides log one line per
measured event — the comparison isn't adversarial about logging
overhead. Build-time figures are the median of 5 consecutive clean
builds (`run.sh`'s `BUILD_REPS`): a single sample is noisy on a
shared/laptop host, where cold caches or background load can spike one
run several times above the rest.
