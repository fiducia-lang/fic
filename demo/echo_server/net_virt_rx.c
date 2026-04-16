/*
 * net_virt_rx.c — stub for net_virt_rx.
 * TODO: replace with sddf/network/components/virt_rx.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t ch_eth_virt_rx;
uint64_t ch_virt_rx_copy0;
uint64_t ch_virt_rx_copy1;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
