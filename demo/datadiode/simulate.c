/*
 * Simplified Network Traffic Simulator for Data Diode Testing
 *
 * This simulator operates without GPT timer dependency:
 * 1. Generates packets immediately in init()
 * 2. Uses simple counter-based packet generation
 * 3. Responds to notifications for ongoing packet generation
 */

#include "util.h"

#include "ethtype.h"
#include <microkit.h>
#include <stdbool.h>
#include <stdint.h>

uint64_t s2o;
uint64_t s2o2;

#define OUTER_INPUT_CH                                                         \
  s2o /* Channel to send packets to outer ethernet INPUT_CH */
#define SIM_IRQ_CH                                                             \
  s2o2 /* Channel to simulate hardware IRQ to outer ethernet                   \
        */

/* Configuration */
static const uint8_t *target_mac = outer_mac; /* Target MAC address */
static uint8_t our_mac[6] = {0x00, 0x16, 0x3e,
                             0xab, 0xcd, 0xef}; /* Our MAC address */
static const uint8_t *target_ip = outer_ip;     /* Target IP (outer eth) */
static uint8_t our_ip[4] = {10, 141, 2, 100};   /* Our IP address */

/* MAC and IP address constants */
static const uint8_t external_mac[6] = {0x02, 0x42, 0xac, 0x11,
                                        0x00, 0x02}; /* External source MAC */
static const uint8_t internal_mac[6] = {
    0x02, 0x42, 0xac, 0x11, 0x00, 0x03}; /* Internal destination MAC */
static const uint8_t internal_ip[4] = {10, 141, 2,
                                       200}; /* Internal destination IP */
static const uint8_t external_ip[4] = {192, 168, 1,
                                       50}; /* External source IP */

/* Shared buffers */
uint64_t output_buffer_vaddr; /* For shared memory transmission (INPUT_CH) */

/* Direct access to ethernet hardware buffers */
uintptr_t ring_buffer_vaddr;   /* Ring buffer with RBD/TBD descriptors */
uintptr_t packet_buffer_vaddr; /* Packet buffer with actual packet data */
uintptr_t ring_buffer_paddr;   /* Physical address of ring buffer */
uintptr_t packet_buffer_paddr; /* Physical address of packet buffer */

#define OUTPUT_BUFFER output_buffer_vaddr
/* Use existing definitions from util.h: BUFFER_SIZE, DATA_OFFSET, BUFFER_MAX */

/* Ring buffer management */
static unsigned output_index = 0; /* For shared memory packets */
static unsigned rx_sim_index = 0; /* For RX simulation packets */
static unsigned packet_counter = 0;
static unsigned timer_count = 0;          /* Simple timer counter */
static unsigned random_seed = 0x12345678; /* Simple PRNG seed */

/* Ethernet hardware structures */
volatile struct rbd *rbd; /* Receive Buffer Descriptors */
volatile struct tbd *tbd; /* Transmit Buffer Descriptors */

/* Simple pseudo-random number generator */
static uint32_t simple_rand(void) {
  random_seed =
      random_seed * 1664525 + 1013904223; /* Linear congruential generator */
  return random_seed;
}

/* Get a better distributed random number in range 0-99 */
static uint32_t get_packet_type(void) {
  /* Use upper bits for better distribution */
  uint32_t rand_val = simple_rand();
  return (rand_val >> 16) % 100; /* Use upper 16 bits for better distribution */
}

