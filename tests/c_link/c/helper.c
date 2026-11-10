#include "helper.h"

void *memset(void *s, int c, size_t n);

void fill(char *s, size_t n)
{
    memset(s, 1, n);
}
