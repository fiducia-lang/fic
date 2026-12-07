/* The queue the three PDs share: sDDF's net queue cut down to what this
 * demo needs. A ring lives at the start of a memory region both its PDs
 * map; one PD only puts, the other only takes. */
#ifndef RING_H
#define RING_H

#include <stdbool.h>
#include <stdint.h>

#include "gen/types.h"

/* Whether the ring holds a value. Nothing is taken. The model reads the
 * contract as a choice: a value may or may not be there. */
/*@ ensures \result == 0 || \result == 1;
  @ assigns \nothing;
  @*/
bool ring_ready(uintptr_t ring);

/* Take the oldest value. Only after ring_ready said there is one. */
struct Desc ring_take(uintptr_t ring, uint8_t cap);

/* Add a value. Each ring has a slot for every buffer of its pool, so it
 * always fits; were the ring full, the value would be lost, as on one of
 * fic's own rings. */
void ring_put(uintptr_t ring, uint8_t cap, uint8_t buf, uint8_t frame);

#endif /* RING_H */
