/*
 * serial_virt_tx.c — stub for serial_virt_tx.
 * TODO: replace with sddf/serial/components/virt_tx.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t ch_serial_drv_virt;
uint64_t ch_serial_virt_c0;
uint64_t ch_serial_virt_c1;
uint64_t ch_serial_virt_bench;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
