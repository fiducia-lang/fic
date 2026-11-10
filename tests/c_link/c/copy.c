#include <stdbool.h>
#include <stddef.h>

#include "copy.h"

int memcmp(const void *a, const void *b, size_t n);
void *memset(void *s, int c, size_t n);
void *memmove(void *d, const void *s, size_t n);

bool same(void)
{
    char a[8], b[8];
    memset(a, 1, sizeof a);
    memmove(b, a, sizeof b);
    return memcmp(a, b, sizeof a) == 0;
}
