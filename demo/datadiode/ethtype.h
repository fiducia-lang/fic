#pragma once

#ifndef ETHTYPE_H
#define ETHTYPE_H

#include <microkit.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Note: in theory 256 should be allowed, but it doesn't work for some reason */
#define RBD_COUNT 128
#define TBD_COUNT 128

/* Make the minimum frame buffer 2k. This is a bit of a waste of memory, but
 * ensure alignment */
#define PACKET_BUFFER_SIZE (2 * 1024)

/* A small selection of ehtertype that we might see
 * by no means exhaustive, but probably only ever
 * going to see IPv4 and ARP anyway!
 */
#define ETHERTYPE_IPV4 0x0800
#define ETHERTYPE_ARP 0x0806
#define ETHERTYPE_WOL 0x842
#define ETHERTYPE_RARP 0x8035
#define ETHERTYPE_IPV6 0x86DD

extern const uint8_t outer_mac[6]; /* Outer ethernet MAC */
extern const uint8_t inner_mac[6]; /* Inner ethernet MAC */
extern const uint8_t outer_ip[4];  /* Outer ethernet IP */
extern const uint8_t inner_ip[4];  /* Inner ethernet IP */

#define PACKED __attribute__((aligned(2), __packed__))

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

struct regs {
  /* [10:2]addr = 00 */

  /*  Control and status Registers (offset 000-1FF) */
  uint32_t res0[1]; /* MBAR_ETH + 0x000 */
  uint32_t eir;     /* MBAR_ETH + 0x004 */
  uint32_t eimr;    /* MBAR_ETH + 0x008 */

  uint32_t res1[1]; /* MBAR_ETH + 0x00C */
  uint32_t rdar;    /* MBAR_ETH + 0x010 */
  uint32_t tdar;    /* MBAR_ETH + 0x014 */
  uint32_t res2[3]; /* MBAR_ETH + 0x018-20 */
  uint32_t ecr;     /* MBAR_ETH + 0x024 */

  uint32_t res3[6];     /* MBAR_ETH + 0x028-03C */
  uint32_t mii_data;    /* MBAR_ETH + 0x040 */
  uint32_t mii_speed;   /* MBAR_ETH + 0x044 */
  uint32_t res4[7];     /* MBAR_ETH + 0x048-60 */
  uint32_t mib_control; /* MBAR_ETH + 0x064 */

  uint32_t res5[7];  /* MBAR_ETH + 0x068-80 */
  uint32_t rcr;      /* MBAR_ETH + 0x084 */
  uint32_t res6[15]; /* MBAR_ETH + 0x088-C0 */
  uint32_t tcr;      /* MBAR_ETH + 0x0C4 */
  uint32_t res7[7];  /* MBAR_ETH + 0x0C8-E0 */
  uint32_t paddr1;   /* MBAR_ETH + 0x0E4 */
  uint32_t paddr2;   /* MBAR_ETH + 0x0E8 */
  uint32_t op_pause; /* MBAR_ETH + 0x0EC */

  uint32_t res8[10]; /* MBAR_ETH + 0x0F0-114 */
  uint32_t iaddr1;   /* MBAR_ETH + 0x118 */
  uint32_t iaddr2;   /* MBAR_ETH + 0x11C */
  uint32_t gaddr1;   /* MBAR_ETH + 0x120 */
  uint32_t gaddr2;   /* MBAR_ETH + 0x124 */
  uint32_t res9[7];  /* MBAR_ETH + 0x128-140 */

  uint32_t x_wmrk;    /* MBAR_ETH + 0x144 */
  uint32_t res10[1];  /* MBAR_ETH + 0x148 */
  uint32_t r_bound;   /* MBAR_ETH + 0x14C */
  uint32_t r_fstart;  /* MBAR_ETH + 0x150 */
  uint32_t res11[11]; /* MBAR_ETH + 0x154-17C */
  uint32_t erdsr;     /* MBAR_ETH + 0x180 */
  uint32_t etdsr;     /* MBAR_ETH + 0x184 */
  uint32_t emrbr;     /* MBAR_ETH + 0x188 */
  uint32_t res12[29]; /* MBAR_ETH + 0x18C-1FC */

