#ifndef UTIL_H
#define UTIL_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define BUFFER_SIZE (2 * 1024)
#define DATA_OFFSET 64

#define BUFFER_MAX 1024

struct buffer_descriptor {
  uint16_t data_length;
  uint16_t flags;
};

char decchar(unsigned int v);
void put8(uint8_t x);
char hexchar(unsigned int v);
void puthex16(uint16_t x);
void puthex32(uint32_t x);
void puthex64(uint64_t x);
void mycpy(volatile void *dst, volatile void *src, unsigned int length);
int mycmp(char *a, char *b);
unsigned int slen(const char *c);
static void dump_hex(const uint8_t *d, unsigned int length);

#include <microkit.h>

char decchar(unsigned int v) { return '0' + v; }

void put8(uint8_t x) {
  char tmp[4];
  unsigned i = 3;
  tmp[3] = 0;
  do {
    uint8_t c = x % 10;
    tmp[--i] = decchar(c);
    x /= 10;
  } while (x);
  microkit_dbg_puts(&tmp[i]);
}

char hexchar(unsigned int v) { return v < 10 ? '0' + v : ('a' - 10) + v; }

void puthex16(uint16_t x) {
  char buffer[7];
  buffer[0] = '0';
  buffer[1] = 'x';
  buffer[2] = hexchar((x >> 12) & 0xf);
  buffer[3] = hexchar((x >> 8) & 0xf);
  buffer[4] = hexchar((x >> 4) & 0xf);
  buffer[5] = hexchar(x & 0xf);
  buffer[6] = 0;
  microkit_dbg_puts(buffer);
}

void puthex32(uint32_t x) {
  char buffer[11];
  buffer[0] = '0';
  buffer[1] = 'x';
  buffer[2] = hexchar((x >> 28) & 0xf);
  buffer[3] = hexchar((x >> 24) & 0xf);
  buffer[4] = hexchar((x >> 20) & 0xf);
  buffer[5] = hexchar((x >> 16) & 0xf);
  buffer[6] = hexchar((x >> 12) & 0xf);
  buffer[7] = hexchar((x >> 8) & 0xf);
  buffer[8] = hexchar((x >> 4) & 0xf);
  buffer[9] = hexchar(x & 0xf);
  buffer[10] = 0;
  microkit_dbg_puts(buffer);
  microkit_dbg_puts(" : ");
  microkit_dbg_put32(x);
}

void puthex64(uint64_t x) {
  char buffer[19];
  buffer[0] = '0';
  buffer[1] = 'x';
  buffer[2] = hexchar((x >> 60) & 0xf);
  buffer[3] = hexchar((x >> 56) & 0xf);
  buffer[4] = hexchar((x >> 52) & 0xf);
  buffer[5] = hexchar((x >> 48) & 0xf);
  buffer[6] = hexchar((x >> 44) & 0xf);
  buffer[7] = hexchar((x >> 40) & 0xf);
  buffer[8] = hexchar((x >> 36) & 0xf);
  buffer[9] = hexchar((x >> 32) & 0xf);
  buffer[10] = hexchar((x >> 28) & 0xf);
  buffer[11] = hexchar((x >> 24) & 0xf);
  buffer[12] = hexchar((x >> 20) & 0xf);
  buffer[13] = hexchar((x >> 16) & 0xf);
  buffer[14] = hexchar((x >> 12) & 0xf);
  buffer[15] = hexchar((x >> 8) & 0xf);
  buffer[16] = hexchar((x >> 4) & 0xf);
  buffer[17] = hexchar(x & 0xf);
  buffer[18] = 0;
  microkit_dbg_puts(buffer);
}

/* NOTE: This assumes we are copying to / from packet buffers, so we know we can
 * doing unrolled copies */
void mycpy(volatile void *dst, volatile void *src, unsigned int length) {
  volatile uint64_t *d = dst;
  volatile uint64_t *s = src;
  int i = 0;
  int l = length / 64;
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

int mycmp(char *a, char *b) {
  int i = 0;
  do {
    if (a[i] != b[i]) {
      return -1;
    }
    i++;
  } while (a[i] != 0);
  return 0;
}

unsigned int slen(const char *c) {
  unsigned int i = 0;
  while (*c != 0) {
    i++;
    c++;
  }

  return i;
}

static void dump_hex(const uint8_t *d, unsigned int length) {
  unsigned int i = 0;
  while (length) {
    puthex16(i);
    microkit_dbg_puts(": ");
    while (length) {
      microkit_dbg_putc(hexchar((d[i] >> 4) & 0xf));
      microkit_dbg_putc(hexchar(d[i] & 0xf));
      length--;
      i++;
      if (i % 16 == 0) {
        microkit_dbg_putc('\n');
        break;
      } else {
        microkit_dbg_putc(' ');
      }
    }
  }
  if (i % 16) {
    microkit_dbg_putc('\n');
  }
}
#ifdef __cplusplus
}
#endif

#endif
