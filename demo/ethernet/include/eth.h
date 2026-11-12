/* NIC helpers shared by eth_outer and eth_inner, over virtio-net: every
 * frame received goes to `pass`, every frame from `pass` is transmitted.
 * Reduced from demo/datadiode's eth.h: no classification, no replies. */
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

/* Read the next received frame; false if none. The model reads the
 * contract as a choice: a frame may or may not have arrived. */
/*@ ensures \result == 0 || \result == 1; */
bool eth_poll(void);

/* The frame eth_poll read, to send to `pass`, tagged with the network it
 * came in on. */
/*@ ensures \result.origin == origin; */
struct Frame eth_frame(uint8_t origin);

/* Transmit a frame received from `pass`; its length is clamped to the
 * frame's buffer, whatever the sender stated. */
void eth_send_frame_value(struct Frame f);

#endif /* ETH_H */
