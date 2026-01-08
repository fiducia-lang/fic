/*
 * Copyright 2021, Breakaway Consulting Pty. Ltd.
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#include <stdbool.h>
#include <stdint.h>
#include <util.h>
// #include <buffer.h>
#include <ethtype.h>
#include <microkit.h>

static uint8_t mac[6];

static uint8_t broadcast_mac[6] = {0xff, 0xff, 0xff, 0xff, 0xff, 0xff};
static uint8_t my_ip[4];
//static unsigned input_index = 0;

static void set_eth(struct regs eth, uintptr_t ring_buffer_paddr){
    get_mac_addr(eth, mac);
    microkit_dbg_puts("   MAC: ");
    dump_mac(mac);
    microkit_dbg_puts("\n");

    get_ip_addr(my_ip);
    microkit_dbg_puts("   IP: ");
    dump_ip(my_ip);
    microkit_dbg_puts("\n");

    eth->eir = eth->eir;      /* Ethernet Interrupt Event Register - clear pending interrupts */
    eth->eimr = 0xffffffffUL; /* Ethernet Interrupt Mask Register - disable all interrupts */

    /* Set RDSR */
    // get_mac_addr(eth, mac);
    microkit_dbg_puts("   RING BUFFER ADDR=: ");
    puthex64((uintptr_t)ring_buffer_paddr);
    microkit_dbg_puts("\n");

    eth->erdsr = ring_buffer_paddr;                                    /* Ethernet Receive Descriptor Start Register */
    eth->etdsr = ring_buffer_paddr + (sizeof(struct rbd) * RBD_COUNT); /* Ethernet Transmit Descriptor */
    eth->emrbr = 1536;                                                 /* Ethernet Maximum Receive Buffer Register */

    eth->ecr |= (1 << 8) | (1 << 5);  /* Ethernet Control Register */
    eth->rcr = 0x05f20064 | (1 << 3); /* Receive Control Register - promiscuous mode */
    eth->tcr = (1 << 2);              /* Transmit Control Register - full-duplex */

    /* Set Enable  in ECR */
    eth->ecr |= 2; /* Ethernet Control Register - enable controller */
    dump_reg("     rcr", eth->rcr);
    dump_reg("     ecr", eth->ecr);

    eth->rdar = (1 << 24); /* Receive Descriptor Active Register - activate receive engine */
}

static void set_rbd(struct rbd rbd, uintptr_t packet_buffer_paddr){
    for (unsigned i = 0; i < RBD_COUNT; i++)
    {
        rbd[i].data_length = 0;
        rbd[i].flags = (1UL << 15);
        rbd[i].addr = packet_buffer_paddr + (i * PACKET_BUFFER_SIZE);
#if 0
        microkit_dbg_puts("ETH: ");
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts("  rbd[i].addr ");
        puthex32(rbd[i].addr);
        microkit_dbg_puts("\n");
#endif
    }

    rbd[RBD_COUNT - 1].flags |= (1UL << 13);
}

staic void set_tbd(struct tbd tbd, uintptr_t packet_buffer_paddr){
    for (unsigned i = 0; i < TBD_COUNT; i++)
    {
        tbd[i].data_length = 0;
        tbd[i].flags = 0;
        tbd[i].addr = packet_buffer_paddr + ((RBD_COUNT + i) * PACKET_BUFFER_SIZE);
#if 0
        microkit_dbg_puts("ETH: ");
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts("  tbd[i].addr ");                                
        puthex32(rbd[i].addr);
        microkit_dbg_puts("\n");
#endif
    }
    tbd[TBD_COUNT - 1].flags |= (1UL << 13);

    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": init complete -- waiting for interrupt\n");
}

static inline uint64_t get_sys_counter(void)
{
    uint64_t r;
    /* FIXME: If FEAT_ECV is implemented ISB can be avoided
     * if we used cntpctss_el0 instead.
     */
    asm volatile("isb sy" : : : "memory");
    asm volatile("mrs %0, cntpct_el0" : "=r"(r));
    return r;
}

static bool send_frame(uint8_t *d, uint16_t data_length, volatile struct tbd *tbd, unsigned tbd_index, uintptr_t packet_buffer_vaddr, volatile struct regs *eth) {
    uint16_t flags;
    void *packet;

    flags = tbd[tbd_index].flags;

    if (flags & (1 << 15))
    {
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts(": ran out of tx buffers!!\n");
        return false;
    }

#if 0
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": sending -- tbd_index: ");
    puthex16(tbd_index);
    microkit_dbg_puts(" - ");
    uint64_t t;
    asm volatile("mrs %0, cntpct_el0" : "=r"(t));
    puthex64(t);
    microkit_dbg_puts("\n");
