/* Ethernet packet types + helpers for the datadiode eth PDs.
 *
 * Trimmed to the packet layouts and helpers the model/driver use; the
 * device-ring descriptors and i.MX ENET register file that the earlier
 * (simulated) version carried are gone — the virtio-net driver owns its
 * own descriptors (data-diode#4).
 */
#ifndef ETHTYPE_H
#define ETHTYPE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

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

/* eth_outer's fixed identity — the host addresses ping/ARP traffic here;
 * foreign-destination frames are what the diode forwards. */
extern const uint8_t fic_eth_mac[6];
extern const uint8_t fic_eth_ip[4];

uint16_t swap16(uint16_t v);
int mac_match(const uint8_t *a, const uint8_t *b);
void set_mac(uint8_t *dst, const uint8_t *src);
bool ip_match(const uint8_t *a, const uint8_t *b);
void set_ip(uint8_t *dst, const uint8_t *src);
uint16_t cksum(const uint8_t *data, size_t len);

#endif /* ETHTYPE_H */
