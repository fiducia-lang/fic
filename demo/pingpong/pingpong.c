/* Console output; compiled and linked beside the generated units. */
#include <microkit.h>

#include "pingpong.h"

void say_ping(void) {
    microkit_dbg_puts("ping\n");
}

void say_pong(void) {
    microkit_dbg_puts("pong\n");
}
