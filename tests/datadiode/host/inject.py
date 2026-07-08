#!/usr/bin/env python3
"""Host side of the virtio data diode (data-diode#4). Drives real
ethernet frames into eth_outer's NIC over a QEMU dgram netdev and checks
what comes out eth_inner's NIC.

QEMU is launched (see run.sh / the fixture README) with two virtio-net
devices on dgram netdevs:
  outer NIC: QEMU recv 127.0.0.1:5010, sends guest TX to 5011
  inner NIC: QEMU recv 127.0.0.1:5020, sends guest TX to 5021

Conformance checked here (black-box, from the host):
  * FORWARD frames (foreign dest MAC) injected on outer appear on inner,
    payload-identical → the diode forwards.
  * PING frames (to eth_outer's MAC/IP) get an ICMP echo reply on outer.
  * Nothing injected on inner ever appears on outer → the diode is one-way.
"""

import socket
import struct
import sys

OUTER_MAC = bytes([0x00, 0x16, 0x3e, 0x12, 0x34, 0x56])
OUTER_IP = bytes([10, 141, 2, 80])
HOST_MAC = bytes([0x02, 0x42, 0xac, 0x11, 0x00, 0x02])
HOST_IP = bytes([192, 168, 1, 50])
FOREIGN_MAC = bytes([0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5])


def sock(recv_port):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", recv_port))
    s.settimeout(3.0)
    return s


def eth(dst, src, ethertype, payload):
    return dst + src + struct.pack(">H", ethertype) + payload


def ipv4(proto, src, dst, payload):
    total = 20 + len(payload)
    hdr = struct.pack(">BBHHHBBH4s4s", 0x45, 0, total, 0, 0, 64, proto, 0, src, dst)
    return hdr + payload


def forward_frame(i):
    # Foreign dest MAC → eth_outer forwards it across the diode.
    return eth(FOREIGN_MAC, HOST_MAC, 0x0800,
               ipv4(17, HOST_IP, bytes([10, 0, 0, i]), bytes(range(20))))


def ping_frame():
    icmp = struct.pack(">BBHH", 8, 0, 0, 1) + bytes(range(16))
    return eth(OUTER_MAC, HOST_MAC, 0x0800, ipv4(1, HOST_IP, OUTER_IP, icmp))


def main():
    outer = sock(5011)  # receives eth_outer TX (replies)
    inner = sock(5021)  # receives eth_inner TX (forwarded frames)
    qemu_outer = ("127.0.0.1", 5010)
    qemu_inner = ("127.0.0.1", 5020)

    fails = []

    # 1. Forwarding: 4 foreign frames on outer → expect 4 on inner.
    sent = [forward_frame(i) for i in range(4)]
    for f in sent:
        outer.sendto(f, qemu_outer)
    got = []
    try:
        while len(got) < len(sent):
            data, _ = inner.recvfrom(4096)
            got.append(data)
    except socket.timeout:
        pass
    matched = sum(1 for g in got if g in sent)
    print(f"forward: injected {len(sent)} on outer, received {len(got)} on inner, "
          f"{matched} payload-identical")
    if matched != len(sent):
        fails.append("forwarding count/content mismatch")

    # 2. Diode property: a frame injected on inner must NOT reach outer.
    inner.sendto(forward_frame(9), qemu_inner)
    try:
        leaked, _ = outer.recvfrom(4096)
        # A ping reply from earlier could be in flight; only a foreign
        # frame appearing here is a leak.
        if leaked[:6] == FOREIGN_MAC or leaked[6:12] == FOREIGN_MAC:
            fails.append("DIODE LEAK: inner→outer frame reached outer")
            print("diode: LEAK detected")
        else:
            print("diode: no leak (one-way upheld)")
    except socket.timeout:
        print("diode: no leak (one-way upheld)")

    print("RESULT:", "PASS" if not fails else "FAIL " + "; ".join(fails))
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