/* Generate packet destined for inner network (will pass through data diode) */
static void gen_forward(void) {
  /* Check if receive buffer descriptor is available */
  if (!(rbd[rx_sim_index].flags & (1 << 15))) {
    microkit_dbg_puts("SIMULATE: RX descriptor ");
    put8(rx_sim_index);
    microkit_dbg_puts(" not empty (flags=");
    puthex16(rbd[rx_sim_index].flags);
    microkit_dbg_puts("), dropping FORWARD packet\n");
    return;
  }

  /* Get packet buffer location for this descriptor */
  volatile uint8_t *packet_data =
      (volatile uint8_t *)(packet_buffer_vaddr +
                           (rx_sim_index * PACKET_BUFFER_SIZE));
  struct eth_header *eth = (struct eth_header *)packet_data;

  setup_eth_header(eth, inner_mac, external_mac);
  setup_ip_header((struct ip *)eth->payload, 17, 48, external_ip,
                  inner_ip); /* UDP protocol, total length 48 */
  ((struct ip *)eth->payload)->ident =
      swap16(packet_counter + 2000); /* Set unique ID */
  setup_udp_header(eth->payload + 20, 8080, 9090,
                   28); /* UDP header (8) + data (20) */

  /* Add test data */
  uint8_t *data = eth->payload + 20 + 8;
  fill_test_data(data, 20, 0x50); /* Pattern: PQRSTUVWXY... */

  uint16_t packet_length = 14 + 20 + 8 + 20; /* Ethernet + IP + UDP + data */

  /* Flush cache to ensure data is written to memory */
  seL4_ARM_VSpace_CleanInvalidate_Data(
      3, (uintptr_t)packet_data, ((uintptr_t)packet_data) + packet_length);
  /* Update receive buffer descriptor using common function */
  setup_rbd_entry(rbd, rx_sim_index, RBD_COUNT, packet_length);

#if 1
  microkit_dbg_puts(microkit_name);
  microkit_dbg_puts(": Generated FORWARD packet #");
  put8(packet_counter);
  microkit_dbg_puts(" for data diode forwarding\n");
#endif

  advance_buffer_index(&rx_sim_index, RBD_COUNT);
  microkit_notify(SIM_IRQ_CH);
}

/* Simulate hardware RX packet (ICMP ping from external network) */
static void gen_ping(void) {
  /* Check if receive buffer descriptor is available */
  if (!(rbd[rx_sim_index].flags & (1 << 15))) {
    microkit_dbg_puts("SIMULATE: RX descriptor ");
    put8(rx_sim_index);
    microkit_dbg_puts(" not empty (flags=");
    puthex16(rbd[rx_sim_index].flags);
    microkit_dbg_puts("), dropping PING packet\n");
    return;
  }

  /* Get packet buffer location for this descriptor */
  volatile uint8_t *packet_data =
      (volatile uint8_t *)(packet_buffer_vaddr +
                           (rx_sim_index * PACKET_BUFFER_SIZE));
  struct eth_header *eth = (struct eth_header *)packet_data;

  setup_eth_header(eth, target_mac, external_mac);
  setup_ip_header((struct ip *)eth->payload, 1, 28, external_ip,
                  target_ip); /* ICMP protocol, total length 28 */
  ((struct ip *)eth->payload)->ident =
      swap16(packet_counter); /* Set unique ID */

  /* Build ICMP header */
  struct icmp *icmp_hdr = (struct icmp *)(eth->payload + 20);
  setup_icmp_header(icmp_hdr, 8, 0, packet_counter); /* Echo request */
  icmp_hdr->checksum = cksum((uint8_t *)icmp_hdr, 8);

  uint16_t packet_length = 14 + 20 + 8; /* Ethernet + IP + ICMP headers */

  /* Flush cache to ensure data is written to memory */
  seL4_ARM_VSpace_CleanInvalidate_Data(
      3, (uintptr_t)packet_data, ((uintptr_t)packet_data) + packet_length);

  /* Update receive buffer descriptor using common function */
  setup_rbd_entry(rbd, rx_sim_index, RBD_COUNT, packet_length);

#if 1
  microkit_dbg_puts(microkit_name);
  microkit_dbg_puts(": Generated PING packet #");
  put8(packet_counter);
  microkit_dbg_puts(" (ICMP echo request)\n");
#endif

  advance_buffer_index(&rx_sim_index, RBD_COUNT);
  microkit_notify(SIM_IRQ_CH);
}