  /*  MIB COUNTERS (Offset 200-2FF) */
  uint32_t rmon_t_drop;        /* MBAR_ETH + 0x200 */
  uint32_t rmon_t_packets;     /* MBAR_ETH + 0x204 */
  uint32_t rmon_t_bc_pkt;      /* MBAR_ETH + 0x208 */
  uint32_t rmon_t_mc_pkt;      /* MBAR_ETH + 0x20C */
  uint32_t rmon_t_crc_align;   /* MBAR_ETH + 0x210 */
  uint32_t rmon_t_undersize;   /* MBAR_ETH + 0x214 */
  uint32_t rmon_t_oversize;    /* MBAR_ETH + 0x218 */
  uint32_t rmon_t_frag;        /* MBAR_ETH + 0x21C */
  uint32_t rmon_t_jab;         /* MBAR_ETH + 0x220 */
  uint32_t rmon_t_col;         /* MBAR_ETH + 0x224 */
  uint32_t rmon_t_p64;         /* MBAR_ETH + 0x228 */
  uint32_t rmon_t_p65to127;    /* MBAR_ETH + 0x22C */
  uint32_t rmon_t_p128to255;   /* MBAR_ETH + 0x230 */
  uint32_t rmon_t_p256to511;   /* MBAR_ETH + 0x234 */
  uint32_t rmon_t_p512to1023;  /* MBAR_ETH + 0x238 */
  uint32_t rmon_t_p1024to2047; /* MBAR_ETH + 0x23C */
  uint32_t rmon_t_p_gte2048;   /* MBAR_ETH + 0x240 */
  uint32_t rmon_t_octets;      /* MBAR_ETH + 0x244 */
  uint32_t ieee_t_drop;        /* MBAR_ETH + 0x248 */
  uint32_t ieee_t_frame_ok;    /* MBAR_ETH + 0x24C */
  uint32_t ieee_t_1col;        /* MBAR_ETH + 0x250 */
  uint32_t ieee_t_mcol;        /* MBAR_ETH + 0x254 */
  uint32_t ieee_t_def;         /* MBAR_ETH + 0x258 */
  uint32_t ieee_t_lcol;        /* MBAR_ETH + 0x25C */
  uint32_t ieee_t_excol;       /* MBAR_ETH + 0x260 */
  uint32_t ieee_t_macerr;      /* MBAR_ETH + 0x264 */
  uint32_t ieee_t_cserr;       /* MBAR_ETH + 0x268 */
  uint32_t ieee_t_sqe;         /* MBAR_ETH + 0x26C */
  uint32_t t_fdxfc;            /* MBAR_ETH + 0x270 */
  uint32_t ieee_t_octets_ok;   /* MBAR_ETH + 0x274 */

  uint32_t res13[2];         /* MBAR_ETH + 0x278-27C */
  uint32_t rmon_r_drop;      /* MBAR_ETH + 0x280 */
  uint32_t rmon_r_packets;   /* MBAR_ETH + 0x284 */
  uint32_t rmon_r_bc_pkt;    /* MBAR_ETH + 0x288 */
  uint32_t rmon_r_mc_pkt;    /* MBAR_ETH + 0x28C */
  uint32_t rmon_r_crc_align; /* MBAR_ETH + 0x290 */
  uint32_t rmon_r_undersize; /* MBAR_ETH + 0x294 */
  uint32_t rmon_r_oversize;  /* MBAR_ETH + 0x298 */
  uint32_t rmon_r_frag;      /* MBAR_ETH + 0x29C */
  uint32_t rmon_r_jab;       /* MBAR_ETH + 0x2A0 */

  uint32_t rmon_r_resvd_0; /* MBAR_ETH + 0x2A4 */

  uint32_t rmon_r_p64;         /* MBAR_ETH + 0x2A8 */
  uint32_t rmon_r_p65to127;    /* MBAR_ETH + 0x2AC */
  uint32_t rmon_r_p128to255;   /* MBAR_ETH + 0x2B0 */
  uint32_t rmon_r_p256to511;   /* MBAR_ETH + 0x2B4 */
  uint32_t rmon_r_p512to1023;  /* MBAR_ETH + 0x2B8 */
  uint32_t rmon_r_p1024to2047; /* MBAR_ETH + 0x2BC */
  uint32_t rmon_r_p_gte2048;   /* MBAR_ETH + 0x2C0 */
  uint32_t rmon_r_octets;      /* MBAR_ETH + 0x2C4 */
  uint32_t ieee_r_drop;        /* MBAR_ETH + 0x2C8 */
  uint32_t ieee_r_frame_ok;    /* MBAR_ETH + 0x2CC */
  uint32_t ieee_r_crc;         /* MBAR_ETH + 0x2D0 */
  uint32_t ieee_r_align;       /* MBAR_ETH + 0x2D4 */
  uint32_t r_macerr;           /* MBAR_ETH + 0x2D8 */
  uint32_t r_fdxfc;            /* MBAR_ETH + 0x2DC */
  uint32_t ieee_r_octets_ok;   /* MBAR_ETH + 0x2E0 */

