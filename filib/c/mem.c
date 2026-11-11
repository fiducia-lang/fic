/* The bodies of mem.h: byte loops, each with the invariant its contract
 * needs. Plain on purpose: one byte at a time is what WP proves without a
 * model of word access, and every loop is right for `n == 0` and for
 * `dst == src`, both of which a compiler may ask of memcpy. */
#include "mem.h"

void *memcpy(void *dst, const void *src, size_t n)
{
    char *d = dst;
    const char *s = src;
    /*@ loop invariant 0 <= i <= n;
        loop invariant \forall integer k; 0 <= k < i ==> d[k] == \at(((const char *)src)[k], Pre);
        loop assigns i, d[0 .. n - 1];
        loop variant n - i; */
    for (size_t i = 0; i < n; i++) {
        d[i] = s[i];
    }
    return dst;
}

/* Forwards when the destination starts at or before the source, backwards
 * otherwise, so a byte is read before the copy overwrites it. */
void *memmove(void *dst, const void *src, size_t n)
{
    char *d = dst;
    const char *s = src;
    if (d <= s) {
        /*@ loop invariant 0 <= i <= n;
            loop invariant \forall integer k; 0 <= k < i ==> d[k] == \at(((const char *)src)[k], Pre);
            loop invariant \forall integer k; i <= k < n ==> s[k] == \at(((const char *)src)[k], Pre);
            loop assigns i, d[0 .. n - 1];
            loop variant n - i; */
        for (size_t i = 0; i < n; i++) {
            d[i] = s[i];
        }
    } else {
        /*@ loop invariant 0 <= i <= n;
            loop invariant \forall integer k; i <= k < n ==> d[k] == \at(((const char *)src)[k], Pre);
            loop invariant \forall integer k; 0 <= k < i ==> s[k] == \at(((const char *)src)[k], Pre);
            loop assigns i, d[0 .. n - 1];
            loop variant i; */
        for (size_t i = n; i > 0; i--) {
            d[i - 1] = s[i - 1];
        }
    }
    return dst;
}

void *memset(void *s, int c, size_t n)
{
    char *p = s;
    /*@ loop invariant 0 <= i <= n;
        loop invariant \forall integer k; 0 <= k < i ==> p[k] == (char)c;
        loop assigns i, p[0 .. n - 1];
        loop variant n - i; */
    for (size_t i = 0; i < n; i++) {
        p[i] = (char)c;
    }
    return s;
}

int memcmp(const void *a, const void *b, size_t n)
{
    const char *x = a;
    const char *y = b;
    /*@ loop invariant 0 <= i <= n;
        loop invariant \forall integer k; 0 <= k < i ==> x[k] == y[k];
        loop assigns i;
        loop variant n - i; */
    for (size_t i = 0; i < n; i++) {
        if (x[i] != y[i]) {
            return (unsigned char)x[i] < (unsigned char)y[i] ? -1 : 1;
        }
    }
    return 0;
}

int bcmp(const void *a, const void *b, size_t n)
{
    return memcmp(a, b, n);
}

void fi_copy_bytes(uint8_t *dst, const uint8_t *src, size_t n)
{
    /*@ loop invariant 0 <= i <= n;
        loop invariant \forall integer k; 0 <= k < i ==> dst[k] == \at(src[k], Pre);
        loop assigns i, dst[0 .. n - 1];
        loop variant n - i; */
    for (size_t i = 0; i < n; i++) {
        dst[i] = src[i];
    }
}
