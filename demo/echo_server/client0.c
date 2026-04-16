/*
 * client0.c — stub for client0 (echo server client 0).
 * TODO: replace with sddf/examples/echo_server/echo.c (patched as echo0)
 */
#include <microkit.h>
#include <stdint.h>

uint64_t ch_client0_bench_start;
uint64_t ch_client0_bench_stop;
uint64_t ch_serial_virt_c0;
uint64_t ch_copy0_client0;
uint64_t ch_virt_tx_client0;
uint64_t ch_timer_client0;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
