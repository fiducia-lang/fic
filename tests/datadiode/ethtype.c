#include "ethtype.h"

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

/* Mark one receive descriptor as holding a frame — the simulator's
 * stand-in for hardware DMA reception. */
void setup_rbd_entry(volatile struct rbd *rbd, unsigned index, unsigned max_count,
                     uint16_t packet_length)
{
    rbd[index].data_length = packet_length;
    rbd[index].flags = 0; /* clear empty bit — packet ready */
    if (index == max_count - 1) {
        rbd[index].flags |= (1 << 13); /* wrap */
    }
}
