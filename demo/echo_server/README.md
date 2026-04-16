# Echo Server — Fiducia Case Study

This directory is a Fiducia case study that re-implements the
[sDDF echo_server example](https://github.com/au-ts/sddf/tree/main/examples/echo_server)
using Fiducia's system description language (`.fis` / `.fi` files).

The goal is **conformance**: the Fiducia-generated system image should behave
identically to the reference image produced by sDDF's own build pipeline.

## System overview

The echo server runs two independent lwIP clients that each listen on UDP
port 1235 and TCP port 1236 and echo back any traffic they receive.  The
system uses sDDF's networking, serial, and timer subsystems.

## Reference implementation (sDDF)

### Prerequisites

| Tool | Notes |
|------|-------|
| [Microkit SDK](https://github.com/au-ts/microkit/releases) | Tested with 2.2.0 |
| `aarch64-none-elf` cross-compiler | e.g. [ARM GNU toolchain 15.2](https://developer.arm.com/downloads/-/arm-gnu-toolchain-downloads) |
| Python 3 + `sdfgen==0.29.*` | `pip install 'sdfgen==0.29.*'` |
| QEMU with AArch64 support | `brew install qemu` |
| `dtc` (Device Tree Compiler) | `brew install dtc` |

### Clone sDDF

```sh
git clone https://github.com/au-ts/sddf.git
cd sddf
```

### Build the reference image

The Makefile exposes two useful targets:

| Target | Effect |
|--------|--------|
| `make` (default) | Build `build/loader.img` |
| `make qemu` | Build (if needed) then launch QEMU |

The default toolchain is `clang` (requires `ld.lld` and friends from LLVM).
If you are using the ARM GNU toolchain instead, pass `TOOLCHAIN=gcc` and
ensure the toolchain `bin/` directory is on your `PATH`:

```sh
# with LLVM/clang toolchain (default)
make -C examples/echo_server \
    MICROKIT_BOARD=qemu_virt_aarch64 \
    MICROKIT_SDK=<path/to/microkit-sdk-2.2.0> \
    MICROKIT_CONFIG=debug

# with ARM GNU toolchain
PATH="<path/to/arm-gnu-toolchain>/bin:$PATH" \
make -C examples/echo_server \
    MICROKIT_BOARD=qemu_virt_aarch64 \
    MICROKIT_SDK=<path/to/microkit-sdk-2.2.0> \
    MICROKIT_CONFIG=debug \
    TOOLCHAIN=gcc
```

The image is written to `examples/echo_server/build/loader.img`.

### Run in QEMU

```sh
# with LLVM/clang toolchain (default)
make -C examples/echo_server qemu \
    MICROKIT_BOARD=qemu_virt_aarch64 \
    MICROKIT_SDK=<path/to/microkit-sdk-2.2.0> \
    MICROKIT_CONFIG=debug

# with ARM GNU toolchain
PATH="<path/to/arm-gnu-toolchain>/bin:$PATH" \
make -C examples/echo_server qemu \
    MICROKIT_BOARD=qemu_virt_aarch64 \
    MICROKIT_SDK=<path/to/microkit-sdk-2.2.0> \
    MICROKIT_CONFIG=debug \
    TOOLCHAIN=gcc
```

Wait for the DHCP messages:

```
DHCP request finished, IP address for netif client1 is: 10.0.2.15
DHCP request finished, IP address for netif client0 is: 10.0.2.16
```

### Test

```sh
python3 examples/echo_server/scripts/connect.py 0.0.0.0 \
    --udp_port 1235 --tcp_port 1236
```

Expected output:

```
SUCCESS: Received UDP response
SUCCESS: Received TCP response
```

## Fiducia implementation

The `.fis` and `.fi` files in this directory describe the same system in
Fiducia's language.  The Fiducia compiler (`fic`) compiles them to a
Microkit `.system` file and then invokes the Microkit tool to produce a
bootable image.

### Build

```sh
fic demo/echo_server --emit img \
    --board qemu_virt_aarch64 \
    --build-profile debug \
    --output echo_server.img
```

### Conformance testing

Run both images side-by-side in QEMU and verify they produce identical
UDP/TCP echo behaviour using the same `connect.py` script above.