#endif

    packet = (void *)(uintptr_t)(packet_buffer_vaddr + ((RBD_COUNT + tbd_index) * PACKET_BUFFER_SIZE));
    mycpy(packet, d, data_length);
    seL4_ARM_VSpace_CleanInvalidate_Data(3, (uintptr_t)packet, ((uintptr_t)packet) + data_length);

    flags = ((1 << 15) | /* ready */
             (1 << 11) | /* last in frame */
             (1 << 10)   /* transmit crc */
    );
    if (tbd_index == TBD_COUNT - 1)
    {
        flags |= (1 << 13) /* wrap */;
    }

    tbd[tbd_index].data_length = data_length;
    tbd[tbd_index].flags = flags;

    /* read back flags */
    flags = tbd[tbd_index].flags;

#if 0
    struct eth_header *hdr = (struct eth_header *)packet;
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": Packet sent to network\n");
    microkit_dbg_puts("   DEST MAC: ");
    dump_mac(hdr->dest_mac);
    microkit_dbg_puts("\n");
    microkit_dbg_puts("   SRC MAC: ");
    dump_mac(hdr->src_mac);
    microkit_dbg_puts("\n");
    microkit_dbg_puts("   Ethertype: ");
    puthex16(swap16(hdr->ethertype));
    microkit_dbg_puts("  (");
    microkit_dbg_puts(ethertype_to_str(swap16(hdr->ethertype)));
    microkit_dbg_puts(")\n");
#endif

    /* SEND */
    eth->tdar = (1 << 24); /* Transmit Descriptor Active Register - trigger transmission */

    advance_buffer_index(&tbd_index, TBD_COUNT);
    return true;
}

/* Mark current buffer as available for hardware to reuse */
static void make_buffer_available(struct rbd rbd, unsigned rbd_index)
{
    uint16_t flags = (1 << 15); /* Set empty/ready bit */
    if (rbd_index == RBD_COUNT - 1)
    {
        flags |= (1 << 13); /* Set wrap bit for last buffer */
    }
    rbd[rbd_index].flags = flags;

    /* Advance to next buffer descriptor in ring */
    advance_buffer_index(&rbd_index, RBD_COUNT); /* Wrap around to beginning */
}

static int get_r(void * packet, uint16_t pkt_len){
    return seL4_ARM_VSpace_Invalidate_Data(3, (uintptr_t)packet, ((uintptr_t)packet) + pkt_len)
}
static void hang(struct rbd rbd, unsigned rbd_index)
{
#if 0
    /* Validate packet - zero length indicates error condition */
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": UNEXPECTED ZERO LENGTH RX PACKET rbd_index: ");
    puthex16(rbd_index);
    microkit_dbg_puts("\n");
#endif
#if 0
    / Validate cache to ensure fresh data from DMA /
    microkit_dbg_puts("ERR: I\n");
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(":  --  invalidate with: packet ");
    puthex64((uint64_t)packet);
    microkit_dbg_puts("    length: ");
    puthex16(packet_length);
    microkit_dbg_puts("   rbd_index: ");
    puthex16(rbd_index);
    microkit_dbg_puts("\n");
#endif
    for (;;)
    {
    } /* Hang (infinite loop) on error - comment out to allow recovery for debugging */
    make_buffer_available(struct rbd rbd, unsigned rbd_index); /* Skip bad packet and continue - only reached if above is disabled */
}

uintptr_t get_packet(uintptr_t packet_buffer_vaddr, unsigned rbd_index){
    return (packet_buffer_vaddr + (rbd_index * PACKET_BUFFER_SIZE));
}

static int validate_cache(void)
{
    /* Invalidate cache to ensure fresh data from DMA */
    uint16_t packet_length = get_packet_length();
    void *packet = get_packet();
    return seL4_ARM_VSpace_Invalidate_Data(3, (uintptr_t)packet, ((uintptr_t)packet) + packet_length);
}

static bool isfoward(struct eth_header *hdr){
    /* Check if packet is addressed to us (our MAC or broadcast) */
    return !(mac_match(hdr->dest_mac, mac) || mac_match(hdr->dest_mac, broadcast_mac))
}

