#include <stdint.h>

/* An inlined driver that prints itself: the .fi's dbg is the only output. */
int drv_poll(void) {
    microkit_dbg_puts("poll\n");
    return 0;
}
