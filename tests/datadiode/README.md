# Datadiode Example

A one-way data diode, semantically faithful to the reference
implementation in `datadiode/` (#239): frames enter on the Low side,
cross a single forwarding PD, and exit on the High side — never the
reverse.

```
simulate ──s2o/s2o2──▶ eth_outer ──o2d──▶ dd ──d2i──▶ eth_inner
 (traffic)             (Low NIC)        (diode)       (High NIC)
```

## Design (what this fixture exercises)

- **Control flow lives in the `.fi` programs**; the `.c` files are
  narrow, parameter-matching helpers with no `init()`/`notified()` of
  their own.
- **Two-tier data model**: `Message`/`Slot` in `datadiode.fis` are the
  *communication types* crossing `o2d`/`d2i` (typed channel buffers →
  typed receive binders in the generated C); `Rbd`/`Tbd` in the eth
  `.fi` files are *program-local structs* (device DMA descriptors that
  never cross a channel), emitted into per-PD `<pd>_types.h` headers.
- **Channel buffers are real memory**: `via eth_outer_output<Slot>`
  auto-maps the region into both endpoints with loader-patched
  `<region>_vaddr`/`_size` symbols; `channel.c` runs the slot ring over
  them.
- **Three buffer roles, never conflated**: device DMA ring
  (`ring_buffer_*` + `Rbd`/`Tbd`), packet-byte buffers
  (`packet_buffer_*`), and the diode's own slot ring
  (`eth_outer_output`/`eth_inner_input` + `Slot`).
- `simulate` injects synthetic frames into eth_outer's receive ring at
  boot (a QEMU stand-in for a real NIC peer) — a deliberate addition to
  the reference's 3-PD core.

## Build

Follow `CONTRIBUTING.md` to build `fic`, then:

```bash
./target/debug/fic tests/datadiode --board qemu_virt_aarch64 \
    --build-profile debug
```

The image lands at `tests/datadiode/datadiode.img`.

## Run

```bash
qemu-system-aarch64 -machine virt,virtualization=on \
-cpu cortex-a53 \
-serial mon:stdio \
-device loader,file=tests/datadiode/datadiode.img,addr=0x70000000,cpu-num=0 \
-m size=2G \
-nographic
```