static int get_pkt_type(struct eth_header *hdr){
    return swap16(hdr->ethertype) 
}

/* Handle ARP packets */
static void handle_arp(void *packet, uint16_t data_length, uint8_t *temp_packet)
{
    struct eth_header *hdr = packet;

    struct arp *a = (struct arp *)&hdr->payload[0];
#if 0
                        microkit_dbg_puts(microkit_name);
                        microkit_dbg_puts(": An ARP packet\n");
                        microkit_dbg_puts("   arp.htype: ");
                        puthex16(swap16(a->htype));
                        microkit_dbg_puts("\n   arp.ptype: ");
                        puthex16(swap16(a->ptype));
                        microkit_dbg_puts("\n   arp.plen: ");
                        put8(a->plen);
                        microkit_dbg_puts("\n   arp.hlen: ");
                        put8(a->hlen);
                        microkit_dbg_puts("\n   arp.spa: ");
                        dump_ip(a->spa);
                        microkit_dbg_puts("\n   arp.tpa: ");
                        dump_ip(a->tpa);
                        microkit_dbg_puts("\n   arp.sha: ");
                        dump_mac(a->sha);
                        microkit_dbg_puts("\n   arp.tha: ");
                        dump_mac(a->tha);
                        microkit_dbg_puts("\n");
#endif
    /* Check if this is an ARP request for our IP address */
    if (
        (swap16(a->htype) == 1) &&
        (swap16(a->ptype) == 0x0800) &&
        (a->hlen == 6) &&
        (a->plen == 4) &&
        (ip_match(a->tpa, my_ip)))
    {
#if 0
                            microkit_dbg_puts("HELP: ARP packet we should reply to\n");
#endif
        /* Build ARP reply packet */
        mycpy(temp_packet, packet, data_length);

        struct eth_header *snd_hdr = (struct eth_header *)&temp_packet;
        /* Set the MAC addresses - reply to sender */
        set_mac(snd_hdr->dest_mac, hdr->src_mac);
        set_mac(snd_hdr->src_mac, mac);
        struct arp *snd_a = (struct arp *)&snd_hdr->payload[0];
        snd_a->oper = swap16(2);   /* ARP reply operation */
        set_mac(snd_a->sha, mac);  /* Our MAC as sender */
        set_ip(snd_a->spa, my_ip); /* Our IP as sender */

        set_mac(snd_a->tha, a->sha); /* Original sender as target */
        set_ip(snd_a->tpa, a->spa);  /* Original sender IP as target */
    }
}
/* Handle IPv4 packets */
static void handle_ping(void *packet, uint16_t data_length, uint8_t *temp_packet)
{
    struct eth_header *hdr = packet;

    struct ip *i = (struct ip *)&hdr->payload[0];
    uint8_t header_len = (i->ver_ihl & 0xf) * 4; /* Extract IP header length */
#if 0
                        microkit_dbg_puts(microkit_name);
                        microkit_dbg_puts(": An IPv4 Packet with IP \n");
                        uint8_t version = i->ver_ihl >> 4;
                        microkit_dbg_puts("   ip.version: ");
                        put8(version);
                        microkit_dbg_puts("   ip.header_length: ");
                        put8(header_len);
                        microkit_dbg_puts("   ip.protocol: ");
                        put8(i->protocol);
                        microkit_dbg_puts("\n   ip.tos: ");
                        put8(i->tos);
                        microkit_dbg_puts("\n   ip.len: ");
                        puthex16(swap16(i->len));
                        microkit_dbg_puts("\n   ip.src: ");
                        dump_ip(i->source_address);
                        microkit_dbg_puts("\n   ip.dst: ");
                        dump_ip(i->dest_address);
                        microkit_dbg_puts("\n");
#endif
    /* Handle ICMP protocol (ping) */
    if (i->protocol == 1)
    {
        struct icmp *icmp = (struct icmp *)(&hdr->payload[header_len]);
#if 0
            microkit_dbg_puts(microkit_name);
            microkit_dbg_puts(": Ping IP request with ICMP \n");
            microkit_dbg_puts("   icmp.type: ");
            put8(icmp->type);
            microkit_dbg_puts("   icmp.code: ");
            put8(icmp->code);
            microkit_dbg_puts("   icmp.rest_of_header: ");
            puthex16(swap16(icmp->rest_of_header));
            microkit_dbg_puts("\n");
#endif

        /* Handle ping requests (ICMP echo request) */
        if (icmp->type == 8)
        {
#if 0
                                microkit_dbg_puts("ICMP ECHO REQUEST\n");
#endif
            /* Build ping reply packet */
            mycpy(temp_packet, packet, uint16_t data_length);
            struct eth_header *eth_hdr = (struct eth_header *)temp_packet;
            struct ip *ip_hdr = (struct ip *)eth_hdr->payload;
            uint8_t ip_header_len = (ip_hdr->ver_ihl & 0xf) * 4;
            struct icmp *icmp_hdr = (struct icmp *)(eth_hdr->payload + ip_header_len);

            /* Swap MAC addresses */
            uint8_t temp_mac[6];
            set_mac(temp_mac, eth_hdr->dest_mac);
            set_mac(eth_hdr->dest_mac, eth_hdr->src_mac);
            set_mac(eth_hdr->src_mac, mac);

            /* Swap IP addresses */
            uint8_t temp_ip[4];
            set_ip(temp_ip, ip_hdr->dest_address);
            set_ip(ip_hdr->dest_address, ip_hdr->source_address);
            set_ip(ip_hdr->source_address, my_ip);

            /* Convert to ICMP reply */
            icmp_hdr->type = 0; /* Echo reply */
            icmp->checksum = cksum((uint8_t *)icmp_hdr, swap16(ip_hdr->len) - ip_header_len);
#if 0
                                microkit_dbg_puts("CHECKSUM: ");
                                puthex16(snd_icmp->checksum);
                                microkit_dbg_puts("\n");
#endif
        }
    }
}

