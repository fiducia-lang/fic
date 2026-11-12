#!/usr/bin/env python3
"""Host side of the ethernet demo: drives ethernet frames into each NIC
over a QEMU dgram netdev and checks what comes out of the other.

QEMU is launched by `fire run demo/ethernet/` with two virtio-net devices
on dgram netdevs:
  outer NIC: QEMU recv 127.0.0.1:5010, sends guest TX to 5011
  inner NIC: QEMU recv 127.0.0.1:5020, sends guest TX to 5021

Checked here, black-box from the host:
  * frames injected on outer appear on inner, payload-identical;
  * frames injected on inner appear on outer, payload-identical;
  * no frame comes back out of the NIC it went in on.
"""

import socket
import struct
import sys

HOST_MAC = bytes([0x02, 0x42, 0xac, 0x11, 0x00, 0x02])
FOREIGN_MAC = bytes([0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5])
COUNT = 4


def sock(recv_port):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", recv_port))
    s.settimeout(3.0)
    return s


def frame(side, i):
    # A raw frame with an experimental ethertype; the payload names the side
    # and the index, so each frame is distinguishable.
    payload = side + bytes([i]) + bytes(range(40))
    return FOREIGN_MAC + HOST_MAC + struct.pack(">H", 0x88b5) + payload


def collect(s, n):
    got = []
    try:
        while len(got) < n:
            data, _ = s.recvfrom(4096)
            got.append(data)
    except socket.timeout:
        pass
    return got


def main():
    outer = sock(5011)  # receives eth_outer TX
    inner = sock(5021)  # receives eth_inner TX
    qemu = {"outer": ("127.0.0.1", 5010), "inner": ("127.0.0.1", 5020)}
    rx = {"outer": outer, "inner": inner}
    fails = []

    for src, dst in [("outer", "inner"), ("inner", "outer")]:
        sent = [frame(src.encode(), i) for i in range(COUNT)]
        for f in sent:
            rx[src].sendto(f, qemu[src])
        got = collect(rx[dst], COUNT)
        matched = sum(1 for g in got if g in sent)
        print(f"{src} -> {dst}: injected {len(sent)}, received {len(got)}, "
              f"{matched} payload-identical")
        if matched != len(sent):
            fails.append(f"{src} -> {dst} count/content mismatch")
        # Anything back out of `src` that it sent is a reflection.
        back = collect(rx[src], 1)
        if any(b in sent for b in back):
            fails.append(f"{src} frame reflected back to {src}")
            print(f"{src}: REFLECTED")
        else:
            print(f"{src}: nothing reflected")

    print("RESULT:", "PASS" if not fails else "FAIL " + "; ".join(fails))
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
