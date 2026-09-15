/* FFI shim for ivpump.pnk, paired with it by name (`ivpump.pnk` →
 * `ivpump_ffi.c`) and compiled into both PDs. A Pancake `@act(c, clen, a,
 * alen)` call lands here as `ffiact`; the command travels in `alen`. */
#include <microkit.h>

#define CMD_DEGAS 1
#define CMD_INFUSE 2

void ffiact(unsigned char *c, long clen, unsigned char *a, long alen)
{
    (void)c;
    (void)clen;
    (void)a;
    switch (alen) {
    case CMD_DEGAS:
        microkit_dbg_puts("pump: degas line\n");
        break;
    case CMD_INFUSE:
        microkit_dbg_puts("pump: start infusion\n");
        break;
    default:
        microkit_dbg_puts("pump: unknown command\n");
        break;
    }
}