static void send(uintptr_t output_buffer_vaddr, void *packet, uint16_t data_length, unsigned output_index)
{
    /* Try to copy packet to output buffer for forwarding */
    volatile struct buffer_descriptor *bd = (void *)(uintptr_t)(output_buffer_vaddr + (BUFFER_SIZE * output_index));
    volatile void *output_packet = (void *)(uintptr_t)(output_buffer_vaddr + (BUFFER_SIZE * output_index) + DATA_OFFSET);
    if (bd->flags == 1)
    {
        /* Output buffer full - drop packet */
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts("dropping packet, no space in channel buffer\n");
    }
    else
    {
        /* Copy packet to output buffer and notify next component */
        //bd->data_length = rbd[rbd_index].data_length - 4; /* Subtract frame check sequence */
        bd->data_length = data_length;
        mycpy((void *)output_packet, packet, bd->data_length);
        bd->flags = 1;                                   /* Mark buffer as ready */
        advance_buffer_index(&output_index, BUFFER_MAX); /* Advance to next buffer */
        //microkit_notify(OUTPUT_CH);                      /* Signal packet available */
    }
}

static void receive(uintptr_t input_buffer_vaddr, static unsigned input_index, volatile struct tbd *tbd, unsigned tbd_index, uintptr_t packet_buffer_vaddr, volatile struct regs *eth){
    for(;;){
        /* Try to copy packet to output buffer for forwarding */
        volatile struct buffer_descriptor *bd = (void *)(uintptr_t)(input_buffer_vaddr + (BUFFER_SIZE * input_index));
        volatile void *input_packet = (void *)(uintptr_t)(input_buffer_vaddr + (BUFFER_SIZE * input_index) + DATA_OFFSET);
        if (bd->flags == 0)
        {
            /* Input buffer empty - no more packets */
            microkit_dbg_puts(microkit_name);
            microkit_dbg_puts("channel buffer emptied, no more packets\n");
            break;
            // This should call microkit to clear the channel signal
        }
        send_frame((void *)input_packet, bd->data_length, tbd, tbd_index, packet_buffer_vaddr, eth);
        bd->flags = 0;                                   /* Mark buffer as ready */
        advance_buffer_index(&input_index, BUFFER_MAX); /* Advance to next buffer */
    }
}

static void restart_engine(struct regs eth)
{
    /* Restart receive engine to continue processing packets */
    eth->rdar = (1 << 24); /* Receive Descriptor Active Register - restart receive engine */
#if 0
                    microkit_dbg_puts("\n");
#endif
}

void handle_irq(struct regs eth)
{
    uint32_t eir = eth->eir; /* Read Ethernet Interrupt Event Register */
    eth->eir = eir;          /* Clear interrupt flags by writing back (write-1-to-clear) */
}
