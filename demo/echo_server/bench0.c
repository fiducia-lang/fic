/*
 * bench0.c — stub for bench0 (benchmark coordination PD).
 * TODO: replace with sddf/benchmark/benchmark.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t ch_idle_bench;
uint64_t ch_client0_bench_start;
uint64_t ch_client0_bench_stop;
uint64_t ch_serial_virt_bench;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
