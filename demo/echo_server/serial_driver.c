/*
 * serial_driver.c — stub for serial_driver.
 * TODO: replace with sddf/drivers/serial/arm/uart.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t irq_ch;
uint64_t ch_serial_drv_virt;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
