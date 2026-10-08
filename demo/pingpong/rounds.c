/* The ping-pong demo's computation, in C with ACSL contracts. Frama-C
 * parses and proves this file, so it stays free of Microkit (pingpong.c).
 * ROUNDS is the .fis constant, from the generated header.
 */
#include <stdint.h>

#include "gen/types.h"

/* Count one bounce. The model asserts the `requires` at every call. */
/*@ requires 0 <= r && r < ROUNDS;
  @ ensures \result == r + 1;
  @ assigns \nothing;
  @*/
int64_t tally(int64_t r) { return r + 1; }

/* Serve again? Pure (`assigns \nothing`), so it may be a guard. */
/*@ requires 0 <= r;
  @ ensures \result == (r < ROUNDS ? 1 : 0);
  @ assigns \nothing;
  @*/
int64_t keep_playing(int64_t r) { return r < ROUNDS; }
