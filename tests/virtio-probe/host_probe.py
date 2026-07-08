#!/usr/bin/env python3
"""Host side of the virtio-net spike: send one raw ethernet frame into
QEMU's dgram netdev and expect the probe PD to echo it back.

QEMU must be launched with:
  -global virtio-mmio.force-legacy=false
  -device virtio-net-device,netdev=n0
  -netdev dgram,id=n0,local.type=inet,local.host=127.0.0.1,local.port=9000,\
remote.type=inet,remote.host=127.0.0.1,remote.port=9001
(QEMU listens on 9000, sends guest TX to 9001.)
"""

import socket
import sys

QEMU_PORT = 9000
HOST_PORT = 9001


def main():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", HOST_PORT))
    s.settimeout(float(sys.argv[1]) if len(sys.argv) > 1 else 15.0)

    frame = (
        bytes([0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5])  # dest
        + bytes([0x10, 0x11, 0x12, 0x13, 0x14, 0x15])  # src
        + (0x0800).to_bytes(2, "big")
        + bytes(range(46))  # min-size payload
    )
    # Phase 1: the probe transmits a hello frame at init.
    try:
        hello, _ = s.recvfrom(4096)
        print(f"hello from guest: {len(hello)} bytes")
    except socket.timeout:
        print("no hello frame (TX direction broken)")

    # Phase 2: echo test.
    s.sendto(frame, ("127.0.0.1", QEMU_PORT))
    print(f"sent {len(frame)} bytes")

    data, _ = s.recvfrom(4096)
    if data == frame:
        print(f"OK: echo received ({len(data)} bytes, identical)")
        return 0
    print(f"MISMATCH: got {len(data)} bytes")
    return 1


if __name__ == "__main__":
    sys.exit(main())
