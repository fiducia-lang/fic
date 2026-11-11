#ifndef UTIL_H
#define UTIL_H

#include <stddef.h>
#include <stdint.h>

/* eth_outer's own addresses; frames to any other MAC are forwarded. */
extern const uint8_t fic_eth_mac[6];
extern const uint8_t fic_eth_ip[4];

/* The contracts say what each helper reads and writes, which is what its
 * callers' proofs rest on; `fire verify` proves them on util.c. */

/*@ assigns \nothing; */
uint16_t swap16(uint16_t v);

/*@ requires \valid_read(a + (0 .. 5)) && \valid_read(b + (0 .. 5));
    assigns \nothing; */
int mac_match(const uint8_t *a, const uint8_t *b);

/*@ requires \valid(dst + (0 .. 5)) && \valid_read(src + (0 .. 5));
    assigns dst[0 .. 5]; */
void set_mac(uint8_t *dst, const uint8_t *src);

/*@ requires \valid(dst + (0 .. 3)) && \valid_read(src + (0 .. 3));
    assigns dst[0 .. 3]; */
void set_ip(uint8_t *dst, const uint8_t *src);

/*@ requires \valid_read(data + (0 .. len - 1));
    assigns \nothing; */
uint16_t cksum(const uint8_t *data, size_t len);

/* Copy `n` bytes. In place of `memcpy`, whose `void *` WP cannot follow
 * back to the bytes it was given. */
/*@ requires \valid(dst + (0 .. n - 1)) && \valid_read(src + (0 .. n - 1));
    assigns dst[0 .. n - 1]; */
void copy_bytes(uint8_t *dst, const uint8_t *src, size_t n);

#endif /* UTIL_H */