/* Generate data packet via shared memory (simulates internal component) */
static void gen_data(void) {
  volatile struct buffer_descriptor *bd =
      (void *)(uintptr_t)(OUTPUT_BUFFER + (BUFFER_SIZE * output_index));
  volatile uint8_t *packet_data =
      (void *)(uintptr_t)(OUTPUT_BUFFER + (BUFFER_SIZE * output_index) +
                          DATA_OFFSET);

  if (bd->flags == 1) {
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": Output buffer full, dropping data packet\n");
    return;
  }

  /* Setup packet headers */
  struct eth_header *eth = (struct eth_header *)packet_data;
  uint8_t external_mac[6] = {0x02, 0x00, 0x00,
                             0x00, 0x00, 0x01}; /* Different source MAC */
  uint8_t external_ip[4] = {192, 168, 1, 100};  /* External source IP */

  setup_eth_header(eth, target_mac, external_mac);
  setup_ip_header((struct ip *)eth->payload, 17, 48, external_ip,
                  internal_ip); /* UDP protocol, total length 48 */
  ((struct ip *)eth->payload)->ident =
      swap16(packet_counter + 1000); /* Set unique ID */
  setup_udp_header(eth->payload + 20, 12345, 54321,
                   28); /* UDP header (8) + data (20) */

  /* Add test data */
  uint8_t *data = eth->payload + 20 + 8;
  fill_test_data(data, 20, 0x40); /* Pattern: @ABCDEFGH... */

  /* Set buffer descriptor */
  bd->data_length = 14 + 20 + 8 + 20; /* Ethernet + IP + UDP + data */
  bd->flags = 1;                      /* Mark as ready */

#if 1
  microkit_dbg_puts(microkit_name);
  microkit_dbg_puts(": Generated DATA packet #");
  put8(packet_counter);
  microkit_dbg_puts(" (UDP via shared memory)\n");
#endif

  /* Advance output index */
  advance_buffer_index(&output_index, BUFFER_MAX);

  microkit_notify(OUTER_INPUT_CH);
}

/* Periodic packet generation function - can be called from any context */
static void gen_packet(void) {
  timer_count++;

  packet_counter++;

  /* 40% ping, 30% data packet, 30% passthrough packet */
  uint32_t packet_type = get_packet_type();

  /* Debug: show packet type distribution */
#if 1
  microkit_dbg_puts(microkit_name);
  microkit_dbg_puts(": packet_type=");
  put8(packet_type);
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
#else
  if (packet_type < 40) {
    gen_ping();
  } else if (packet_type < 70) {
    gen_data();
  } else {
    gen_forward();
  }
#endif
}

/* Initialization */
void init(void) {
  microkit_dbg_puts(microkit_name);
  microkit_dbg_puts(": Simple network traffic simulator initialized\n");

  output_index = 0;
  rx_sim_index = 0;
  packet_counter = 0;
  timer_count = 0;

  /* Initialize random seed with some variation */
  random_seed = 0x12345678 + (uint32_t)((uintptr_t)&output_index);

  /* Initialize ethernet hardware buffer pointers */
  rbd = (volatile struct rbd *)ring_buffer_vaddr;
  tbd = (volatile struct tbd *)(ring_buffer_vaddr +
                                (sizeof(struct rbd) * RBD_COUNT));

#if 0
    microkit_dgb_puts(microkit_name);
    microkit_dbg_puts(": Initialized hardware buffer access\n");
    microkit_dbg_puts("    -- RBD at ");
    puthex64((uint64_t)rbd);
    microkit_dbg_puts(", TBD at ");
    puthex64((uint64_t)tbd);
    microkit_dbg_puts("\n");
#endif

  for (int i = 0; i < 10; i++) {
    gen_packet();
  }
}

/* Handle notifications */
void notified(microkit_channel ch) {
  if (ch == OUTER_INPUT_CH) {
    /* Acknowledgment from outer ethernet INPUT_CH */
    microkit_dbg_puts("SIMULATE: Got INPUT_CH notification\n");
  } else if (ch == SIM_IRQ_CH) {
    /* Acknowledgment from outer ethernet IRQ_CH */
    microkit_dbg_puts("SIMULATE: Got IRQ_CH notification\n");
  } else {
    microkit_dbg_puts("SIMULATE: Unexpected notification on channel ");
    put8(ch);
    microkit_dbg_puts("\n");
  }
}
