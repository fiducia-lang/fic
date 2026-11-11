#include "util.h"

const uint8_t fic_eth_mac[6] = {0x00, 0x16, 0x3e, 0x12, 0x34, 0x56};
const uint8_t fic_eth_ip[4] = {10, 141, 2, 80};

uint16_t swap16(uint16_t v)
{
    return (uint16_t)(((v & 0xffu) << 8) | (v >> 8));
}

int mac_match(const uint8_t *a, const uint8_t *b)
{
    /*@ loop invariant 0 <= i <= 6;
        loop assigns i;
        loop variant 6 - i; */
    for (unsigned i = 0; i < 6; i++) {
        if (a[i] != b[i]) {
            return 0;
        }
    }
    return 1;
}

void set_mac(uint8_t *dst, const uint8_t *src)
{
    /*@ loop invariant 0 <= i <= 6;
        loop assigns i, dst[0 .. 5];
        loop variant 6 - i; */
    for (unsigned i = 0; i < 6; i++) {
        dst[i] = src[i];
    }
}

void set_ip(uint8_t *dst, const uint8_t *src)
{
    /*@ loop invariant 0 <= i <= 4;
        loop assigns i, dst[0 .. 3];
        loop variant 4 - i; */
    for (unsigned i = 0; i < 4; i++) {
        dst[i] = src[i];
    }
}

/* RFC 1071 internet checksum. */
uint16_t cksum(const uint8_t *d, size_t len)
{
    uint32_t sum = 0;
    /*@ loop invariant len <= \at(len, Pre);
        loop invariant d == \at(d, Pre) + (\at(len, Pre) - len);
        loop assigns sum, d, len;
        loop variant len; */
    while (len > 1) {
        sum += ((uint32_t)d[0] << 8) | d[1];
        d += 2;
        len -= 2;
    }
    if (len) {
        sum += (uint32_t)d[0] << 8;
    }
    /* Fold the carries back in: each pass makes `sum` smaller. */
    /*@ loop assigns sum;
        loop variant sum; */
    while (sum > 0xffff) {
        sum = (sum % 0x10000) + (sum / 0x10000);
    }
    return swap16((uint16_t)~sum);
}

void copy_bytes(uint8_t *dst, const uint8_t *src, size_t n)
{
    /*@ loop invariant 0 <= i <= n;
        loop assigns i, dst[0 .. n - 1];
        loop variant n - i; */
    for (size_t i = 0; i < n; i++) {
        dst[i] = src[i];
    }
}
