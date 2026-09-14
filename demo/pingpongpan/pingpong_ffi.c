/* FFI shims for pingpong.pnk. Paired with the Pancake import by name
 * (`pingpong.pnk` → `pingpong_ffi.c`) and compiled and linked alongside the
 * generated PD units.
 *
 * A Pancake `@name(c, clen, a, alen)` call lands in C as
 * `void ffiname(unsigned char *c, long clen, unsigned char *a, long alen)`:
 * two byte buffers with their lengths. Pancake has no string literals, so
 * the demo passes a message id in the last slot rather than a buffer — the
 * idiom sDDF's Pancake components use for small scalars.
 */
#include <microkit.h>

#define MSG_PING 1
#define MSG_PONG 2

void ffidbg(unsigned char *c, long clen, unsigned char *a, long alen)
{
    (void)c;
    (void)clen;
    (void)a;
    switch (alen) {
    case MSG_PING:
        microkit_dbg_puts("ping\n");
        break;
    case MSG_PONG:
        microkit_dbg_puts("pong\n");
        break;
    default:
        microkit_dbg_puts("pingpong: unknown message\n");
        break;
    }
}
