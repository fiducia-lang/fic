#ifndef UTIL_H
#define UTIL_H

#include <stddef.h>
#include <stdint.h>

/* eth_outer's own addresses; frames to any other MAC are forwarded. */
extern const uint8_t fic_eth_mac[6];
extern const uint8_t fic_eth_ip[4];

uint16_t swap16(uint16_t v);
int mac_match(const uint8_t *a, const uint8_t *b);
void set_mac(uint8_t *dst, const uint8_t *src);
void set_ip(uint8_t *dst, const uint8_t *src);
uint16_t cksum(const uint8_t *data, size_t len);

#endif /* UTIL_H */
