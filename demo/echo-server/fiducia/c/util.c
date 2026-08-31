#include "c/util.h"
#include <microkit.h>

char hexchar(unsigned int v)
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

 void put16(uint16_t x)
{
    char tmp[8];
    unsigned i = 7;
    tmp[7] = 0;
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