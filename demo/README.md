# Demos

This directory hosts CoreFi case studies. Each subdirectory has its own
README with the full walkthrough.

| Demo | Focus | Highlight |
|---|---|---|
| `datadiode/` (this README) | information-flow types | one-way data flow proven by Fiducia's type-checker |
| [`pingpong/`](pingpong/) | process algebra → UPPAAL verification | two PDs bounce a bounded notification; `fic --emit=xta` produces a model that `verifyta` deadlock-checks against a hand-written `pingpong.q`, proving deadlock-freedom until the rally completes |
| [`pingpongpan/`](pingpongpan/) | Pancake device code + Viper contracts | the same rally with `tally`/`keep_playing` in Pancake; their `ensures` clauses *are* the model's update and guard, proved by `pancake2viper` and assumed by `verifyta` |
| [`ivpump/`](ivpump/) | non-deterministic contracts + shared memory | micro-pan's IV-pump handshake ported to channels: key presses become UPPAAL `select`s, the shared command word gets a rely/guarantee model for pancake2viper, and the ordering the original proves by hand in Agda — down to the value of each command, carried through the model by a ghost field — is ten `verifyta` queries, the whole-run prefix among them |
| `echo-server/` | hand-written UPPAAL reference | the seed sDDF translation that `--emit=xta` mechanises; kept for comparison |

The remainder of this file walks through the data diode demo.

---

# Demo: Data Diode Case Study

This demo compiles a Fiducia data diode system to a bootable seL4 Microkit image
and runs it on a simulated AArch64 board (QEMU), reference-faithful to the
hand-written Microkit implementation: frames enter on the Low side, cross a
single forwarding PD, and exit on the High side — never the reverse. Traffic
is real, driven from the host through QEMU virtio-net devices; there is no
in-guest traffic simulator.

```
host ──virtio──▶ eth_outer ──o2d──▶ dd ──d2i──▶ eth_inner ──virtio──▶ host
 (untrusted)      (Low NIC)       (diode)       (High NIC)      (trusted)
```

## What is a data diode?

A data diode is a network device that enforces **one-way information flow**:
data can travel from the *outer* (low-security) network to the *inner*
(high-security) network, but never in reverse.  Hardware data diodes achieve
this physically; the Fiducia language expresses and statically verifies the same
guarantee in software.

## Security guarantee

Fiducia assigns every memory region a security label — `Low` or `High` — and
type-checks information flow across channels.  The type checker rejects any
program where a `High`-labeled value can leak to a `Low` context.

In this system the `eth_outer_output` memory region is `Low` and the
`eth_inner_input` memory region is `High`; the `dd` (data diode) protection
domain forwards slots one way, `o2d → d2i`.  Fiducia's type checker statically
proves that data moves only from `Low` to `High` — the diode property holds
by construction.

```
// datadiode.fis
Low MemoryRegion eth_outer_output(0x200000, 0x200000);
High MemoryRegion eth_inner_input(0x200000, 0x200000);
```

Any attempt to send data back through a channel in the wrong direction would
be rejected at compile time.

## System topology

Generate a Graphviz topology graph:

```bash
fic demo/datadiode/ --emit=dot
dot -Tpng demo/datadiode/datadiode.dot -o demo/topology.png
```

## Demo using local machine

See [CONTRIBUTING.md](../CONTRIBUTING.md) for prerequisites, including the
`MICROKIT_SDK`/`GCC`/`LD` environment variables this demo needs.

```bash
# 1. Build and install fic system-wide
cargo install --path .

# 2. Compile the data diode project to a bootable image (image generation
#    is fic's default mode — no --emit flag needed)
fic demo/datadiode/ \
    --board=qemu_virt_aarch64 \
    --build-profile=debug \
    --output=demo/demo.img

# 3. Run in QEMU (press Ctrl-A X to exit), then drive it from the host.
#    Two virtio-net NICs on dgram netdevs — not QEMU user-mode
#    networking, since a foreign-MAC diode needs raw frames a NAT
#    can't deliver. Device order matters: the outer NIC must be the
#    FIRST -device (see eth_outer.fi/eth_inner.fi's nth comments).
qemu-system-aarch64 \
    -machine virt,virtualization=on \
    -cpu cortex-a53 \
    -serial mon:stdio \
    -device loader,file=demo/demo.img,addr=0x70000000,cpu-num=0 \
    -m size=2G \
    -nographic \
    -global virtio-mmio.force-legacy=false \
    -device virtio-net-device,netdev=o,mac=52:54:00:00:00:01 \
    -netdev dgram,id=o,local.type=inet,local.host=127.0.0.1,local.port=5010,remote.type=inet,remote.host=127.0.0.1,remote.port=5011 \
    -device virtio-net-device,netdev=i,mac=52:54:00:00:00:02 \
    -netdev dgram,id=i,local.type=inet,local.host=127.0.0.1,local.port=5020,remote.type=inet,remote.host=127.0.0.1,remote.port=5021 &

# 4. Inject traffic: sends foreign-destination frames into eth_outer's NIC
#    and checks they emerge on eth_inner's NIC (forwarding), and that a
#    frame injected on the inner NIC never reaches the outer NIC.
python3 demo/datadiode/inject.py
```

## Demo using Nix

```bash
nix develop
```

This opens a shell with `fic`, `MICROKIT_SDK`, `GCC`, `LD`, and `qemu-system-aarch64` all configured. Then follow steps 2–4 above.

## Expected output

Each pipeline step logs one line with a generic-timer timestamp (`t=`):

| Event | Line |
|---|---|
| receive | `eth_outer: Packet received len=… ethertype=…` |
| forward | `eth_outer: forward -> o2d len=… t=…` |
| diode pass | `dd: pass o2d -> d2i len=… t=…` |
| diode drop | `dd: can't pass buffer (no space for inner)` |
| deliver | `eth_inner: delivered len=… t=…` |
| reply/tx | `eth_outer: Packet sent to network len=… t=…` |

`dd: pass` lines only ever flow o2d → d2i; nothing on the inner side sends
toward the outer side — exactly the one-way guarantee Fiducia enforces.
