/*
 * The echo client. sDDF's runs lwIP and echoes UDP and TCP; this one
 * answers ARP for its address, ICMP echo, and UDP on port 7, each reply
 * built from the request in a free tx buffer.
 */
#include <stddef.h>
#include <string.h>

#include <sddf/network/constants.h>

#include "client.h"
#include "echo.h"

#define ETH_HDR 14
#define ETHERTYPE_ARP 0x0806
#define ETHERTYPE_IPV4 0x0800
#define IP_ICMP 1
#define IP_UDP 17

static const uint8_t macs[CLIENTS][6] = CLIENT_MACS;
static const uint8_t ips[CLIENTS][4] = CLIENT_IPS;

static uint16_t be16(const uint8_t *p)
{
    return (uint16_t)(p[0] << 8 | p[1]);
}

static void put16(uint8_t *p, uint16_t v)
{
    p[0] = (uint8_t)(v >> 8);
    p[1] = (uint8_t)v;
}

static uint16_t checksum(const uint8_t *p, size_t n)
{
    uint32_t sum = 0;
    for (size_t i = 0; i + 1 < n; i += 2) {
        sum += be16(p + i);
    }
    if (n & 1) {
        sum += (uint32_t)p[n - 1] << 8;
    }
    while (sum >> 16) {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    return (uint16_t)~sum;
}

static bool mine(int64_t client, const uint8_t *ip)
{
    return memcmp(ip, ips[client], 4) == 0;
}

/* The IPv4 header's length, or 0 if the frame holds no whole IPv4 packet. */
static size_t ip_header(const uint8_t *f, uint16_t len)
{
    if (len < ETH_HDR + 20 || be16(f + 12) != ETHERTYPE_IPV4) {
        return 0;
    }
    size_t ihl = (size_t)(f[ETH_HDR] & 0xf) * 4;
    return ETH_HDR + ihl + 8 <= len ? ihl : 0;
}

struct Buf nth_rx(int64_t i)
{
    return (struct Buf) { .io_or_offset = (uint64_t)i * NET_BUFFER_SIZE };
}

/* The test's stall (inject.py): UDP to the echo port carrying "STALL" and a
 * count of millions spins the client that long, returning no buffer. */
static bool stall(const uint8_t *udp, size_t len)
{
    const uint8_t *data = udp + 8;
    if (len < 8 + 9 || memcmp(data, "STALL", 5) != 0) {
        return false;
    }
    uint32_t millions = (uint32_t)be16(data + 5) << 16 | be16(data + 7);
    for (volatile uint64_t i = 0; i < (uint64_t)millions * 1000000; i++) {
    }
    return true;
}

bool wants_reply(int64_t client, uintptr_t rx, struct Buf b)
{
    const uint8_t *f = (const uint8_t *)(rx + b.io_or_offset);
    if (b.len >= ETH_HDR + 28 && be16(f + 12) == ETHERTYPE_ARP) {
        const uint8_t *arp = f + ETH_HDR;
        return be16(arp + 6) == 1 && mine(client, arp + 24);
    }
    size_t ihl = ip_header(f, b.len);
    if (ihl == 0 || !mine(client, f + ETH_HDR + 16)) {
        return false;
    }
    const uint8_t *l4 = f + ETH_HDR + ihl;
    switch (f[ETH_HDR + 9]) {
    case IP_ICMP:
        return l4[0] == 8;
    case IP_UDP:
        return be16(l4 + 2) == ECHO_PORT && !stall(l4, b.len - ETH_HDR - ihl);
    default:
        return false;
    }
}

struct Buf build_reply(int64_t client, uintptr_t tx, struct Buf t, uintptr_t rx, struct Buf b)
{
    const uint8_t *my_mac = macs[client];
    const uint8_t *my_ip = ips[client];
    const uint8_t *req = (const uint8_t *)(rx + b.io_or_offset);
    uint8_t *f = (uint8_t *)(tx + t.io_or_offset);
    memcpy(f, req, b.len);
    memcpy(f, req + 6, 6);
    memcpy(f + 6, my_mac, 6);
    t.len = b.len;

    if (be16(f + 12) == ETHERTYPE_ARP) {
        uint8_t *arp = f + ETH_HDR;
        put16(arp + 6, 2);
        memcpy(arp + 18, req + ETH_HDR + 8, 10);
        memcpy(arp + 8, my_mac, 6);
        memcpy(arp + 14, my_ip, 4);
        return t;
    }

    uint8_t *ip = f + ETH_HDR;
    size_t ihl = (size_t)(ip[0] & 0xf) * 4;
    memcpy(ip + 16, req + ETH_HDR + 12, 4);
    memcpy(ip + 12, my_ip, 4);
    uint8_t *l4 = ip + ihl;
    if (ip[9] == IP_ICMP) {
        size_t n = be16(ip + 2) - ihl;
        l4[0] = 0;
        put16(l4 + 2, 0);
        put16(l4 + 2, checksum(l4, n));
    } else {
        /* Swapped ports and addresses leave the UDP checksum as it was. */
        memcpy(l4, req + ETH_HDR + ihl + 2, 2);
        memcpy(l4 + 2, req + ETH_HDR + ihl, 2);
    }
    return t;
}
