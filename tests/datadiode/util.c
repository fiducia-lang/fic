#include "util.h"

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
