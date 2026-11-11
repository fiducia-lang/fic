/* NIC helpers shared by eth_outer and eth_inner, over virtio-net. */
#ifndef ETH_H
#define ETH_H

#include <stdbool.h>
#include <stdint.h>

#include "gen/types.h"

/* Bring up the `nth` virtio-net device in the shared MMIO window: the
 * slot it is in, or negative if it did not come up. */
int64_t eth_setup(int nth, uintptr_t dma_paddr);

/* Read-and-acknowledge the device interrupt (once per notification). */
void eth_clear_irq(void);

/* Read and classify the next received frame; false if none. The model
 * reads the contract as a choice: a frame may or may not have arrived. */
/*@ ensures \result == 0 || \result == 1; */
bool eth_poll(void);

/* Class of the current frame: 0 none, 1 forward across the diode,
 * 2 ARP request for us, 3 ICMP echo request for us. */
/*@ ensures 0 <= \result <= 3; */
int64_t eth_pkt_kind(void);

/* The current frame, to send on o2d. */
/*@ ensures \result.origin == origin; */
struct Frame eth_frame(uint8_t origin);

/* Build the ARP/ping reply to the current frame. Returns true if a reply
 * was built, false if the frame is shorter than its headers state. The model
 * reads the contract as a choice: a request may or may not get a reply. */
/*@ ensures \result == 0 || \result == 1; */
bool eth_make_reply(void);

/* Length of the reply eth_make_reply built; 0 if it built none. */
uint16_t eth_reply_len(void);

/* Transmit the reply built by eth_make_reply, if there is one. */
void eth_send_frame(uint16_t len);

/* Transmit a frame received on d2i. */
void eth_send_frame_value(struct Frame f);

#endif /* ETH_H */
