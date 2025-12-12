/*
 * Copyright 2021, Breakaway Consulting Pty. Ltd.
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#include <stdbool.h>
#include <stdint.h>
#include <util.h>
//#include <buffer.h>
#include <ethtype.h>
#include <microkit.h>

#define OUTPUT_CH 1 /* output from this PD -- becomes input for peer */
#define INPUT_CH 2 /* input to this PD -- comes from peer output */
#define IRQ_CH 3
#define SIM_IRQ_CH 4 /* simulation IRQ channel */

uintptr_t ring_buffer_vaddr;
uintptr_t packet_buffer_vaddr;

uintptr_t ring_buffer_paddr;
uintptr_t packet_buffer_paddr;

volatile struct rbd *rbd; /* Receive Buffer Descriptor array - manages incoming packets */
volatile struct tbd *tbd; /* Transmit Buffer Descriptor array - manages outgoing packets */

static unsigned rbd_index = 0; /* Current index in receive descriptor ring buffer */
static unsigned tbd_index = 0; /* Current index in transmit descriptor ring buffer */

static uint8_t mac[6];

static uint8_t broadcast_mac[6] = {0xff, 0xff, 0xff, 0xff, 0xff, 0xff};
static uint8_t my_ip[4];

volatile struct regs *eth = (void *)(uintptr_t)0x2000000;

static uint8_t temp_packet[PACKET_BUFFER_SIZE] __attribute__((aligned(64)));

static unsigned output_index = 0;
static unsigned input_index = 0;

uint64_t output_buffer_vaddr;
uint64_t input_buffer_vaddr;

#define OUTPUT_BUFFER output_buffer_vaddr
#define INPUT_BUFFER input_buffer_vaddr


static inline uint64_t get_sys_counter(void)
{
    uint64_t r;
    /* FIXME: If FEAT_ECV is implemented ISB can be avoided
     * if we used cntpctss_el0 instead.
     */
    asm volatile ("isb sy" : : : "memory");
    asm volatile("mrs %0, cntpct_el0" : "=r" (r));
    return r;
}

static void send_frame(uint8_t *d, unsigned int length)
{
    uint16_t flags;
    void *packet;

    flags = tbd[tbd_index].flags;

    if (flags & (1 << 15)) {
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts(": ran out of tx buffers!!\n");
        return;
    }

#if 1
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
    mycpy(packet, d, length);
    seL4_ARM_VSpace_CleanInvalidate_Data(3, (uintptr_t)packet, ((uintptr_t)packet) + length);

    flags = (
        (1 << 15) | /* ready */
        (1 << 11) | /* last in frame */
        (1 << 10) /* transmit crc */
    );
    if (tbd_index == TBD_COUNT - 1) {
        flags |= (1 << 13) /* wrap */;
    }

    tbd[tbd_index].data_length = length;
    tbd[tbd_index].flags = flags;

    /* read back flags */
    flags = tbd[tbd_index].flags;

#if 1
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
}

