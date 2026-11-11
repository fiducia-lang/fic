/* C's memory routines for a protection domain, which has no libc, and a
 * typed byte copy. fic compiles mem.c into every PD; each contract here is
 * proved of its body by Frama-C's WP, in fic's own tests.
 *
 * The five standard routines take `void *`, which WP's typed memory model
 * follows only for `char` data: a caller holding `uint8_t *` cannot prove
 * their `requires`. `fi_copy_bytes` is for that caller. */
#ifndef FI_MEM_H
#define FI_MEM_H

#include <stddef.h>
#include <stdint.h>

/*@ requires \valid((char *)dst + (0 .. n - 1));
    requires \valid_read((const char *)src + (0 .. n - 1));
    requires \separated((char *)dst + (0 .. n - 1), (const char *)src + (0 .. n - 1));
    assigns ((char *)dst)[0 .. n - 1] \from ((const char *)src)[0 .. n - 1];
    assigns \result \from dst;
    ensures \forall integer i; 0 <= i < n ==> ((char *)dst)[i] == \old(((const char *)src)[i]);
    ensures \result == dst; */
void *memcpy(void *dst, const void *src, size_t n);

/* As memcpy, and the regions may overlap. */
/*@ requires \valid((char *)dst + (0 .. n - 1));
    requires \valid_read((const char *)src + (0 .. n - 1));
    assigns ((char *)dst)[0 .. n - 1] \from ((const char *)src)[0 .. n - 1];
    assigns \result \from dst;
    ensures \forall integer i; 0 <= i < n ==> ((char *)dst)[i] == \old(((const char *)src)[i]);
    ensures \result == dst; */
void *memmove(void *dst, const void *src, size_t n);

/*@ requires \valid((char *)s + (0 .. n - 1));
    assigns ((char *)s)[0 .. n - 1] \from c;
    assigns \result \from s;
    ensures \forall integer i; 0 <= i < n ==> ((char *)s)[i] == (char)c;
    ensures \result == s; */
void *memset(void *s, int c, size_t n);

/* Zero exactly when the regions hold the same bytes; otherwise the sign of
 * the first difference, as unsigned bytes, which the contract leaves out. */
/*@ requires \valid_read((const char *)a + (0 .. n - 1));
    requires \valid_read((const char *)b + (0 .. n - 1));
    assigns \result \from ((const char *)a)[0 .. n - 1], ((const char *)b)[0 .. n - 1];
    ensures \result == 0 <==>
        (\forall integer i; 0 <= i < n ==> ((const char *)a)[i] == ((const char *)b)[i]); */
int memcmp(const void *a, const void *b, size_t n);

/*@ requires \valid_read((const char *)a + (0 .. n - 1));
    requires \valid_read((const char *)b + (0 .. n - 1));
    assigns \result \from ((const char *)a)[0 .. n - 1], ((const char *)b)[0 .. n - 1];
    ensures \result == 0 <==>
        (\forall integer i; 0 <= i < n ==> ((const char *)a)[i] == ((const char *)b)[i]); */
int bcmp(const void *a, const void *b, size_t n);

/* Copy `n` bytes between regions that do not overlap. */
/*@ requires \valid(dst + (0 .. n - 1));
    requires \valid_read(src + (0 .. n - 1));
    requires \separated(dst + (0 .. n - 1), src + (0 .. n - 1));
    assigns dst[0 .. n - 1] \from src[0 .. n - 1];
    ensures \forall integer i; 0 <= i < n ==> dst[i] == \old(src[i]); */
void fi_copy_bytes(uint8_t *dst, const uint8_t *src, size_t n);

#endif /* FI_MEM_H */
