# Demo: Data Diode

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
domain forwards frames one way, `o2d → d2i`.  Fiducia's type checker statically
proves that data moves only from `Low` to `High` — the diode property holds
by construction.

```
// datadiode.fis
Low MemoryRegion eth_outer_output(0x200000, 0x200000);
High MemoryRegion eth_inner_input(0x200000, 0x200000);
```

Any attempt to send data back through a channel in the wrong direction would
be rejected at compile time.

## Design (what this demo exercises)

- **Contracts are proved, and what is not is named**: `fire verify` proves
  `eth.h`'s contracts on `eth.c` and `util.h`'s on `util.c` with Frama-C's
  WP and Z3, runtime errors included (why3 must know of Z3: `why3 config
  detect`, or the Nix shell). So a frame's bytes stay inside its buffer, on
  the forward path and in the ARP/ping reply. `eth.c` reads a frame by byte
  offsets, not through structs laid over the buffer, which lets WP follow
  it. One thing is assumed (`fire.toml`'s `assume`) and named in the report:
  the `virtio_net.c` driver, whose contracts in `virtio_net.h` `eth.c`'s
  proof uses as given. A frame is copied with `fi_memcpy_u8`, one of fic's
  memory routines (`include/gen/mem.h`); fic proves them, and the report
  lists them as `EXTERNAL`.
- **Control flow lives in the `.fi` programs**; `eth.h` is a narrow driver
  helper with no `init()`/`notified()` of its own.
- **Frames cross by copy, on fic's channels**: `Frame` in `datadiode.fis`
  is the value `o2d` and `d2i` carry, each on fic's ring in its region (1021
  frames per 2 MiB). `eth_outer` copies a received frame into it and sends
  it, `dd` forwards it, and `eth_inner` transmits it, as Microkit's ethernet
  example copies a frame at each hop. A full `d2i` loses the frame, so the
  Low side is never back-pressured.
- **Real device driver**: `virtio_net.c` is a self-contained virtio-mmio
  net driver (adapted from sDDF). Each eth PD binds its own QEMU
  virtio-net NIC; the channels' rings are distinct from the NIC's
  virtqueues.

## System topology

Generate a Graphviz topology graph:

```bash
fic demo/datadiode/ --emit=dot
dot -Tpng demo/datadiode/datadiode.dot -o demo/topology.png
```

## Demo using local machine

See [CONTRIBUTING.md](../../CONTRIBUTING.md) for prerequisites, including the
`MICROKIT_SDK`/`GCC`/`LD` environment variables this demo needs.

```bash
# 1. Build and install fic and fire system-wide. `cargo install` takes one
#    path and installs that package only, so the workspace member `fire`
#    needs its own invocation.
cargo install --path .       # fic
cargo install --path fire    # fire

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
#    and checks they emerge on eth_inner's NIC (forwarding); that eth_outer
#    answers a ping and an ARP request on the outer NIC; and that a frame
#    injected on the inner NIC never reaches the outer NIC.
python3 demo/datadiode/inject.py
```

## Demo using Nix

```bash
nix develop
```

This opens a shell with `MICROKIT_SDK`, `GCC`, `LD` and the verification toolchain set. Build `fic` and `fire` with `cargo build --release`, install QEMU (`qemu-system-aarch64`) yourself, then follow steps 2–4 above.

## Observable events (serial log)

Each step logs one line, printed by `dbg` in the `.fi` programs:

| Event | Line |
|---|---|
| NIC up | `eth_outer: virtio-net up on slot …` (and `eth_inner`) |
| NIC failed | `eth_outer: FAIL virtio-net init` (and `eth_inner`) |
| diode ready | `dd: diode transport ready` |
| forward | `eth_outer: forward -> o2d` |
| diode pass | `dd: pass o2d -> d2i` |
| deliver | `eth_inner: delivered` |
| reply/tx | `eth_outer: Packet sent to network len=…` |

`dd: pass` lines only ever flow o2d → d2i; nothing on the inner side sends
toward the outer side — exactly the one-way guarantee Fiducia enforces.

## Verification results

Measured as in the evaluation table of *Fiducia: The Program Is the Model*, on an Apple M4 Pro
(48 GB), fic 2.80.0, Frama-C 33.0 (WP, Z3 4.16.0), UPPAAL 5.0.0; times are medians of five runs.

| | |
|---|---|
| Components / channels | 3 PDs; 2 buffered one-way; 2 IRQs |
| SLOC | 119 CoreFi (`datadiode.fis`, the three `.fi`) + 489 C: `eth.c`, `util.c` and their headers (215, proved) and the assumed virtio-net driver, `virtio_net.c` and `.h` (274) |
| Goals proved | 110/110, with `-wp-rte`, over 9 contracted functions; 9 functions assumed; fic's 6 memory routines proved by fic |
| Proof time | 3.1 s (Frama-C on `eth.c`, `util.c` and `virtio_net.c` as `fire verify` runs it, WP cache off) |
| Queries | 7/7 satisfied |
| States explored | 289,555 |
| Model-checking time | 4.5 s, `verifyta -u` on all of `spec/datadiode.q` |

SLOC counts code lines (`scc` for the C, non-blank non-comment lines for the
CoreFi): all the foreign code the case study runs, drivers included, with
comments, contracts and the code fic generates left out, as the paper's table
counts every case study. States explored is the count of `A[] not deadlock`, which holds, so
it visited the whole reachable state space.
