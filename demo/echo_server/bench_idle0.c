/*
 * bench_idle0.c — stub for the bench_idle0 protection domain.
 *
 * TODO: replace with the real sDDF implementation from
 * https://github.com/au-ts/sddf/tree/main/examples/echo_server
 */
#include <microkit.h>

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
