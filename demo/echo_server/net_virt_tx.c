/*
 * net_virt_tx.c — stub for net_virt_tx.
 * TODO: replace with sddf/network/components/virt_tx.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t ch_eth_virt_tx;
uint64_t ch_virt_tx_client0;
uint64_t ch_virt_tx_client1;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
