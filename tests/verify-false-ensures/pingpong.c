/* demo/pingpong's computation with one false `ensures` (keep_playing's
 * is inverted): Frama-C must refuse it, and `fire verify` must stop there.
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
  @ ensures \result == (r < ROUNDS ? 0 : 1);
  @ assigns \nothing;
  @*/
int64_t keep_playing(int64_t r) { return r < ROUNDS; }
