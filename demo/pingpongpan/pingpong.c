/* FFI shims for pingpong.pnk.
 *
 * CakeML compiles each `@name(c, clen, a, alen)` call in the Pancake code to
 * a call of `ffiname(c, clen, a, alen)`; fic compiles this file, paired with
 * the .pnk by name, and links it into every PD that imports it.
 */
#include <microkit.h>

/* `@dbg(0, 0, 0, MSG)`: the message arrives in `alen`. The values mirror
 * pingpong.pnk's MSG_PING and MSG_PONG. */
void ffidbg(unsigned char *c, long clen, unsigned char *a, long alen)
{
    (void)c;
    (void)clen;
    (void)a;
    switch (alen) {
    case 1:
        microkit_dbg_puts("ping\n");
        break;
    case 2:
        microkit_dbg_puts("pong\n");
        break;
    default:
        microkit_dbg_puts("pingpong: unknown @dbg message\n");
        break;
    }
}
