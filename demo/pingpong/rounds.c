/* The ping-pong demo's computation, in C with ACSL contracts.
 *
 * Frama-C parses and proves this file, so it stays free of Microkit:
 * pingpong.c talks to the platform and stays opaque.
 *
 * ROUNDS comes from the .fis data layer through the generated header, so the
 * bound in the contracts is the same constant the system declares — there is
 * no second copy to drift. Under Frama-C the header declares it as a named
 * constant, so the contract reaches fic as `ROUNDS`, not as its value.
 */
#include <stdint.h>

#include "pingpong_types.h"

/* Count one bounce. The `ensures` is the summary of `evt tally`'s call:
 * `(rounds) + (1)`. The `requires` bounds the caller: Frama-C proves the
 * body against it, and the model asserts it at every call. */
/*@ requires 0 <= r && r < ROUNDS;
  @ ensures \result == r + 1;
  @ assigns \nothing;
  @*/
int64_t tally(int64_t r) { return r + 1; }

/* Serve again? The `ensures` summarises to `(rounds) < (ROUNDS)`;
 * `assigns \nothing` makes it pure, which is what lets fic accept it in a
 * guard position at all. */
/*@ requires 0 <= r;
  @ ensures \result == (r < ROUNDS ? 1 : 0);
  @ assigns \nothing;
  @*/
int64_t keep_playing(int64_t r) { return r < ROUNDS; }