  uint32_t res14[7]; /* MBAR_ETH + 0x2E4-2FC */
#if 0
#if defined(CONFIG_MX25) || defined(CONFIG_MX53) || defined(CONFIG_MX6SL)
	uint16_t miigsk_cfgr;		/* MBAR_ETH + 0x300 */
	uint16_t res15[3];		/* MBAR_ETH + 0x302-306 */
	uint16_t miigsk_enr;		/* MBAR_ETH + 0x308 */
	uint16_t res16[3];		/* MBAR_ETH + 0x30a-30e */
	uint32_t res17[60];		/* MBAR_ETH + 0x300-3FF */
#else
	uint32_t res15[64];		/* MBAR_ETH + 0x300-3FF */
#endif
#endif
};

_Static_assert((sizeof(struct rbd) * RBD_COUNT +
                sizeof(struct tbd) * TBD_COUNT) <= 0x1000,
               "Expect rx+tx ring to fit in single 4K page");
_Static_assert((RBD_COUNT + TBD_COUNT) * PACKET_BUFFER_SIZE <= 0x200000,
               "Expect rx+tx buffers to fit in single 2MB page");

// Function declarations
char *ethertype_to_str(uint16_t ethertype);
uint16_t swap16(uint16_t v);

int mac_match(uint8_t *a, uint8_t *b);
void set_mac(uint8_t *dst, const uint8_t *src);
void get_mac_addr(volatile struct regs *reg, uint8_t *mac);
void dump_mac(uint8_t *mac);

bool ip_match(uint8_t *a, uint8_t *b);
void set_ip(uint8_t *dst, const uint8_t *src);
void get_ip_addr(uint8_t *ip);
void dump_ip(uint8_t *ip);

void dump_reg(const char *name, uint32_t val);
void dump_eth(const char *name, unsigned int x);

uint16_t cksum(uint8_t *data, size_t len);

// Utility functions
void fill_test_data(uint8_t *data, uint16_t len, uint8_t pattern_base);
void advance_buffer_index(unsigned *index, unsigned max_count);

// Packet construction functions
void setup_eth_header(struct eth_header *eth, const uint8_t *dest_mac,
                      const uint8_t *src_mac);
void setup_icmp_header(struct icmp *icmp, uint8_t type, uint8_t code,
                       uint16_t id);
void setup_ip_header(struct ip *ip_hdr, uint8_t protocol, uint16_t total_len,
                     const uint8_t *src_ip, const uint8_t *dest_ip);
void setup_udp_header(uint8_t *udp_start, uint16_t src_port, uint16_t dst_port,
                      uint16_t length);
void setup_rbd_entry(volatile struct rbd *rbd, unsigned index,
                     unsigned max_count, uint16_t packet_length);

/* Constant definitions - MAC and IP addresses */
const uint8_t outer_mac[6] = {0x00, 0x16, 0x3e, 0x12, 0x34, 0x56};
const uint8_t inner_mac[6] = {0x00, 0x16, 0x3e, 0xab, 0xcd, 0xef};
const uint8_t outer_ip[4] = {10, 141, 2, 80};
const uint8_t inner_ip[4] = {10, 141, 2, 81};

volatile uint64_t *shared_counter = (uint64_t *)(uintptr_t)0x1600000;
volatile uint32_t *eth_raw = (uint32_t *)(uintptr_t)0x2000000;

