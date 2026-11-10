#!/usr/bin/env python3
"""Host side of the echo server: drives frames into its NIC over the QEMU
dgram netdev in fire.toml (QEMU receives on 5030, sends the guest's TX to
5031) and checks the replies, for each of the two clients.

  * ARP for a client's IP, broadcast to both clients, gets one reply, from
    that client's MAC.
  * An ICMP echo request gets the echo reply, payload-identical.
  * A UDP datagram to port 7 comes back, ports and addresses swapped.
  * A frame for another MAC, a ping to another IP, and a ping to one
    client's MAC with the other's IP get nothing.
  * A burst of datagrams split across both clients, several times the 64
    buffers in each pool, all come back from the right client.
  * More broadcast ARPs than the driver has rx buffers are all answered: a
    broadcast buffer returns to the driver once both copiers free it.
  * Isolation: while client 0 stalls (a STALL datagram makes it spin), a
    flood of frames for it, more than the shared rx pool, is dropped by its
    copier once its free buffers run out, and client 1 still answers.
"""

import socket
import struct
import sys
import time

CLIENTS = [
    (bytes([0x52, 0x54, 0x01, 0x00, 0x00, 0x10]), bytes([10, 0, 7, 10])),
    (bytes([0x52, 0x54, 0x01, 0x00, 0x00, 0x11]), bytes([10, 0, 7, 11])),
]
HOST_MAC = bytes([0x02, 0x42, 0xac, 0x11, 0x00, 0x02])
HOST_IP = bytes([10, 0, 7, 1])
OTHER_MAC = bytes([0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5])
QEMU = ("127.0.0.1", 5030)
BURST = 300
STALL_MILLIONS = 600   # about 6.5 s of spinning under QEMU
FLOOD = 1500           # frames for the stalled client: more than its pool and the rx pool
BROADCASTS = 100
NUM_BUFFERS = 512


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


def requests(mac, ip):
    return [
        ("arp", eth(b"\xff" * 6, HOST_MAC, 0x0806, arp(1, HOST_MAC, HOST_IP, bytes(6), ip)),
         lambda f: f == eth(HOST_MAC, mac, 0x0806, arp(2, mac, ip, HOST_MAC, HOST_IP))),
        ("ping", eth(mac, HOST_MAC, 0x0800, ipv4(1, HOST_IP, ip, icmp_echo(8))),
         lambda f: f[:14] == eth(HOST_MAC, mac, 0x0800, b"")
         and f[14 + 12:14 + 20] == ip + HOST_IP
         and f[34:] == icmp_echo(0)),
        ("udp", eth(mac, HOST_MAC, 0x0800, ipv4(17, HOST_IP, ip, udp(40000, 7, UDP_DATA))),
         lambda f: f[:14] == eth(HOST_MAC, mac, 0x0800, b"")
         and f[14 + 12:14 + 20] == ip + HOST_IP
         and f[34:] == udp(7, 40000, UDP_DATA)),
    ]


def silent():
    (mac0, _), (_, ip1) = CLIENTS
    return [
        ("other MAC", eth(OTHER_MAC, HOST_MAC, 0x0800, ipv4(1, HOST_IP, ip1, icmp_echo(8)))),
        ("other IP", eth(mac0, HOST_MAC, 0x0800, ipv4(1, HOST_IP, bytes([10, 0, 7, 99]), icmp_echo(8)))),
        ("client 0's MAC, client 1's IP", eth(mac0, HOST_MAC, 0x0800, ipv4(1, HOST_IP, ip1, icmp_echo(8)))),
    ]


def exchange(s, name, request, ok):
    """Send `request` three times; each must get one reply passing `ok`."""
    for _ in range(3):
        s.sendto(request, QEMU)
        try:
            reply, _ = s.recvfrom(4096)
        except socket.timeout:
            print(f"{name}: no reply")
            return False
        if not ok(reply):
            print(f"{name}: wrong reply {reply.hex()}")
            return False
    print(f"{name}: 3 replies")
    return True


