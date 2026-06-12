# Demos

This directory hosts CoreFi case studies. Each subdirectory has its own
README with the full walkthrough.

| Demo | Focus | Highlight |
|---|---|---|
| `datadiode/` (this README) | information-flow types | one-way data flow proven by Fiducia's type-checker |
| [`tests/uppaal/philosophers/`](../tests/uppaal/philosophers/) (+ `-asymmetric/`) | process algebra → UPPAAL verification | Hoare CSP §2.5 — `fic --emit=uppaal` produces a model that `verifyta` deadlock-checks; the symmetric variant finds the textbook deadlock, the right-handed fix proves `A[] not deadlock` |
| `echo-server-alex-playground/` | hand-written UPPAAL reference | the seed sDDF translation that `--emit=uppaal` mechanises; kept for comparison |

The remainder of this file walks through the data diode demo.

---

# Demo: Data Diode Case Study

This demo compiles a Fiducia data diode system to a bootable seL4 Microkit image
and runs it on a simulated AArch64 board (QEMU).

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

In this system the `dd` (data diode) protection domain maps the `eth_outer`
output buffer as `Low` (read-only) and the `eth_inner` input buffer as `High`
(read-write).  Fiducia's type checker statically proves that data moves only
from `Low` to `High` — the diode property holds by construction.

```
// dd.fi
Low  Mapping input_buf(eth_outer_output, "r");   // outer side — Low, read-only
High Mapping output_buf(eth_inner_input, "rw");  // inner side — High, read-write
```

Any attempt to map the inner buffer as `Low` or to send data back through a
channel in the wrong direction would be rejected at compile time.

## System topology

Generate a Graphviz topology graph:

```bash
fic demo/datadiode/ --emit=dot
dot -Tpng demo/datadiode/datadiode.dot -o demo/topology.png
```

## Demo using local machine

See [CONTRIBUTING.md](../CONTRIBUTING.md) for prerequisites and build instructions.

```bash
# 1. Set environment variables (edit demo/env.sh first with correct paths)
source demo/env.sh

# 2. Build and install fic system-wide
cd fic && cargo install --path . && cd ../demo

# 3. Compile the data diode project to a bootable image. Every PD's
#    init()/notified() C is generated from its .fi processes (inspect
#    with --emit=c); eth.c / sim.c are driver shims linked in via import.
fic datadiode/ \
    --board=qemu_virt_aarch64 \
    --build-profile=debug \
    --platform=microkit \
    --allow-wf2-cycles \
    --output=demo.img

# ... or let fire read board/platform from datadiode/project.toml:
fire build datadiode/

# 4. Run in QEMU (press Ctrl-A X to exit)
qemu-system-aarch64 \
    -machine virt,virtualization=on \
    -cpu cortex-a53 \
    -serial mon:stdio \
    -device loader,file=demo/demo.img,addr=0x70000000,cpu-num=0 \
    -m size=2G \
    -nographic \
    -netdev user,id=mynet0 \
    -device virtio-net-device,netdev=mynet0,mac=52:55:00:d1:55:01
```

Expected serial output: the `simulate` PD injects five packets;
`eth_outer` classifies each (even length → forward, odd → sink); the
forwarded ones cross the diode (`o2d` → `dd` → `d2i`) and `eth_inner`
prints `tx frame` for each:

```text
eth_outer: rx packet -> forward
eth_inner: tx frame
...
simulate: all packets injected
```

## Demo using Nix

```bash
nix develop
```

This opens a shell with `fic`, `MICROKIT_SDK`, `GCC`, `LD`, and `qemu-system-aarch64` all configured. Then follow steps 2–4 above.

## Expected output

The `simulate` protection domain generates 10 packets at startup and prints a
log for each one.  You should see output similar to:

```
simulate: Simple network traffic simulator initialized
simulate: packet_type=23 -> PING
simulate: Generated PING packet #1 (ICMP echo request)
simulate: packet_type=67 -> DATA
simulate: Generated DATA packet #2 (UDP via shared memory)
simulate: packet_type=82 -> FORWARD
simulate: Generated FORWARD packet #3 for data diode forwarding
...
```

Packets typed `PING` and `DATA` stay on the outer (Low) side.  Only `FORWARD`
packets cross the diode to `eth_inner` on the inner (High) side — exactly the
one-way guarantee Fiducia enforces.
