/* Shared low-level helpers for the datadiode drivers.
 *
 * Narrow, parameter-matching functions only — no init()/notified(); the
 * generated per-PD units own the Microkit entry points (#239).
 */
#ifndef UTIL_H
#define UTIL_H

#include <stdint.h>

/* Plain shared-memory slot ring (the simulate → eth_outer input path;
 * pre-diode, so not a fic channel buffer): descriptor at each
 * BUFFER_SIZE-stride slot base, payload at +DATA_OFFSET. flags: 1 = full,
 * 0 = empty. Matches the baseline implementation's util.h protocol. */
#define BUFFER_SIZE (2 * 1024)
#define DATA_OFFSET 64
#define BUFFER_MAX 1024

struct buffer_descriptor {
    uint16_t data_length;
    uint16_t flags;
};

/* Copy between packet buffers. Assumes 64-byte-aligned regions, so the
 * copy is unrolled in 64-byte blocks (from the reference implementation). */
void mycpy(volatile void *dst, volatile const void *src, unsigned int length);

/* Advance a ring index with wrap-around. */
void advance_buffer_index(unsigned *index, unsigned max_count);

/* Debug-log number formatting (microkit_dbg_puts-based). */
void put8(uint8_t x);
void puthex16(uint16_t x);
void puthex64(uint64_t x);

/* Generic-timer counter (cntpct_el0) — the conformance/perf timestamp. */
uint64_t now(void);

#endif /* UTIL_H */
