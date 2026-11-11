#include "eth.h"

#include "util.h"
#include "virtio_net.h"

/* filib's, which a PD links in place of a libc. The contract is assumed:
 * its body is not this project's to prove. */
/*@ requires \valid((char *)dst + (0 .. n - 1));
    requires \valid_read((const char *)src + (0 .. n - 1));
    requires \separated((char *)dst + (0 .. n - 1), (const char *)src + (0 .. n - 1));
    assigns ((char *)dst)[0 .. n - 1] \from ((const char *)src)[0 .. n - 1];
    assigns \result \from dst;
    ensures \result == dst; */
void *memcpy(void *dst, const void *src, size_t n);

#define ETHERTYPE_IPV4 0x0800
#define ETHERTYPE_ARP 0x0806

#define PACKED __attribute__((packed))

struct eth_header {
    uint8_t dest_mac[6];
    uint8_t src_mac[6];
    uint16_t ethertype;
    uint8_t payload[];
} PACKED;

struct arp {
    uint16_t htype;
    uint16_t ptype;
    uint8_t hlen;
    uint8_t plen;
    uint16_t oper;
    uint8_t sha[6];
    uint8_t spa[4];
    uint8_t tha[6];
    uint8_t tpa[4];
} PACKED;

struct ip {
    uint8_t ver_ihl;
    uint8_t tos;
    uint16_t len;
    uint16_t ident;
    uint16_t flags_frag;
    uint8_t ttl;
    uint8_t protocol;
    uint16_t checksum;
    uint8_t source_address[4];
    uint8_t dest_address[4];
} PACKED;

struct icmp {
    uint8_t type;
    uint8_t code;
    uint16_t checksum;
    uint16_t rest_of_header;
} PACKED;

extern uintptr_t vwin_vaddr;
extern uintptr_t dma_vaddr;

static uint8_t cur[VIRTIO_NET_BUF_SIZE];
static uint16_t cur_len;
static int cur_kind;

static uint8_t scratch[VIRTIO_NET_BUF_SIZE];

static const uint8_t broadcast_mac[6] = {0xff, 0xff, 0xff, 0xff, 0xff, 0xff};

int64_t eth_setup(int nth, uintptr_t dma_paddr)
{
    return virtio_net_up(vwin_vaddr, (unsigned)nth, dma_vaddr, dma_paddr);
}

void eth_clear_irq(void)
{
    virtio_net_ack();
}

int64_t eth_poll(void)
{
    if (!virtio_net_rx(cur, &cur_len)) {
        cur_kind = 0;
        return 0;
    }
    cur_kind = 0;
    if (cur_len >= sizeof(struct eth_header)) {
        /* The header by its bytes, not through `struct eth_header`: the
         * destination MAC is the first six, the ethertype bytes 12 and 13,
         * big-endian. A cast of `cur` is what WP cannot follow. */
        uint32_t ethertype = ((uint32_t)cur[12] << 8) | cur[13];
        if (!(mac_match(cur, fic_eth_mac) || mac_match(cur, broadcast_mac))) {
            cur_kind = 1;
        } else if (ethertype == ETHERTYPE_ARP) {
            cur_kind = 2;
        } else if (ethertype == ETHERTYPE_IPV4) {
            cur_kind = 3;
        }
    }
    return 1;
}

int64_t eth_pkt_kind(void)
{
    /* cur_kind is one of 0..3; the test lets WP see it. */
    if (cur_kind < 0 || cur_kind > 3) {
        return 0;
    }
    return cur_kind;
}

struct Frame eth_frame(uint8_t origin)
{
    struct Frame f;
    f.len = cur_len <= sizeof(f.data) ? cur_len : (uint16_t)sizeof(f.data);
    f.origin = origin;
    memcpy(f.data, cur, f.len);
    return f;
}

uint16_t eth_make_reply(void)
{
    uint16_t len = cur_len;
    struct eth_header *hdr = (struct eth_header *)cur;
    memcpy(scratch, cur, len);

    struct eth_header *reply = (struct eth_header *)scratch;
    set_mac(reply->dest_mac, hdr->src_mac);
    set_mac(reply->src_mac, fic_eth_mac);

    if (swap16(reply->ethertype) == ETHERTYPE_ARP) {
        struct arp *a = (struct arp *)&reply->payload[0];
        a->oper = swap16(2);
        set_mac(a->tha, a->sha);
        set_ip(a->tpa, a->spa);
        set_mac(a->sha, fic_eth_mac);
        set_ip(a->spa, fic_eth_ip);
    } else {
        struct ip *ip_hdr = (struct ip *)&reply->payload[0];
        uint8_t header_len = (uint8_t)((ip_hdr->ver_ihl & 0xf) * 4);
        if (ip_hdr->protocol == 1) {
            struct icmp *icmp_hdr = (struct icmp *)(&reply->payload[header_len]);
            set_ip(ip_hdr->dest_address, ip_hdr->source_address);
            set_ip(ip_hdr->source_address, fic_eth_ip);
            icmp_hdr->type = 0; /* echo reply */
            icmp_hdr->checksum = 0;
            icmp_hdr->checksum =
                cksum((uint8_t *)icmp_hdr, (size_t)(swap16(ip_hdr->len) - header_len));
        }
    }
    return len;
}

void eth_send_frame(uint16_t len)
{
    if (len > sizeof(scratch)) {
        len = (uint16_t)sizeof(scratch);
    }
    virtio_net_tx(scratch, len);
}

void eth_send_frame_value(struct Frame f)
{
    /* `f.len` is the sender's word, from the other side of the diode. */
    uint16_t len = f.len <= sizeof(f.data) ? f.len : (uint16_t)sizeof(f.data);
    virtio_net_tx(f.data, len);
}
