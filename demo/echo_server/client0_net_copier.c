/*
 * client0_net_copier.c — stub for client0_net_copier.
 * TODO: replace with sddf/network/components/network_copy.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t ch_virt_rx_copy0;
uint64_t ch_copy0_client0;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
