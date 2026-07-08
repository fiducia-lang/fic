#include "sim.h"

#include <microkit.h>

#include "ethtype.h"
#include "util.h"

/* Loader-patched symbols from the generated simulate unit: channel ids
 * plus the outer-side regions simulate maps (same mapping names as
 * eth_outer's, patched per PD). */
extern uint64_t s2o;
extern uint64_t s2o2;
extern uintptr_t ring_buffer_vaddr;
extern uintptr_t packet_buffer_vaddr;
extern uintptr_t output_buffer_vaddr;

static const uint8_t remote_mac[6] = {0x02, 0x42, 0xac, 0x11, 0x00, 0x02};
static const uint8_t remote_ip[4] = {192, 168, 1, 50};
static const uint8_t foreign_mac[6] = {0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5};

static unsigned next_rbd;
static unsigned output_index;
static uint8_t packet_counter;

/* Baseline PRNG (simulate.c): LCG with the same constants and a fixed
 * seed — the baseline perturbs its seed with a link address, which is
 * not reproducible across builds, so the fixture pins the base value.
 * Classification thresholds match: <40 PING, <70 DATA, else FORWARD. */
static uint32_t seed = 0x12345678;

static uint32_t simple_rand(void)
{
    seed = seed * 1664525u + 1013904223u;
    return seed;
}

/* Build the common Eth+IPv4 prefix; returns the ip header pointer. */
static struct ip *frame_prefix(uint8_t *packet, const uint8_t *dst_mac, uint8_t protocol,
                               uint16_t ip_len)
{
    struct eth_header *hdr = (struct eth_header *)packet;
    set_mac(hdr->dest_mac, dst_mac);
    set_mac(hdr->src_mac, remote_mac);
    hdr->ethertype = swap16(ETHERTYPE_IPV4);

    struct ip *ip_hdr = (struct ip *)&hdr->payload[0];
    ip_hdr->ver_ihl = 0x45;
    ip_hdr->tos = 0;
    ip_hdr->len = swap16(ip_len);
    ip_hdr->ident = swap16((uint16_t)(1000 + packet_counter));
    ip_hdr->flags_frag = 0;
    ip_hdr->ttl = 64;
    ip_hdr->protocol = protocol;
    ip_hdr->checksum = 0;
    set_ip(ip_hdr->source_address, remote_ip);
    return ip_hdr;
}

/* An rbd-ring injection slot, or NULL (with the baseline's drop log)
 * when the descriptor is still owned by software. */
static uint8_t *rbd_slot(const char *kind)
{
    volatile struct rbd *rbd = (volatile struct rbd *)ring_buffer_vaddr;
    if (!(rbd[next_rbd].flags & (1u << 15))) {
        microkit_dbg_puts("SIMULATE: RX descriptor ");
        put8((uint8_t)next_rbd);
        microkit_dbg_puts(" not empty, dropping ");
        microkit_dbg_puts(kind);
        microkit_dbg_puts(" packet\n");
        return 0;
    }
    return (uint8_t *)(packet_buffer_vaddr + (uintptr_t)next_rbd * PACKET_BUFFER_SIZE);
}

static void inject_rbd(uint16_t frame_len)
{
    volatile struct rbd *rbd = (volatile struct rbd *)ring_buffer_vaddr;
    setup_rbd_entry(rbd, next_rbd, RBD_COUNT, frame_len);
    advance_buffer_index(&next_rbd, RBD_COUNT);
    microkit_notify((microkit_channel)s2o2);
}

/* ICMP echo request addressed to eth_outer — exercises the reply path. */
static void gen_ping(void)
{
    uint8_t *packet = rbd_slot("PING");
    if (!packet) {
        return;
    }
    struct ip *ip_hdr = frame_prefix(packet, fic_eth_mac, 1, 20 + 8);
    set_ip(ip_hdr->dest_address, fic_eth_ip);

    struct eth_header *hdr = (struct eth_header *)packet;
    struct icmp *icmp_hdr = (struct icmp *)(&hdr->payload[20]);
    icmp_hdr->type = 8; /* echo request */
    icmp_hdr->code = 0;
    icmp_hdr->rest_of_header = swap16(1);
    icmp_hdr->checksum = 0;
    icmp_hdr->checksum = cksum((uint8_t *)icmp_hdr, 8);

    microkit_dbg_puts("simulate: Generated PING packet #");
    put8(packet_counter);
    microkit_dbg_puts(" (ICMP echo request) t=");
    puthex64(now());
    microkit_dbg_puts("\n");
    inject_rbd(14 + 20 + 8);
}

/* Foreign-MAC frame — passes through the diode. */
static void gen_forward(void)
{
    uint8_t *packet = rbd_slot("FORWARD");
    if (!packet) {
        return;
    }
    struct ip *ip_hdr = frame_prefix(packet, foreign_mac, 17, 20 + 8 + 20);
    set_ip(ip_hdr->dest_address, remote_ip);

    struct eth_header *hdr = (struct eth_header *)packet;
    uint8_t *payload = &hdr->payload[28];
    for (unsigned i = 0; i < 20; i++) {
        payload[i] = (uint8_t)(0x40 + i);
    }

    microkit_dbg_puts("simulate: Generated FORWARD packet #");
    put8(packet_counter);
    microkit_dbg_puts(" for data diode forwarding t=");
    puthex64(now());
    microkit_dbg_puts("\n");
    inject_rbd(14 + 20 + 8 + 20);
}

/* UDP frame via the shared input ring (buffer_descriptor protocol) —
 * eth_outer transmits it out its own NIC. */
static void gen_data(void)
{
    volatile struct buffer_descriptor *bd =
        (volatile struct buffer_descriptor *)(output_buffer_vaddr +
                                              (uintptr_t)BUFFER_SIZE * output_index);
    if (bd->flags == 1) {
        microkit_dbg_puts("simulate: Output buffer full, dropping data packet\n");
        return;
    }
    uint8_t *packet = (uint8_t *)(output_buffer_vaddr + (uintptr_t)BUFFER_SIZE * output_index +
                                  DATA_OFFSET);
    struct ip *ip_hdr = frame_prefix(packet, fic_eth_mac, 17, 20 + 8 + 20);
    set_ip(ip_hdr->dest_address, fic_eth_ip);

    struct eth_header *hdr = (struct eth_header *)packet;
    uint8_t *payload = &hdr->payload[28];
    for (unsigned i = 0; i < 20; i++) {
        payload[i] = (uint8_t)(0x40 + i);
    }

    bd->data_length = 14 + 20 + 8 + 20;
    bd->flags = 1;
    advance_buffer_index(&output_index, BUFFER_MAX);

    microkit_dbg_puts("simulate: Generated DATA packet #");
    put8(packet_counter);
    microkit_dbg_puts(" (UDP via shared memory) t=");
    puthex64(now());
    microkit_dbg_puts("\n");
    microkit_notify((microkit_channel)s2o);
}

static void gen_packet(void)
{
    packet_counter++;
    uint32_t packet_type = simple_rand() % 100;
    microkit_dbg_puts("simulate: packet_type=");
    put8((uint8_t)packet_type);
    if (packet_type < 40) {
        microkit_dbg_puts(" -> PING\n");
        gen_ping();
    } else if (packet_type < 70) {
        microkit_dbg_puts(" -> DATA\n");
        gen_data();
    } else {
        microkit_dbg_puts(" -> FORWARD\n");
        gen_forward();
    }
}

void sim_gen(void)
{
    microkit_dbg_puts("simulate: traffic generator start\n");
    for (unsigned i = 0; i < 10; i++) {
        gen_packet();
    }
}
