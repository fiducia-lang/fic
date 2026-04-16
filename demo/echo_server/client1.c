/*
 * client1.c — stub for client1 (echo server client 1).
 * TODO: replace with sddf/examples/echo_server/echo.c (patched as echo1)
 */
#include <microkit.h>
#include <stdint.h>

uint64_t ch_serial_virt_c1;
uint64_t ch_copy1_client1;
uint64_t ch_virt_tx_client1;
uint64_t ch_timer_client1;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
