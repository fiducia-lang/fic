#include "eth.h"

#include <microkit.h>

#include "channel.h"
#include "util.h"

/* Loader-patched mapping symbols. `_vaddr`/`_size` are defined by the
 * generated PD unit; `_paddr` candidates are patched only if declared,
 * so the driver defines them here (both eth PDs use the same mapping
 * names, patched per PD). */
extern uintptr_t ring_buffer_vaddr;
extern uintptr_t packet_buffer_vaddr;
extern uintptr_t eth_register_vaddr;
/* eth_outer's shared input ring (simulate → eth_outer; weak: eth_inner
 * maps output_buffer instead and never calls eth_send_input). */
extern uintptr_t input_buffer_vaddr __attribute__((weak));
uintptr_t ring_buffer_paddr;
uintptr_t packet_buffer_paddr;

static volatile struct regs *eth;
static volatile struct rbd *rbd;
static volatile struct tbd *tbd;
static unsigned rbd_index;
static unsigned input_index;
static unsigned tbd_index;

static uint8_t mac[6];
static uint8_t my_ip[4];
static const uint8_t broadcast_mac[6] = {0xff, 0xff, 0xff, 0xff, 0xff, 0xff};

/* Scratch frame for ARP/ping replies. */
static uint8_t temp_pkt[PACKET_BUFFER_SIZE] __attribute__((aligned(64)));

static volatile void *rx_packet(void)
{
    return (volatile void *)(packet_buffer_vaddr + (uintptr_t)rbd_index * PACKET_BUFFER_SIZE);
}

void eth_setup(void)
{
    eth = (volatile struct regs *)eth_register_vaddr;
    rbd = (volatile struct rbd *)ring_buffer_vaddr;
    tbd = (volatile struct tbd *)(ring_buffer_vaddr + sizeof(struct rbd) * RBD_COUNT);

    set_mac(mac, fic_eth_mac);
    set_ip(my_ip, fic_eth_ip);

    for (unsigned i = 0; i < RBD_COUNT; i++) {
        rbd[i].data_length = 0;
        rbd[i].flags = (uint16_t)(1u << 15); /* empty */
        rbd[i].addr = (uint32_t)(packet_buffer_paddr + (uintptr_t)i * PACKET_BUFFER_SIZE);
    }
    rbd[RBD_COUNT - 1].flags |= (1 << 13); /* wrap */

    for (unsigned i = 0; i < TBD_COUNT; i++) {
        tbd[i].data_length = 0;
        tbd[i].flags = 0;
        tbd[i].addr =
            (uint32_t)(packet_buffer_paddr + (uintptr_t)(RBD_COUNT + i) * PACKET_BUFFER_SIZE);
    }
    tbd[TBD_COUNT - 1].flags |= (1 << 13); /* wrap */

    eth->eir = eth->eir;      /* write-1-to-clear pending interrupts */
    eth->eimr = 0xffffffffUL; /* unmask */
    eth->erdsr = (uint32_t)ring_buffer_paddr;
    eth->etdsr = (uint32_t)(ring_buffer_paddr + sizeof(struct rbd) * RBD_COUNT);
    eth->emrbr = 1536;
    eth->ecr |= (1 << 8) | (1 << 5);
    eth->rcr = 0x05f20064 | (1 << 3); /* promiscuous */
    eth->tcr = (1 << 2);              /* full duplex */
    eth->ecr |= 2;                    /* enable */
    eth->rdar = (1 << 24);            /* start receive engine */

    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": eth init complete\n");
}

static uint32_t eir_snapshot;

void eth_clear_irq(void)
{
    eir_snapshot = eth->eir;
    eth->eir = eir_snapshot; /* write-1-to-clear */
}

bool eth_rx_pending(void)
{
    return (eir_snapshot & (1u << 25)) != 0;
}

uint16_t eth_rx_flags(void)
{
    return rbd[rbd_index].flags;
}

uint16_t eth_rx_len(void)
{
    return rbd[rbd_index].data_length;
}

int eth_pkt_kind(void)
{
    uint16_t len = rbd[rbd_index].data_length;
    if (len == 0) {
        return 0;
    }
    volatile struct eth_header *hdr = rx_packet();
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": Packet received len=");
    puthex16(len);
    microkit_dbg_puts(" ethertype=");
    puthex16(swap16(hdr->ethertype));
    microkit_dbg_puts("\n");
    /* Not addressed to us (nor broadcast): passes through the diode. */
    if (!(mac_match((const uint8_t *)hdr->dest_mac, mac) ||
          mac_match((const uint8_t *)hdr->dest_mac, broadcast_mac))) {
        return 1;
    }
    uint16_t ethertype = swap16(hdr->ethertype);
    if (ethertype == ETHERTYPE_ARP) {
        return 2;
    }
    if (ethertype == ETHERTYPE_IPV4) {
        return 3;
    }
    return 0;
}

