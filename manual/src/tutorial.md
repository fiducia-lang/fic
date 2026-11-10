# Tutorial: a Data Diode

This tutorial walks through `demo/datadiode/`, a complete Fiducia project:
a network data diode on seL4 Microkit. Ethernet frames enter on an
untrusted (`Low`) network, cross one forwarding protection domain and
leave on a trusted (`High`) network, and nothing travels back. You read
the project file by file, in the order the concepts are needed, then build
it, boot it in QEMU and drive it with real traffic.

```text
host ──virtio──▶ eth_outer ──o2d──▶ dd ──d2i──▶ eth_inner ──virtio──▶ host
 (untrusted)      (Low NIC)      (diode)       (High NIC)      (trusted)
```

You need the tools from [Installation](installation.md), including its
prerequisites for building images, QEMU and Python 3. The syntax of each
construct is in the
[Fiducia Language Reference](https://fiducia-lang.github.io/docs/lang-spec);
this page links to it rather than repeat it.

## 1. The project

```text
demo/datadiode/
├── fire.toml        the manifest
├── datadiode.fis    the system: regions, PDs, channels
├── eth_outer.fi     the Low NIC's PD
├── dd.fi            the diode PD
├── eth_inner.fi     the High NIC's PD
├── include/         the C headers: eth.h, which the .fi files import, and
│                    the util.h and virtio_net.h it builds on
├── src/             the C sources: eth.c, util.c, virtio_net.c
├── spec/            the queries fire verify checks
└── inject.py        the host side: sends frames, checks what comes out
```

Each protection domain (PD) declared in the `.fis` has a `.fi` of the same
name: `dd.fi` implements the PD `dd`. A `.fi` imports the C headers it
calls; each `include/x.h` is linked with its `src/x.c`. The project's other
C goes into one archive, from which each PD links what its C calls: `eth.c`
calls `util.c` and `virtio_net.c`, which no `.fi` imports.

`fire.toml` names the project and says how to run it. Its `[run]` section
is the QEMU command line: an AArch64 `virt` board and two virtio-net NICs
on UDP sockets, which `inject.py` talks to. The outer NIC must be the first
`-device`. See [The Project Manifest](fire-toml.md) for every field.

## 2. The system description

`datadiode.fis` describes the whole system: what each PD is, what memory
exists, and how the PDs are connected. It holds no behaviour.

### A struct for the frame

```text
struct Frame {
    len: uint16;
    data: uint8[2048];
}
```

`Frame` is the value that crosses the diode. A struct declared in the
`.fis` is shared by every PD and by the C code: the build writes it to
`include/gen/types.h`, which `include/eth.h` includes, so C sees the same
`struct Frame`. See
[Data Layer](https://fiducia-lang.github.io/docs/lang-spec/system/data-layer.html).

### Memory regions

```text
Low MemoryRegion eth_outer_output(0x200000, 0x200000);
High MemoryRegion eth_inner_input(0x200000, 0x200000);

MemoryRegion virtio_window(0x1000, 0x1000, 0xa003000);

Low MemoryRegion outer_dma(0x200000, 0x200000);
High MemoryRegion inner_dma(0x200000, 0x200000);
```

A region is a size, a page size and, for a device, a physical address.
`virtio_window` is the page of QEMU's virtio-mmio devices where both NICs
sit, `outer_dma` and `inner_dma` hold each NIC's virtio rings and buffers,
and the first two back the channels below.

Each region carries a security label, `Low` or `High`. `fic` checks one
rule over labels: a mapping of a region is labelled at least as high as the
region, so `High` memory is never mapped into a `Low` context. See
[Information Flow](https://fiducia-lang.github.io/docs/lang-spec/checks/information-flow.html).
This check, like the [well-formedness](https://fiducia-lang.github.io/docs/lang-spec/checks/well-formedness.html)
checks, is a placeholder: both are still under research.

### Protection domains

```text
ProtectionDomain eth_outer(99, 79);
ProtectionDomain dd(150);
ProtectionDomain eth_inner(199, 78);
```

A PD is a priority and, optionally, the IRQ it handles. Each NIC's PD
takes its device's interrupt; `dd` touches no device.

### Channels and the buffered queue

```text
Chan o2d = eth_outer --> dd via eth_outer_output<Frame>;
Chan d2i = dd --> eth_inner via eth_inner_input<Frame>;

System = eth_outer ||| dd ||| eth_inner;
```

A channel connects two PDs. `-->` makes it one-way: `eth_outer` sends on
`o2d` and `dd` receives, never the reverse, and no channel runs from
`eth_inner` back towards `eth_outer`. That declared topology is what makes
the diode one-way.

`via eth_outer_output<Frame>` makes `o2d` a **buffered channel**: it
carries `Frame` values, queued in the region `eth_outer_output`, which is
mapped into both of its PDs. A channel without `via` carries no value: it
is a bare Microkit notification.

The queue is a ring, Lamport's single-producer single-consumer FIFO:

- **Capacity from the region.** A 16-byte header holds the two indices
  and a signal word, then the slots, packed. `o2d`'s 2 MiB region of
  2050-byte `Frame`s holds ⌊(0x200000 − 16) / 2050⌋ = 1022 frames.
- **First in, first out.** The receiver takes frames in the order they
  were sent.
- **A send never waits.** A send copies the value into the next slot and
  notifies the receiver if the receiver asked. If the ring is full, the
  value is lost and the sender goes on.
- **A receive waits while the ring is empty.** When the receiver is
  notified, it receives until the ring is empty, so several sends behind
  one notification are all received. Finding the ring empty, it asks to be
  notified of the next send; until then, sends notify no one.

A diode wants exactly this. The `Low` side must never wait on the `High`
side, and with a lossy ring it cannot: when `eth_inner` falls behind, `d2i`
fills and `dd` drops frames, and `eth_outer` and `dd` carry on. The queue
holds up to 1022 frames in flight on each hop, so a burst from the network
does not drop frames as long as the PDs downstream keep up.

`System` lists the PDs, interleaved. The
[Channel Declarations](https://fiducia-lang.github.io/docs/lang-spec/system/channels.html#buffered-channels)
reference has the precise rules.

## 3. The diode: `dd.fi`

`dd` is the whole diode, and the smallest PD:

```text
@bind(microkit.init)
proc Init() {
    ready -> Skip;
}

@bind(microkit.notified)
proc Notified() {
    o2d?f -> forward -> d2i!f -> Notified();
}

evt ready: dbg("diode transport ready");

evt forward: dbg("pass o2d -> d2i");
```

A PD's behaviour is a set of *processes*. Microkit calls two entry points
on every PD, and `@bind` says which process each runs: `microkit.init` at
boot, `microkit.notified` whenever the PD is notified.

`Notified` receives a frame from `o2d` into `f` (`o2d?f`), performs the
event `forward`, sends `f` on `d2i` (`d2i!f`), and starts again. While
`o2d` is empty, `o2d?f` waits: the PD returns to the kernel until
`eth_outer` sends.

An `evt` is a named step of computation. Here both events only print with
`dbg`, the lines you see on the serial console.

## 4. The Low NIC: `eth_outer.fi`

`eth_outer` drives a real NIC through C: imports, mappings, state, events,
then processes.

```text
import "include/eth.h" as eth;

Low Mapping vwin(virtio_window, 0x2_000_000, "rw", false);
Low Mapping dma(outer_dma, 0x2_400_000, "rw", false);
```

An `import` makes a header's functions callable as `eth.eth_poll()`. A
`Mapping` puts a region into this PD's address space, here at fixed
virtual addresses, read-write and uncached, as device memory must be. A
mapping's addresses are readable in the program: `dma.paddr` below is the
physical address of `outer_dma`.

The PD's state is a few variables, among them the frame to send:

```text
rx: int;
kind: int;
reply_len: uint16;
frame: Frame;
nic: int;
```

Events call into C and update that state:

```text
evt setup: nic = eth.eth_setup(1, dma.paddr);

evt handle_irq: eth.eth_clear_irq();

evt poll: {
    rx = eth.eth_poll();
    kind = eth.eth_pkt_kind();
}

evt stage_forward: {
    frame = eth.eth_frame();
    dbg("forward -> o2d");
}

evt send_frame.|len: uint16|: {
    eth.eth_send_frame(len);
    dbg("Packet sent to network len=", len);
}
```

`eth_frame` returns a `struct Frame`, the type the `.fis` declared.
`send_frame` carries a value: `send_frame.reply_len` performs it with
`len` bound to `reply_len`.

At boot, `Init` brings up the NIC and reports whether it came up, with a
*guarded choice*: `[g] P [] [h] Q` runs the branch whose guard holds.

```text
@bind(microkit.init)
proc Init() {
    setup -> ReportNic();
}

proc ReportNic() {
        [nic >= 0] nic_up -> Skip
     [] [nic < 0] nic_failed -> Skip;
}
```

On each interrupt, `Notified` handles it and starts again:

```text
@bind(microkit.notified)
proc Notified() {
    irq?79 -> HandleRx();
    Notified();
}

proc HandleRx() {
    handle_irq -> Skip;
    Drain();
    irq!79 -> Skip;
}

proc Drain() {
    poll -> Skip;
        [rx == 1 && kind == 1] stage_forward -> o2d!frame -> Drain()
     [] [rx == 1 && (kind == 2 || kind == 3)] handle_ping -> send_frame.reply_len -> Drain()
     [] [rx == 1 && kind == 0] Drain()
     default Skip;
}
```

`irq?79` waits for the NIC's interrupt and `irq!79` acknowledges it;
`P; Q` runs `P`, then `Q`. `Drain` reads frames until there are none: a
frame for another host is copied into `frame` and sent on `o2d`, an ARP
request or ping for this PD is answered on the outer network, anything
else is dropped, and `default` ends the loop once no guard holds. The send
`o2d!frame` never waits, so a slow `dd` never stalls the outer NIC.

## 5. The High NIC: `eth_inner.fi`

`eth_inner` starts like `eth_outer`, with `High` mappings of `inner_dma`.
Its `Notified` waits for either of two things:

```text
@bind(microkit.notified)
proc Notified() {
        irq?78 -> DrainNic()
     [] d2i?f -> Deliver(f);
    Notified();
}

proc Deliver(f: Frame) {
    send_frame.f -> Skip;
}
```

`[]` without guards is an external choice: the branch whose first event
happens runs. A frame on `d2i` is transmitted on the inner network; the
NIC's own interrupt is acknowledged, and what the inner network sends is
dropped. No branch sends anything towards `dd`.

## 6. Build

```console
$ fire build demo/datadiode/
fire: building datadiode for qemu_virt_aarch64 (debug)
  ✓ Wrote the data-layer headers to demo/datadiode/include/gen
  ✓ Parsed 1 system + 3 program files + 3 foreign module(s)
  ✓ Resolved names
  ...
  ✓ Type-checked information flow
  ✓ Checked channel dependency acyclicity (WF2)
  ✓ Built the graphs and checked the notified ones (receive-headed, receives at the head only, guarded choices)
  ✓ Generated 3 C file(s) in demo/datadiode/build/gen
MICROKIT|CAPDL SPEC: number of root objects = 88, spec footprint = 13.05 KiB
MICROKIT|INITIAL TASK: memory size = 432 KiB
MICROKIT|LOADER: image file size = 2.68 MiB
  ✓ image: demo/datadiode/build/datadiode.img
  ...
  ✓ UPPAAL model written to demo/datadiode/build/datadiode.xta
```

`fire build` checks the project, generates C for each PD, compiles it with
the imported C and builds the Microkit image; it also writes the UPPAAL
model. It warns about events such as `forward` that only print: the model
leaves `dbg` out, so there they do nothing. To check the project without
building, run `fic demo/datadiode/ --check` (see
[the `fic` reference](fic-reference.md)).

## 7. Run

Boot the image in one terminal:

```console
$ fire run demo/datadiode/
  ✓ image up to date: demo/datadiode/build/datadiode.img
fire: launching qemu-system-aarch64
...
MON|INFO: Microkit Monitor started!
eth_inner: init
eth_inner: virtio-net up on slot 6
dd: init
dd: diode transport ready
eth_outer: init
eth_outer: virtio-net up on slot 7
```

and send traffic from another:

```console
$ python3 demo/datadiode/inject.py
forward: injected 4 on outer, received 4 on inner, 4 payload-identical
ping: reply on outer
arp: reply on outer
diode: no leak (one-way upheld)
RESULT: PASS
```

`inject.py` sends four frames for a foreign host into the outer NIC and
checks that they come out of the inner NIC unchanged, pings `eth_outer`
and sends it an ARP request, and sends a frame into the inner NIC to check
that it never reaches the outer one. The console shows each frame cross:

```text
eth_outer: forward -> o2d
dd: pass o2d -> d2i
eth_inner: delivered
...
eth_outer: Packet sent to network len=58
eth_outer: Packet sent to network len=42
```

Exit QEMU with `Ctrl-A x`.

## 8. Verify

`fire verify` checks the UPPAAL model `fire build` wrote against the
queries in `spec/`. The diode's are:

```text
A[] not deadlock

E<> dd.L2
```

The first says the system never deadlocks; the second, that `dd` can
reach the location after its receive on `o2d`, so a forward can start.

The model does not translate buffered channels yet, so `verifyta` rejects
the diode's model:

```console
$ fire verify demo/datadiode/
fire: verifying datadiode
  ✓ no contracts in the project's C files; nothing to prove
  ...
  demo/datadiode/build/datadiode.xta::50: [error] Unknown identifier: o2d_c.
  ...
  ✗ verifyta answered 0 of 2 queries
Error: one or more queries failed
```

[Verifying: `fire verify`](fire-verify.md) runs the same steps to a pass
on `demo/pingpong/`, whose channels are signalling channels.

## Where to go next

- The [Fiducia Language Reference](https://fiducia-lang.github.io/docs/lang-spec)
  for every construct used here.
- [Building and Running](fire-run.md) and [Verifying](fire-verify.md) for
  the commands' options.
- `demo/ring/` and `demo/pingpong/` in the repository, the smaller demos.