static void eth_setup(void)
{
    get_mac_addr(eth, mac);
    microkit_dbg_puts("   MAC: ");
    dump_mac(mac);
    microkit_dbg_puts("\n");

    get_ip_addr(my_ip);
    microkit_dbg_puts("   IP: ");
    dump_ip(my_ip);
    microkit_dbg_puts("\n");

    rbd = (void *)ring_buffer_vaddr; /* Set up receive buffer descriptors */
    tbd = (void *)(ring_buffer_vaddr + (sizeof(struct rbd) * RBD_COUNT)); /* Set up transmit buffer descriptors */

    for (unsigned i = 0; i < RBD_COUNT; i++) {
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

    for (unsigned i = 0; i < TBD_COUNT; i++) {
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

    rbd[RBD_COUNT-1].flags |= (1UL << 13);
    tbd[TBD_COUNT-1].flags |= (1UL << 13);

    eth->eir = eth->eir; /* Ethernet Interrupt Event Register - clear pending interrupts */
    eth->eimr = 0xffffffffUL; /* Ethernet Interrupt Mask Register - disable all interrupts */

    /* Set RDSR */
    // get_mac_addr(eth, mac);
    microkit_dbg_puts("   RING BUFFER ADDR=: ");
    puthex64((uintptr_t)ring_buffer_paddr);
    microkit_dbg_puts("\n");

    eth->erdsr = ring_buffer_paddr; /* Ethernet Receive Descriptor Start Register */
    eth->etdsr = ring_buffer_paddr + (sizeof(struct rbd) * RBD_COUNT); /* Ethernet Transmit Descriptor */
    eth->emrbr = 1536; /* Ethernet Maximum Receive Buffer Register */

    eth->ecr |= (1 << 8) | (1 << 5); /* Ethernet Control Register */
    eth->rcr = 0x05f20064 | (1 << 3); /* Receive Control Register - promiscuous mode */
    eth->tcr = (1 << 2); /* Transmit Control Register - full-duplex */

    /* Set Enable  in ECR */
    eth->ecr |= 2; /* Ethernet Control Register - enable controller */
    dump_reg("     rcr", eth->rcr);
    dump_reg("     ecr", eth->ecr);

    eth->rdar = (1 << 24); /* Receive Descriptor Active Register - activate receive engine */

    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": init complete -- waiting for interrupt\n");
}

/* Process incoming network packets from receive buffer descriptors
 * Main loop iterates through all available packets and handles protocol processing */
static void handle_rx(microkit_channel ch, volatile struct regs *eth)
{
    uint16_t flags;
    int r;

    /* Main packet processing loop - iterate through all receive descriptor buffers */
    for (;;) {
        void *packet;
        uint16_t packet_length;
        bool pass_through = true;

        flags = rbd[rbd_index].flags; /* Get buffer status flags */
        packet_length = rbd[rbd_index].data_length; /* Get packet size */

#if 0
       uint64_t c = get_sys_counter();
       microkit_dbg_puts("counter: ");
       puthex64(c);
       microkit_dbg_puts("\n");
#endif

        if ((flags & (1 << 15))) {
            /* Check if buffer is empty (bit 15 set) - no more packets to process */
            break;
        }


#if 1
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts(": rbd_index: ");
        puthex16(rbd_index);
        dump_reg("  flags", flags);
        microkit_dbg_puts("   -- length ");
        puthex16(rbd[rbd_index].data_length);
        microkit_dbg_puts("\n");
#endif
#if 0
        if (mycmp(microkit_name, "eth_inner") == 0) {
            microkit_dbg_puts("XX BUFFER\n");
            for (unsigned xx=0; xx < 16; xx++) {
                microkit_dbg_puts("XX rbd_index: ");
                puthex16(xx);
                dump_reg("  flags", rbd[xx].flags);
                microkit_dbg_puts(" -- length ");
                puthex16(rbd[xx].data_length);
                microkit_dbg_puts("\n");
            }
        }
#endif

        if (packet_length == 0) {
            /* Validate packet - zero length indicates error condition */
            microkit_dbg_puts(microkit_name);
            microkit_dbg_puts(": UNEXPECTED ZERO LENGTH RX PACKET rbd_index: ");
            puthex16(rbd_index);
            microkit_dbg_puts("\n");
            for (;;) { }
            goto make_avail;
        }


        packet = (void *)(packet_buffer_vaddr + (rbd_index * PACKET_BUFFER_SIZE));
        /* Invalidate cache to ensure fresh data from DMA */
        r = seL4_ARM_VSpace_Invalidate_Data(3, (uintptr_t)packet, ((uintptr_t)packet) + packet_length);
        if (r != 0) {
            microkit_dbg_puts("ERR: I\n");
            microkit_dbg_puts(microkit_name);
            microkit_dbg_puts(":  --  invalidate with: packet ");
            puthex64((uint64_t)packet);
            microkit_dbg_puts("    length: ");
            puthex16(packet_length);
            microkit_dbg_puts("   rbd_index: ");
            puthex16(rbd_index);
            microkit_dbg_puts("\n");
            for (;;) {

            }
        }

#if 1
        /* Protocol handling - only process packets for eth_outer component */
        if (mycmp(microkit_name, "eth_outer") == 0) {
                struct eth_header *hdr = packet;

        #if 1
                    microkit_dbg_puts(microkit_name);
                    microkit_dbg_puts(": Packet received\n");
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
                    if (mac_match(hdr->dest_mac, mac)) {
                        microkit_dbg_puts("   exact mac address match\n");
                    }

                    if (mac_match(hdr->dest_mac, broadcast_mac)) {
                        microkit_dbg_puts("   broadcast mac address match\n");
                    }
        #endif

                /* Check if packet is addressed to us (our MAC or broadcast) */
                if (mac_match(hdr->dest_mac, mac) || mac_match(hdr->dest_mac, broadcast_mac)) {
                    pass_through = false; /* Don't forward, we'll handle it */
                    /* Handle ARP requests */
                    if (swap16(hdr->ethertype) == ETHERTYPE_ARP) {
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
                            (ip_match(a->tpa, my_ip))
                        ) {
        #if 0
                            microkit_dbg_puts("HELP: ARP packet we should reply to\n");
        #endif
                            /* Build ARP reply packet */
                            mycpy(temp_packet, packet,  rbd[rbd_index].data_length);

                            struct eth_header *snd_hdr = (struct eth_header *)&temp_packet;
                            /* Set the MAC addresses - reply to sender */
                            set_mac(snd_hdr->dest_mac, hdr->src_mac);
                            set_mac(snd_hdr->src_mac, mac);
                            struct arp *snd_a = (struct arp *)&snd_hdr->payload[0];
                            snd_a->oper = swap16(2); /* ARP reply operation */
                            set_mac(snd_a->sha, mac); /* Our MAC as sender */
                            set_ip(snd_a->spa, my_ip); /* Our IP as sender */

                            set_mac(snd_a->tha, a->sha); /* Original sender as target */
                            set_ip(snd_a->tpa, a->spa); /* Original sender IP as target */

                            send_frame(temp_packet, rbd[rbd_index].data_length);
                        }

                    }

                    /* Handle IPv4 packets */
                    if (swap16(hdr->ethertype) == ETHERTYPE_IPV4) {
                        struct ip *i = (struct ip *)&hdr->payload[0];
                        uint8_t header_len = (i->ver_ihl & 0xf) * 4; /* Extract IP header length */
        #if 1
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
                        if (i->protocol == 1) {
                            struct icmp *icmp = (struct icmp *)(&hdr->payload[header_len]);
        #if 1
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
                            if (icmp->type == 8) {
        #if 0
                                microkit_dbg_puts("ICMP ECHO REQUEST\n");
        #endif
                                /* Build ping reply packet */
                                mycpy(temp_packet, packet,  rbd[rbd_index].data_length);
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
                                send_frame(temp_packet, rbd[rbd_index].data_length);
                            }
                        }


                    }
                }
        }
#endif

        /* Forward packet to next component if not handled locally */
        if (pass_through) {
            /* Try to copy packet to output buffer for forwarding */
            volatile struct buffer_descriptor *bd = (void *)(uintptr_t)(OUTPUT_BUFFER + (BUFFER_SIZE * output_index));
            volatile void *output_packet = (void *)(uintptr_t)(OUTPUT_BUFFER + (BUFFER_SIZE * output_index) + DATA_OFFSET);
            if (bd->flags == 1) {
                /* Output buffer full - drop packet */
                microkit_dbg_puts(microkit_name);
                microkit_dbg_puts("dropping packet, no space in channel buffer\n");
            } else {
                /* Copy packet to output buffer and notify next component */
                bd->data_length = rbd[rbd_index].data_length - 4; /* Subtract frame check sequence */
                mycpy((void *)output_packet, packet, bd->data_length);
                bd->flags = 1; /* Mark buffer as ready */
                advance_buffer_index(&output_index, BUFFER_MAX); /* Advance to next buffer */
                microkit_notify(OUTPUT_CH); /* Signal packet available */
            }
        }

make_avail:
        /* Mark buffer as available for hardware to use again */
        flags = (1 << 15); /* Set empty/ready bit */
        if (rbd_index == RBD_COUNT - 1) {
            flags |= (1 << 13); /* Set wrap bit for last buffer */
        }
        rbd[rbd_index].flags = flags;

        /* Advance to next buffer descriptor in ring */
        advance_buffer_index(&rbd_index, RBD_COUNT); /* Wrap around to beginning */
    }

    /* Restart receive engine to continue processing packets */
    eth->rdar = (1 << 24); /* Receive Descriptor Active Register - restart receive engine */
    #if 1
                    microkit_dbg_puts("\n");
    #endif
}

