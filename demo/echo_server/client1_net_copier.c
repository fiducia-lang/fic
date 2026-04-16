/*
 * client1_net_copier.c — stub for client1_net_copier.
 * TODO: replace with sddf/network/components/network_copy.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t ch_virt_rx_copy1;
uint64_t ch_copy1_client1;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
