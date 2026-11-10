#!/usr/bin/env python3
"""Host side of the echo server: drives frames into its NIC over the QEMU
dgram netdev in fire.toml (QEMU receives on 5030, sends the guest's TX to
5031) and checks the replies.

  * ARP for the client's IP gets a reply naming the client's MAC.
  * An ICMP echo request gets the echo reply, payload-identical.
  * A UDP datagram to port 7 comes back, ports and addresses swapped.
  * A frame for another MAC, and a ping to another IP, get nothing.
  * A burst of datagrams, several times the 64 buffers in each pool, all
    come back: every buffer is returned and reused.
"""

import socket
import struct
import sys

CLIENT_MAC = bytes([0x52, 0x54, 0x01, 0x00, 0x00, 0x10])
CLIENT_IP = bytes([10, 0, 7, 10])
HOST_MAC = bytes([0x02, 0x42, 0xac, 0x11, 0x00, 0x02])
HOST_IP = bytes([10, 0, 7, 1])
OTHER_MAC = bytes([0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5])
QEMU = ("127.0.0.1", 5030)
BURST = 300


def cksum(data):
    if len(data) % 2:
        data += b"\0"
    s = sum(struct.unpack(f">{len(data) // 2}H", data))
    while s >> 16:
        s = (s & 0xFFFF) + (s >> 16)
    return ~s & 0xFFFF


def eth(dst, src, ethertype, payload):
    return dst + src + struct.pack(">H", ethertype) + payload


def ipv4(proto, src, dst, payload):
    hdr = struct.pack(">BBHHHBBH4s4s", 0x45, 0, 20 + len(payload), 0, 0, 64, proto, 0, src, dst)
    return hdr[:10] + struct.pack(">H", cksum(hdr)) + hdr[12:] + payload


def arp(oper, sha, spa, tha, tpa):
    return struct.pack(">HHBBH6s4s6s4s", 1, 0x0800, 6, 4, oper, sha, spa, tha, tpa)


PING_DATA = bytes(range(32))


def icmp_echo(kind):
    body = struct.pack(">BBHHH", kind, 0, 0, 0x4242, 7) + PING_DATA
    return body[:2] + struct.pack(">H", cksum(body)) + body[4:]


UDP_DATA = b"hello from the host, echo me"


def udp(sport, dport, data):
    return struct.pack(">HHHH", sport, dport, 8 + len(data), 0) + data


def requests():
    return [
        ("arp", eth(b"\xff" * 6, HOST_MAC, 0x0806, arp(1, HOST_MAC, HOST_IP, bytes(6), CLIENT_IP)),
         lambda f: f == eth(HOST_MAC, CLIENT_MAC, 0x0806, arp(2, CLIENT_MAC, CLIENT_IP, HOST_MAC, HOST_IP))),
        ("ping", eth(CLIENT_MAC, HOST_MAC, 0x0800, ipv4(1, HOST_IP, CLIENT_IP, icmp_echo(8))),
         lambda f: f[:14] == eth(HOST_MAC, CLIENT_MAC, 0x0800, b"")
         and f[14 + 12:14 + 20] == CLIENT_IP + HOST_IP
         and f[34:] == icmp_echo(0)),
        ("udp", eth(CLIENT_MAC, HOST_MAC, 0x0800, ipv4(17, HOST_IP, CLIENT_IP, udp(40000, 7, UDP_DATA))),
         lambda f: f[:14] == eth(HOST_MAC, CLIENT_MAC, 0x0800, b"")
         and f[14 + 12:14 + 20] == CLIENT_IP + HOST_IP
         and f[34:] == udp(7, 40000, UDP_DATA)),
    ]


def silent():
    return [
        ("other MAC", eth(OTHER_MAC, HOST_MAC, 0x0800, ipv4(1, HOST_IP, CLIENT_IP, icmp_echo(8)))),
        ("other IP", eth(CLIENT_MAC, HOST_MAC, 0x0800, ipv4(1, HOST_IP, bytes([10, 0, 7, 99]), icmp_echo(8)))),
    ]


def main():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 5031))
    s.settimeout(3.0)
    fails = []
    for name, request, ok in requests():
        for _ in range(3):
            s.sendto(request, QEMU)
            try:
                reply, _ = s.recvfrom(4096)
            except socket.timeout:
                print(f"{name}: no reply")
                fails.append(name)
                break
            if not ok(reply):
                print(f"{name}: wrong reply {reply.hex()}")
                fails.append(name)
                break
        else:
            print(f"{name}: 3 replies")
    s.settimeout(1.0)
    for name, frame in silent():
        s.sendto(frame, QEMU)
        try:
            reply, _ = s.recvfrom(4096)
            print(f"{name}: unexpected reply {reply.hex()}")
            fails.append(name)
        except socket.timeout:
            print(f"{name}: no reply, as expected")
    s.settimeout(3.0)
    burst = [eth(CLIENT_MAC, HOST_MAC, 0x0800,
                 ipv4(17, HOST_IP, CLIENT_IP, udp(41000 + n, 7, n.to_bytes(4, "big"))))
             for n in range(BURST)]
    for frame in burst:
        s.sendto(frame, QEMU)
    got = set()
    try:
        while len(got) < BURST:
            reply, _ = s.recvfrom(4096)
            got.add(int.from_bytes(reply[42:46], "big"))
    except socket.timeout:
        pass
    print(f"burst: {len(got)} of {BURST} echoed")
    if len(got) != BURST:
        fails.append("burst")
    print("RESULT:", "PASS" if not fails else "FAIL " + ", ".join(fails))
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
