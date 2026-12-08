/* The virtio-net device, as sDDF's virtio driver drives it, one descriptor
 * at a time; fic moves the descriptors between it and the queues. */
#ifndef ETH_H
#define ETH_H

#include <stdbool.h>
#include <stdint.h>

#include "gen/types.h"

/* The NIC's rings are in four regions, each given by its address here and
 * its io address: an avail region holds a virtq's descriptor table and avail
 * ring, a used region its used ring. */
bool eth_setup(uintptr_t regs, uintptr_t rx_avail, uintptr_t rx_avail_io, uintptr_t rx_used, uintptr_t rx_used_io,
               uintptr_t tx_avail, uintptr_t tx_avail_io, uintptr_t tx_used, uintptr_t tx_used_io);
void eth_ack_isr(void);
bool eth_rx_room(void);
bool eth_tx_room(void);
void eth_rx_put(struct Buf b);
void eth_tx_put(struct Buf b);
bool eth_rx_done(void);
bool eth_tx_done(void);
struct Buf eth_rx_take(void);
struct Buf eth_tx_take(void);

#endif
