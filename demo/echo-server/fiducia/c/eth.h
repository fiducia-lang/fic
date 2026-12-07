/* The virtio-net device, as sDDF's virtio driver drives it, one descriptor
 * at a time; fic moves the descriptors between it and the queues. */
#ifndef ETH_H
#define ETH_H

#include <stdbool.h>
#include <stdint.h>

#include "gen/types.h"

bool eth_setup(uintptr_t regs, uintptr_t hw_vaddr, uintptr_t hw_paddr);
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
