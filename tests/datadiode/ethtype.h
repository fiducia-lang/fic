/* NIC-facing packet and descriptor types for the datadiode eth PDs.
 *
 * `struct rbd`/`struct tbd` here are the C mirror of the program-local
 * fic structs declared in eth_outer.fi/eth_inner.fi (emitted into
 * <pd>_types.h) — the _Static_asserts below keep the two in sync.
 * Adapted from the reference implementation (i.MX8 ENET registers).
 */
#ifndef ETHTYPE_H
#define ETHTYPE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "fic_types.h"

#define TBD_COUNT RBD_COUNT
#define PACKET_BUFFER_SIZE SLOT_SIZE

#define ETHERTYPE_IPV4 0x0800
#define ETHERTYPE_ARP 0x0806

#define PACKED __attribute__((aligned(2), __packed__))

/* Receive / transmit buffer descriptors — the device DMA ring entries. */
struct rbd {
    uint16_t data_length;
    uint16_t flags;
    uint32_t addr;
};

struct tbd {
    uint16_t data_length;
    uint16_t flags;
    uint32_t addr;
};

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

/* i.MX8 ENET register block — only the registers the drivers touch, at
 * their documented offsets (reference implementation's struct regs,
 * trimmed past the MIB counters the drivers never read). */
struct regs {
    uint32_t res0[1];   /* + 0x000 */
    uint32_t eir;       /* + 0x004 */
    uint32_t eimr;      /* + 0x008 */
    uint32_t res1[1];   /* + 0x00C */
    uint32_t rdar;      /* + 0x010 */
    uint32_t tdar;      /* + 0x014 */
    uint32_t res2[3];   /* + 0x018-20 */
    uint32_t ecr;       /* + 0x024 */
    uint32_t res3[6];   /* + 0x028-3C */
    uint32_t mii_data;  /* + 0x040 */
    uint32_t mii_speed; /* + 0x044 */
    uint32_t res4[7];   /* + 0x048-60 */
    uint32_t mib_ctl;   /* + 0x064 */
    uint32_t res5[7];   /* + 0x068-80 */
    uint32_t rcr;       /* + 0x084 */
    uint32_t res6[15];  /* + 0x088-C0 */
    uint32_t tcr;       /* + 0x0C4 */
    uint32_t res7[7];   /* + 0x0C8-E0 */
    uint32_t paddr1;    /* + 0x0E4 */
    uint32_t paddr2;    /* + 0x0E8 */
    uint32_t op_pause;  /* + 0x0EC */
    uint32_t res8[10];  /* + 0x0F0-114 */
    uint32_t iaddr1;    /* + 0x118 */
    uint32_t iaddr2;    /* + 0x11C */
    uint32_t gaddr1;    /* + 0x120 */
    uint32_t gaddr2;    /* + 0x124 */
    uint32_t res9[7];   /* + 0x128-140 */
    uint32_t x_wmrk;    /* + 0x144 */
    uint32_t res10[1];  /* + 0x148 */
    uint32_t r_bound;   /* + 0x14C */
    uint32_t r_fstart;  /* + 0x150 */
    uint32_t res11[11]; /* + 0x154-17C */
    uint32_t erdsr;     /* + 0x180 */
    uint32_t etdsr;     /* + 0x184 */
    uint32_t emrbr;     /* + 0x188 */
};

/* The compiler sized the fic-side structs (pass/data.rs); if the C mirror
 * drifts, fail the build here rather than at runtime. */
_Static_assert(sizeof(struct rbd) == 8, "rbd mirrors the fic Rbd (8 bytes)");
_Static_assert(sizeof(struct tbd) == 8, "tbd mirrors the fic Tbd (8 bytes)");
_Static_assert(sizeof(struct rbd) * RBD_COUNT + sizeof(struct tbd) * TBD_COUNT <= 0x1000,
               "rx+tx descriptor rings fit one 4K page");
_Static_assert((RBD_COUNT + TBD_COUNT) * PACKET_BUFFER_SIZE <= 0x200000,
               "rx+tx packet buffers fit one 2MB page");

/* eth_outer's fixed identity (the baseline reads these from device
 * registers; the fixture pins the same values so simulate can address
 * ping traffic to it deterministically). */
extern const uint8_t fic_eth_mac[6];
extern const uint8_t fic_eth_ip[4];

uint16_t swap16(uint16_t v);
int mac_match(const uint8_t *a, const uint8_t *b);
void set_mac(uint8_t *dst, const uint8_t *src);
bool ip_match(const uint8_t *a, const uint8_t *b);
void set_ip(uint8_t *dst, const uint8_t *src);
uint16_t cksum(const uint8_t *data, size_t len);
void setup_rbd_entry(volatile struct rbd *rbd, unsigned index, unsigned max_count,
                     uint16_t packet_length);

#endif /* ETHTYPE_H */
