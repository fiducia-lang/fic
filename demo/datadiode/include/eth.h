/* NIC helpers shared by eth_outer and eth_inner, over virtio-net. */
#ifndef ETH_H
#define ETH_H

#include <stdbool.h>
#include <stdint.h>

#include "gen/types.h"

/* Bring up the `nth` virtio-net device in the shared MMIO window: the
 * slot it is in, or negative if it did not come up. */
int64_t eth_setup(int nth);

/* Read-and-acknowledge the device interrupt (once per notification). */
void eth_clear_irq(void);

/* Read and classify the next received frame; 0 if none. */
int64_t eth_poll(void);

/* Class of the current frame: 0 none, 1 forward across the diode,
 * 2 ARP request for us, 3 ICMP echo request for us. */
int64_t eth_pkt_kind(void);

/* Push the current frame onto o2d. */
void eth_stage_forward(void);

/* Build the ARP/ping reply for the current frame; returns its length. */
uint16_t eth_make_reply(void);

/* Transmit the reply built by eth_make_reply. */
void eth_send_frame(uint16_t len);

/* Transmit the payload of the d2i slot under the read cursor. */
void eth_send_slot(struct Slot m);

#endif /* ETH_H */
