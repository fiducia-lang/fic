/* Shared low-level helpers for the datadiode drivers.
 *
 * Narrow, parameter-matching functions only — no init()/notified(); the
 * generated per-PD units own the Microkit entry points (#239).
 */
#ifndef UTIL_H
#define UTIL_H

#include <stdint.h>

/* Copy between packet buffers. Assumes 64-byte-aligned regions, so the
 * copy is unrolled in 64-byte blocks (from the reference implementation). */
void mycpy(volatile void *dst, volatile const void *src, unsigned int length);

/* Advance a ring index with wrap-around. */
void advance_buffer_index(unsigned *index, unsigned max_count);

#endif /* UTIL_H */