def stalled(s, fails):
    """Stall client 0, flood it, check client 1 answers meanwhile."""
    (mac0, ip0), (mac1, ip1) = CLIENTS
    stall = udp(40000, 7, b"STALL" + STALL_MILLIONS.to_bytes(4, "big"))
    s.sendto(eth(mac0, HOST_MAC, 0x0800, ipv4(17, HOST_IP, ip0, stall)), QEMU)
    time.sleep(0.3)
    for n in range(FLOOD):
        payload = b"F" + n.to_bytes(4, "big")
        s.sendto(eth(mac0, HOST_MAC, 0x0800, ipv4(17, HOST_IP, ip0, udp(42000, 7, payload))), QEMU)
    time.sleep(0.5)
    ping = eth(mac1, HOST_MAC, 0x0800, ipv4(1, HOST_IP, ip1, icmp_echo(8)))
    answered = 0
    s.settimeout(1.0)
    for _ in range(3):
        s.sendto(ping, QEMU)
        deadline = time.time() + 1.0
        while time.time() < deadline:
            try:
                reply, _ = s.recvfrom(4096)
            except socket.timeout:
                break
            if reply[6:12] == mac1 and reply[34:] == icmp_echo(0):
                answered += 1
                break
    echoed = 0
    s.settimeout(15.0)  # client 0 resumes when its stall ends
    try:
        while True:
            reply, _ = s.recvfrom(4096)
            s.settimeout(3.0)
            if reply[6:12] == mac0 and reply[42:43] == b"F":
                echoed += 1
    except socket.timeout:
        pass
    print(f"stall: client 1 answered {answered} of 3 pings while client 0 stalled; "
          f"client 0 echoed {echoed} of {FLOOD} afterwards, its copier dropped the rest")
    if answered != 3 or not 0 < echoed <= NUM_BUFFERS:
        fails.append("stall")


def main():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 5031))
    s.settimeout(3.0)
    fails = []
    for n, (mac, ip) in enumerate(CLIENTS):
        for kind, request, ok in requests(mac, ip):
            if not exchange(s, f"client {n} {kind}", request, ok):
                fails.append(f"client {n} {kind}")
    try:
        extra, _ = s.recvfrom(4096)
        print(f"an extra reply {extra.hex()}")
        fails.append("extra reply")
    except socket.timeout:
        pass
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
    burst = []
    for n in range(BURST):
        mac, ip = CLIENTS[n % 2]
        burst.append(eth(mac, HOST_MAC, 0x0800,
                         ipv4(17, HOST_IP, ip, udp(41000 + n, 7, n.to_bytes(4, "big")))))
    for frame in burst:
        s.sendto(frame, QEMU)
    got = set()
    try:
        while len(got) < BURST:
            reply, _ = s.recvfrom(4096)
            n = int.from_bytes(reply[42:46], "big")
            if reply[6:12] == CLIENTS[n % 2][0]:
                got.add(n)
    except socket.timeout:
        pass
    print(f"burst: {len(got)} of {BURST} echoed")
    if len(got) != BURST:
        fails.append("burst")
    answered = 0
    for n in range(BROADCASTS):
        mac, ip = CLIENTS[n % 2]
        s.sendto(eth(b"\xff" * 6, HOST_MAC, 0x0806, arp(1, HOST_MAC, HOST_IP, bytes(6), ip)), QEMU)
        try:
            reply, _ = s.recvfrom(4096)
            answered += reply[6:12] == mac
        except socket.timeout:
            break
    print(f"broadcast: {answered} of {BROADCASTS} ARPs answered by their owner")
    if answered != BROADCASTS:
        fails.append("broadcast")
    stalled(s, fails)
    print("RESULT:", "PASS" if not fails else "FAIL " + ", ".join(fails))
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