void dump_reg(const char *name, uint32_t val) {
  char buffer[8 + 3 + 1];
  buffer[0] = '0';
  buffer[1] = 'x';
  buffer[8 + 3 - 1] = 0;
  for (unsigned i = 8 + 1 + 1; i > 1; i--) {
    if (i == 6) {
      buffer[i] = '_';
    } else {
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

void dump_eth(const char *name, unsigned int x) {
  dump_reg(name, eth_raw[x / 4]);
}

uint16_t swap16(uint16_t v) { return ((v & 0xff) << 8) | (v >> 8); }

bool ip_match(uint8_t *a, uint8_t *b) {
  return ((a[0] == b[0]) && (a[1] == b[1]) && (a[2] == b[2]) && (a[3] == b[3]));
}

void set_mac(uint8_t *dst, const uint8_t *src) {
  for (unsigned i = 0; i < 6; i++) {
    dst[i] = src[i];
  }
}

void set_ip(uint8_t *dst, const uint8_t *src) {
  for (unsigned i = 0; i < 4; i++) {
    dst[i] = src[i];
  }
}

char *ethertype_to_str(uint16_t ethertype) {
  switch (ethertype) {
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

uint16_t cksum(uint8_t *d, size_t len) {
  uint32_t sum = 0; /* assume 32 bit long, 16 bit short */

  while (len > 1) {
    sum += *((uint16_t *)d);
    d += 2;
    len -= 2;
  }

  if (len > 0) { /* take care of left over byte */
    sum += (uint16_t)*d;
  }

  while (sum >> 16) {
    sum = (sum & 0xFFFF) + (sum >> 16);
  }

  return ~sum;
}

void get_mac_addr(volatile struct regs *reg, uint8_t *mac) {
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

int mac_match(uint8_t *m1, uint8_t *m2) {
  return ((m1[0] == m2[0]) && (m1[1] == m2[1]) && (m1[2] == m2[2]) &&
          (m1[3] == m2[3]) && (m1[4] == m2[4]) && (m1[5] == m2[5]));
}

void dump_mac(uint8_t *mac) {
  for (unsigned i = 0; i < 6; i++) {
    microkit_dbg_putc(hexchar((mac[i] >> 4) & 0xf));
    microkit_dbg_putc(hexchar(mac[i] & 0xf));
    if (i < 5) {
      microkit_dbg_putc(':');
    }
  }
}

void get_ip_addr(uint8_t *ip) {
  if (mycmp(microkit_name, "eth_outer") == 0) {
    set_ip(ip, outer_ip); // Use outer_ip constant
  } else if (mycmp(microkit_name, "eth_inner") == 0) {
    set_ip(ip, inner_ip); // Use inner_ip constant
  } else {
    // Default IP for unknown components
    ip[0] = 10;
    ip[1] = 141;
    ip[2] = 2;
    ip[3] = 100;
  }
}

void dump_ip(uint8_t *ip) {
  for (unsigned i = 0; i < 4; i++) {
    put8(ip[i]);
    if (i < 3) {
      microkit_dbg_putc('.');
    }
  }
}

void setup_icmp_header(struct icmp *icmp, uint8_t type, uint8_t code,
                       uint16_t id) {
  icmp->type = type;
  icmp->code = code;
  icmp->checksum = 0;
  icmp->rest_of_header = swap16(id);
}

void fill_test_data(uint8_t *data, uint16_t len, uint8_t pattern_base) {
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

void advance_buffer_index(unsigned *index, unsigned max_count) {
  (*index)++;
  if (*index >= max_count) {
    *index = 0;
  }
}

void setup_eth_header(struct eth_header *eth, const uint8_t *dest_mac,
                      const uint8_t *src_mac) {
  set_mac(eth->dest_mac, dest_mac);
  set_mac(eth->src_mac, src_mac);
  eth->ethertype = swap16(ETHERTYPE_IPV4);
}

void setup_ip_header(struct ip *ip_hdr, uint8_t protocol, uint16_t total_len,
                     const uint8_t *src_ip, const uint8_t *dest_ip) {
  ip_hdr->ver_ihl = 0x45; /* Version 4, header length 20 bytes */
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

void setup_udp_header(uint8_t *udp_start, uint16_t src_port, uint16_t dst_port,
                      uint16_t length) {
  uint16_t *udp_src_port = (uint16_t *)udp_start;
  uint16_t *udp_dst_port = (uint16_t *)(udp_start + 2);
  uint16_t *udp_length = (uint16_t *)(udp_start + 4);
  uint16_t *udp_checksum = (uint16_t *)(udp_start + 6);

  *udp_src_port = swap16(src_port);
  *udp_dst_port = swap16(dst_port);
  *udp_length = swap16(length);
  *udp_checksum = 0; /* Skip UDP checksum for simplicity */
}

void setup_rbd_entry(volatile struct rbd *rbd, unsigned index,
                     unsigned max_count, uint16_t packet_length) {
  /* Update receive buffer descriptor - simulate hardware reception */
  rbd[index].data_length = packet_length;
  rbd[index].flags = 0; /* Clear empty bit - packet ready for processing */
  if (index == max_count - 1) {
    rbd[index].flags |= (1 << 13); /* Set wrap bit for last buffer */
  }
}

#endif // ETHTYPE_H
