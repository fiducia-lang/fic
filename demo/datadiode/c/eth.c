#include "header/eth.h"

#include <microkit.h>

#include "header/channel.h"
#include "header/util.h"
#include "header/virtio_net.h"

/* Loader-patched mapping symbols (same names in both eth PDs; the
 * backing regions differ per PD). `_paddr` is patched only when
 * declared, so it's defined here. */
extern uintptr_t vwin_vaddr;
extern uintptr_t dma_vaddr;
uintptr_t dma_paddr;

/* Current received frame + its classification. */
static uint8_t cur[VIRTIO_NET_BUF_SIZE];
static uint16_t cur_len;
static int cur_kind;

/* Scratch frame for replies / slot delivery. */
static uint8_t scratch[VIRTIO_NET_BUF_SIZE];

void eth_setup(int nth)
{
    int rc = virtio_net_up(vwin_vaddr, (unsigned)nth, dma_vaddr, dma_paddr);
    microkit_dbg_puts(microkit_name);
    if (rc >= 0) {
        microkit_dbg_puts(": virtio-net up on slot ");
        put8((uint8_t)rc);
        microkit_dbg_puts("\n");
    } else {
        microkit_dbg_puts(": FAIL virtio-net init\n");
    }
}

void eth_clear_irq(void)
{
    virtio_net_ack();
}

int eth_poll(void)
{
    if (!virtio_net_rx(cur, &cur_len)) {
        cur_kind = 0;
        return 0;
    }
    /* Classify (mirrors the reference eth.c). */
    cur_kind = 0;
    if (cur_len >= sizeof(struct eth_header)) {
        struct eth_header *hdr = (struct eth_header *)cur;
        microkit_dbg_puts(microkit_name);
        microkit_dbg_puts(": Packet received len=");
        puthex16(cur_len);
        microkit_dbg_puts(" ethertype=");
        puthex16(swap16(hdr->ethertype));
        microkit_dbg_puts("\n");
        if (!(mac_match(hdr->dest_mac, fic_eth_mac) ||
              mac_match(hdr->dest_mac, (const uint8_t *)"\xff\xff\xff\xff\xff\xff"))) {
            cur_kind = 1; /* not for us → forward across the diode */
        } else if (swap16(hdr->ethertype) == ETHERTYPE_ARP) {
            cur_kind = 2;
        } else if (swap16(hdr->ethertype) == ETHERTYPE_IPV4) {
            cur_kind = 3;
        }
    }
    return 1;
}

int eth_pkt_kind(void)
{
    return cur_kind;
}

void eth_stage_forward(void)
{
    o2d_push(cur, cur_len);
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": forward -> o2d len=");
    puthex16(cur_len);
    microkit_dbg_puts(" t=");
    puthex64(now());
    microkit_dbg_puts("\n");
}

/* Build the reply for the current ARP request / ICMP echo request into
 * the scratch frame. Compact port of the reference handle_arp/handle_ping. */
uint16_t eth_make_reply(void)
{
    uint16_t len = cur_len;
    struct eth_header *hdr = (struct eth_header *)cur;
    mycpy(scratch, cur, len);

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
    virtio_net_tx(scratch, len);
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": Packet sent to network len=");
    puthex16(len);
    microkit_dbg_puts(" t=");
    puthex64(now());
    microkit_dbg_puts("\n");
}

void eth_send_slot(struct Slot m)
{
    uint16_t len = d2i_current_len();
    (void)m; /* header travels via the ring; binder aliasing is #201 */
    mycpy(scratch, d2i_payload(m), len);
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": delivered len=");
    puthex16(len);
    microkit_dbg_puts(" t=");
    puthex64(now());
    microkit_dbg_puts("\n");
    virtio_net_tx(scratch, len);
}