static void handle_eth(microkit_channel ch, volatile struct regs *eth)
{
    uint32_t eir = eth->eir;
    eth->eir = eir;

    /* handle all the events of interest -- see 14.6.5.1 for details.

        ignore all of the following:
            babbling errors (tx & rx)
            graceful stop complete
            tx buffer (just handle the frame interrupt)
            rx buffer (just handle the frame interrupt)
            mii interrupt (FIXME: probably need to handle this)
            bus error (FIXME: should treat this as an error condition and recover)
            late collision
            collision retry limit
            tx underrun -- FIXME: maybe we want to handle this?
            payload receive error
            node wakeup request indication (not using magic packets)
            transmit timestamp available (not using timestampping)
            timestamp timer (not using timestamps)
            rx dma ring 0/1/2 (not applicable)
            parser error (not applicable)
            tx/rx buffer/frame / class 1/2/3 (not using QoS).
     */
    if (eir & (1 << 25)) {
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts(": Handle RX frame \n");
        handle_rx(ch, eth);
    }

    if (eir & (1 << 27)) {
    }

    //microkit_irq_ack(ch);
}

void init(void)
{
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": init function running\n");

    eth_setup();
}

void notified(microkit_channel ch)
{
    switch (ch) {

        case IRQ_CH:
            microkit_dbg_puts(microkit_name);
            microkit_dbg_puts(": got IRQ notification\n");
            handle_eth(ch, eth);
            break;

        case INPUT_CH:
#if 1
            microkit_dbg_puts(microkit_name);
            microkit_dbg_puts(":  got input notification\n");
#endif
            for (;;) {
                volatile struct buffer_descriptor *bd = (void *)(uintptr_t)(INPUT_BUFFER + (BUFFER_SIZE * input_index));
                volatile void *pkt = (void *)(uintptr_t)(INPUT_BUFFER + (BUFFER_SIZE * input_index) + DATA_OFFSET);
                if (bd->flags == 0) {
                    break;
                }
#if 1
                microkit_dbg_puts("   packet: ");
                puthex16(input_index);
                microkit_dbg_puts("   packet length: ");
                puthex16(bd->data_length);
                microkit_dbg_puts("\n");
#endif
                send_frame((void*)pkt, bd->data_length);
                bd->flags = 0;

                advance_buffer_index(&input_index, BUFFER_MAX);
            }
            break;

        case OUTPUT_CH:
#if 0
            microkit_dbg_puts(microkit_name);
            microkit_dbg_puts("got output ack (is this needed?)\n");
#endif
            break;

#if 1
        case SIM_IRQ_CH:
            handle_rx(ch, eth);
            break;
#endif

        default:
            microkit_dbg_puts(microkit_name);
            microkit_dbg_puts(": received notification on unexpected channel\n");
            dump_reg("CH", ch);
            break;
    }
}
