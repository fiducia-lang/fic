#include "ethtype.h"
#include <util.h>
#include <microkit.h>

/* Constant definitions - MAC and IP addresses */
const uint8_t outer_mac[6] = {0x00, 0x16, 0x3e, 0x12, 0x34, 0x56};
const uint8_t inner_mac[6] = {0x00, 0x16, 0x3e, 0xab, 0xcd, 0xef};
const uint8_t outer_ip[4] = {10, 141, 2, 80};
const uint8_t inner_ip[4] = {10, 141, 2, 81};

volatile uint64_t *shared_counter = (uint64_t *)(uintptr_t)0x1600000;
volatile uint32_t *eth_raw = (uint32_t *)(uintptr_t)0x2000000;

void dump_reg(const char *name, uint32_t val)
{
    char buffer[8 + 3 + 1];
    buffer[0] = '0';
    buffer[1] = 'x';
    buffer[8 + 3 - 1] = 0;
    for (unsigned i = 8 + 1 + 1; i > 1; i--)
    {
        if (i == 6)
        {
            buffer[i] = '_';
        }
        else
        {
            buffer[i] = hexchar(val & 0xf);
            val >>= 4;
        }
    }
    microkit_dbg_puts(name);
    // unsigned int l = 10 - slen(name);
    // for (unsigned i = 0; i < l; i++) {
    //     microkit_dbg_putc(' ');
    // }
    microkit_dbg_puts(": ");
    microkit_dbg_puts(buffer);
    microkit_dbg_puts("\n");
}

void dump_eth(const char *name, unsigned int x)
{
    dump_reg(name, eth_raw[x / 4]);
}

uint16_t swap16(uint16_t v)
{
    return ((v & 0xff) << 8) | (v >> 8);
}

bool ip_match(uint8_t *a, uint8_t *b)
{
    return (
        (a[0] == b[0]) &&
        (a[1] == b[1]) &&
        (a[2] == b[2]) &&
        (a[3] == b[3]));
}

void set_mac(uint8_t *dst, const uint8_t *src)
{
    for (unsigned i = 0; i < 6; i++)
    {
        dst[i] = src[i];
    }
}

void set_ip(uint8_t *dst, const uint8_t *src)
{
    for (unsigned i = 0; i < 4; i++)
    {
        dst[i] = src[i];
    }
}

char * ethertype_to_str(uint16_t ethertype)
{
    switch (ethertype)
    {
    case ETHERTYPE_IPV4:
        return "IPv4";
    case ETHERTYPE_ARP:
        return "ARP";
    case ETHERTYPE_WOL:
        return "Wake-on-LAN";
    case ETHERTYPE_RARP:
        return "Reverse-ARP";
    case ETHERTYPE_IPV6:
        return "IPv6";
    }
    return "<unknown ether type>";
}

uint16_t cksum(uint8_t *d, size_t len)
{
    uint32_t sum = 0; /* assume 32 bit long, 16 bit short */

    while (len > 1)
    {
        sum += *((uint16_t *)d);
        d += 2;
        len -= 2;
    }

    if (len > 0)
    { /* take care of left over byte */
        sum += (uint16_t)*d;
    }

    while (sum >> 16)
    {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }

    return ~sum;
}

void get_mac_addr(volatile struct regs *reg, uint8_t *mac)
{
    // Set unique MAC addresses for known components
    if (mycmp(microkit_name, "eth_outer") == 0) {
        set_mac(mac, outer_mac); // Use outer_mac constant
    } else if (mycmp(microkit_name, "eth_inner") == 0) {
        set_mac(mac, inner_mac); // Use inner_mac constant
    } else {
        // Original hardware reading logic for other components
        uint32_t l, h;
        l = reg->paddr1;
        h = reg->paddr2;

        mac[0] = l >> 24;
        mac[1] = l >> 16 & 0xff;
        mac[2] = l >> 8 & 0xff;
        mac[3] = l & 0xff;
        mac[4] = h >> 24;
        mac[5] = h >> 16 & 0xff;
    }
}

int mac_match(uint8_t *m1, uint8_t *m2)
{
    return (
        (m1[0] == m2[0]) &&
        (m1[1] == m2[1]) &&
        (m1[2] == m2[2]) &&
        (m1[3] == m2[3]) &&
        (m1[4] == m2[4]) &&
        (m1[5] == m2[5]));
}