void eth_restart(void)
{
    eth->rdar = (1 << 24);
}

void eth_hang(void)
{
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": unexpected rx state — parked\n");
    for (;;) {
    }
}

/* Return the current descriptor to the hardware and advance. */
void eth_advance(void)
{
    uint16_t flags = (uint16_t)(1u << 15); /* empty */
    if (rbd_index == RBD_COUNT - 1) {
        flags |= (1 << 13); /* wrap */
    }
    rbd[rbd_index].flags = flags;
    advance_buffer_index(&rbd_index, RBD_COUNT);
}

void eth_stage_forward(void)
{
    /* Strip the 4-byte FCS like the baseline's pass-through path. */
    uint16_t len = rbd[rbd_index].data_length;
    if (len > 4) {
        len = (uint16_t)(len - 4);
    }
    o2d_push(rx_packet(), len);
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": forward -> o2d len=");
    puthex16(len);
    microkit_dbg_puts(" t=");
    puthex64(now());
    microkit_dbg_puts("\n");
}

/* Drain the shared input ring and transmit each staged frame — the
 * baseline's INPUT_CH path. */
void eth_send_input(void)
{
    for (;;) {
        volatile struct buffer_descriptor *bd =
            (volatile struct buffer_descriptor *)(input_buffer_vaddr +
                                                  (uintptr_t)BUFFER_SIZE * input_index);
        if (bd->flags == 0) {
            break;
        }
        uint16_t len = bd->data_length;
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts(": got input frame len=");
        puthex16(len);
        microkit_dbg_puts("\n");
        mycpy(temp_pkt, (volatile const uint8_t *)bd + DATA_OFFSET, len);
        eth_send_frame(len);
        bd->flags = 0;
        advance_buffer_index(&input_index, BUFFER_MAX);
    }
}

/* Build the reply for the current ARP request / ICMP echo request into
 * the scratch frame. Compact port of the reference handle_arp /
 * handle_ping bodies. */
uint16_t eth_make_reply(void)
{
    uint16_t len = rbd[rbd_index].data_length;
    volatile struct eth_header *hdr = rx_packet();
    mycpy(temp_pkt, rx_packet(), len);

    struct eth_header *reply = (struct eth_header *)temp_pkt;
    set_mac(reply->dest_mac, (const uint8_t *)hdr->src_mac);
    set_mac(reply->src_mac, mac);

    if (swap16(reply->ethertype) == ETHERTYPE_ARP) {
        struct arp *a = (struct arp *)&reply->payload[0];
        a->oper = swap16(2); /* reply */
        set_mac(a->tha, a->sha);
        set_ip(a->tpa, a->spa);
        set_mac(a->sha, mac);
        set_ip(a->spa, my_ip);
    } else {
        struct ip *ip_hdr = (struct ip *)&reply->payload[0];
        uint8_t header_len = (uint8_t)((ip_hdr->ver_ihl & 0xf) * 4);
        if (ip_hdr->protocol == 1) {
            struct icmp *icmp_hdr = (struct icmp *)(&reply->payload[header_len]);
            set_ip(ip_hdr->dest_address, ip_hdr->source_address);
            set_ip(ip_hdr->source_address, my_ip);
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
    if (tbd[tbd_index].flags & (1 << 15)) {
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts(": out of tx buffers\n");
        return;
    }
    volatile void *packet = (volatile void *)(packet_buffer_vaddr +
                                              (uintptr_t)(RBD_COUNT + tbd_index) *
                                                  PACKET_BUFFER_SIZE);
    mycpy(packet, temp_pkt, len);

    uint16_t flags = (uint16_t)((1u << 15) | (1 << 11) | (1 << 10)); /* ready|last|crc */
    if (tbd_index == TBD_COUNT - 1) {
        flags |= (1 << 13); /* wrap */
    }
    tbd[tbd_index].data_length = len;
    tbd[tbd_index].flags = flags;
    eth->tdar = (1 << 24); /* trigger transmission */
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": Packet sent to network len=");
    puthex16(len);
    microkit_dbg_puts(" t=");
    puthex64(now());
    microkit_dbg_puts("\n");
    advance_buffer_index(&tbd_index, TBD_COUNT);
}

/* Inner side: copy the received slot's payload into the scratch frame
 * and transmit it. */
void eth_send_slot(struct Slot m)
{
    uint16_t len = d2i_current_len();
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": delivered len=");
    puthex16(len);
    microkit_dbg_puts(" t=");
    puthex64(now());
    microkit_dbg_puts("\n");
    mycpy(temp_pkt, d2i_payload(m), len);
    eth_send_frame(len);
}
