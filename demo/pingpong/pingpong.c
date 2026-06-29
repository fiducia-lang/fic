/* Ping-pong console driver. Separate translation unit: the fic-generated PD
 * units #include "pingpong.h" and this file is compiled + linked beside them. */
#include <microkit.h>

#include "pingpong.h"

void say_ping(void) {
    microkit_dbg_puts("ping\n");
}

void say_pong(void) {
    microkit_dbg_puts("pong\n");
}
