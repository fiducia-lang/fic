/* The virtio-net device, as sDDF's virtio driver drives it, one descriptor
 * at a time; fic moves the descriptors between it and the queues. */
#ifndef ETH_H
#define ETH_H

#include <stdbool.h>
#include <stdint.h>

#include "gen/types.h"

/* Where a virtq is: its descriptor table (with a virtio-net header a
 * descriptor after it), its avail ring and its used ring, a region each,
 * given by its address here and its io address. Both before eth_setup. */
void eth_rx_virtq(uintptr_t desc, uintptr_t desc_io, uintptr_t avail, uintptr_t avail_io, uintptr_t used,
                  uintptr_t used_io);
void eth_tx_virtq(uintptr_t desc, uintptr_t desc_io, uintptr_t avail, uintptr_t avail_io, uintptr_t used,
                  uintptr_t used_io);
bool eth_setup(uintptr_t regs);
void eth_ack_isr(void);
bool eth_rx_room(void);
bool eth_tx_room(void);
/* A buffer onto a virtq's avail ring. The NIC is told by a kick, not here. */
void eth_rx_put(struct Buf b);
void eth_tx_put(struct Buf b);
/* The kick: tells the NIC to look at a virtq's avail ring (a write to its
 * QueueNotify register). */
void eth_rx_kick(void);
void eth_tx_kick(void);
bool eth_rx_done(void);
bool eth_tx_done(void);
struct Buf eth_rx_take(void);
struct Buf eth_tx_take(void);

#endif