void dump_mac(uint8_t *mac)
{
    for (unsigned i = 0; i < 6; i++)
    {
        microkit_dbg_putc(hexchar((mac[i] >> 4) & 0xf));
        microkit_dbg_putc(hexchar(mac[i] & 0xf));
        if (i < 5)
        {
            microkit_dbg_putc(':');
        }
    }
}

void get_ip_addr(uint8_t *ip)
{
    if (mycmp(microkit_name, "eth_outer") == 0) {
        set_ip(ip, outer_ip); // Use outer_ip constant
    } else if (mycmp(microkit_name, "eth_inner") == 0) {
        set_ip(ip, inner_ip); // Use inner_ip constant
    } else {
        // Default IP for unknown components
        ip[0] = 10; ip[1] = 141; ip[2] = 2; ip[3] = 100;
    }
}

void dump_ip(uint8_t *ip)
{
    for (unsigned i = 0; i < 4; i++)
    {
        put8(ip[i]);
        if (i < 3)
        {
            microkit_dbg_putc('.');
        }
    }
}

void setup_icmp_header(struct icmp *icmp, uint8_t type, uint8_t code, uint16_t id)
{
    icmp->type = type;
    icmp->code = code;
    icmp->checksum = 0;
    icmp->rest_of_header = swap16(id);
}

void fill_test_data(uint8_t *data, uint16_t len, uint8_t pattern_base)
{
    for (int i = 0; i < len; i++) {
        if (pattern_base == 0x40) {
            data[i] = 0x40 + (i % 26); /* Pattern: @ABCDEFGH... */
        } else if (pattern_base == 0x50) {
            data[i] = 0x50 + (i % 10); /* Pattern: PQRSTUVWXY... */
        } else {
            data[i] = pattern_base + (i % 16); /* Generic pattern */
        }
    }
}

void advance_buffer_index(unsigned *index, unsigned max_count)
{
    (*index)++;
    if (*index >= max_count) {
        *index = 0;
    }
}

void setup_eth_header(struct eth_header *eth, const uint8_t *dest_mac, const uint8_t *src_mac)
{
    set_mac(eth->dest_mac, dest_mac);
    set_mac(eth->src_mac, src_mac);
    eth->ethertype = swap16(ETHERTYPE_IPV4);
}

void setup_ip_header(struct ip *ip_hdr, uint8_t protocol, uint16_t total_len, const uint8_t *src_ip, const uint8_t *dest_ip)
{
    ip_hdr->ver_ihl = 0x45;  /* Version 4, header length 20 bytes */
    ip_hdr->tos = 0;
    ip_hdr->len = swap16(total_len);
    ip_hdr->ident = 0; /* Will be set by caller if needed */
    ip_hdr->flags_frag = 0;
    ip_hdr->ttl = 64;
    ip_hdr->protocol = protocol;
    set_ip(ip_hdr->source_address, src_ip);
    set_ip(ip_hdr->dest_address, dest_ip);
    ip_hdr->checksum = cksum((uint8_t *)ip_hdr, 20);
}

void setup_udp_header(uint8_t *udp_start, uint16_t src_port, uint16_t dst_port, uint16_t length)
{
    uint16_t *udp_src_port = (uint16_t *)udp_start;
    uint16_t *udp_dst_port = (uint16_t *)(udp_start + 2);
    uint16_t *udp_length = (uint16_t *)(udp_start + 4);
    uint16_t *udp_checksum = (uint16_t *)(udp_start + 6);

    *udp_src_port = swap16(src_port);
    *udp_dst_port = swap16(dst_port);
    *udp_length = swap16(length);
    *udp_checksum = 0; /* Skip UDP checksum for simplicity */
}

void setup_rbd_entry(volatile struct rbd *rbd, unsigned index, unsigned max_count, uint16_t packet_length)
{
    /* Update receive buffer descriptor - simulate hardware reception */
    rbd[index].data_length = packet_length;
    rbd[index].flags = 0; /* Clear empty bit - packet ready for processing */
    if (index == max_count - 1) {
        rbd[index].flags |= (1 << 13); /* Set wrap bit for last buffer */
    }
}