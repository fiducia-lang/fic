/*
 * bench_idle0.c — stub for bench_idle0 (idle CPU utilisation thread).
 * TODO: replace with sddf/benchmark/idle.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t ch_idle_bench;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
