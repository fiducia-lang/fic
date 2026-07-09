#include "util.h"

#include <microkit.h>

/* NOTE: assumes packet-buffer alignment, so unrolled 64-byte copies are
 * safe (reference implementation's mycpy). */
void mycpy(volatile void *dst, volatile const void *src, unsigned int length)
{
    volatile uint64_t *d = dst;
    volatile const uint64_t *s = src;
    unsigned i = 0;
    unsigned l = length / 64;
    if (length % 64) {
        l++;
    }
    while (l) {
        d[i] = s[i];
        d[i + 1] = s[i + 1];
        d[i + 2] = s[i + 2];
        d[i + 3] = s[i + 3];
        d[i + 4] = s[i + 4];
        d[i + 5] = s[i + 5];
        d[i + 6] = s[i + 6];
        d[i + 7] = s[i + 7];
        l--;
        i += 8;
    }
}

void advance_buffer_index(unsigned *index, unsigned max_count)
{
    (*index)++;
    if (*index >= max_count) {
        *index = 0;
    }
}

static char hexchar(unsigned int v)
{
    return v < 10 ? (char)('0' + v) : (char)('a' - 10 + v);
}

void put8(uint8_t x)
{
    char tmp[4];
    unsigned i = 3;
    tmp[3] = 0;
    do {
        tmp[--i] = (char)('0' + (x % 10));
        x /= 10;
    } while (x);
    microkit_dbg_puts(&tmp[i]);
}

void puthex16(uint16_t x)
{
    char buffer[7] = {'0', 'x'};
    for (unsigned i = 0; i < 4; i++) {
        buffer[2 + i] = hexchar((x >> (12 - 4 * i)) & 0xf);
    }
    buffer[6] = 0;
    microkit_dbg_puts(buffer);
}

void puthex64(uint64_t x)
{
    char buffer[19] = {'0', 'x'};
    for (unsigned i = 0; i < 16; i++) {
        buffer[2 + i] = hexchar((x >> (60 - 4 * i)) & 0xf);
    }
    buffer[18] = 0;
    microkit_dbg_puts(buffer);
}

uint64_t now(void)
{
    uint64_t r;
    __asm__ volatile("isb sy" : : : "memory");
    __asm__ volatile("mrs %0, cntpct_el0" : "=r"(r));
    return r;
}
