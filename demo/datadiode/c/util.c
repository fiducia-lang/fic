#include "header/util.h"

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

/* Same values the baseline observes on QEMU, for log comparability. */
const uint8_t fic_eth_mac[6] = {0x00, 0x16, 0x3e, 0x12, 0x34, 0x56};
const uint8_t fic_eth_ip[4] = {10, 141, 2, 80};

uint16_t swap16(uint16_t v)
{
    return (uint16_t)(((v & 0xff) << 8) | (v >> 8));
}

int mac_match(const uint8_t *a, const uint8_t *b)
{
    for (unsigned i = 0; i < 6; i++) {
        if (a[i] != b[i]) {
            return 0;
        }
    }
    return 1;
}

void set_mac(uint8_t *dst, const uint8_t *src)
{
    for (unsigned i = 0; i < 6; i++) {
        dst[i] = src[i];
    }
}

bool ip_match(const uint8_t *a, const uint8_t *b)
{
    for (unsigned i = 0; i < 4; i++) {
        if (a[i] != b[i]) {
            return false;
        }
    }
    return true;
}

void set_ip(uint8_t *dst, const uint8_t *src)
{
    for (unsigned i = 0; i < 4; i++) {
        dst[i] = src[i];
    }
}

/* RFC 1071 internet checksum. */
uint16_t cksum(const uint8_t *d, size_t len)
{
    uint32_t sum = 0;
    while (len > 1) {
        sum += (uint32_t)((d[0] << 8) | d[1]);
        d += 2;
        len -= 2;
    }
    if (len) {
        sum += (uint32_t)(d[0] << 8);
    }
    while (sum >> 16) {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    return swap16((uint16_t)~sum);
}
