/*
 * ethernet_driver.c — stub for ethernet_driver.
 * TODO: replace with sddf/drivers/network/virtio/mmio/ethernet.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t irq_ch;
uint64_t ch_eth_virt_rx;
uint64_t ch_eth_virt_tx;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
