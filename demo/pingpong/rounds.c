/* The ping-pong demo's computation, in C with ACSL contracts.
 *
 * No includes, so Frama-C can parse and prove it; pingpong.c talks to
 * Microkit and stays opaque. The round bound arrives as `limit`: the `.fis`
 * constant ROUNDS is its only copy.
 */

/*@ requires r < 2147483647;
  @ ensures \result == r + 1;
  @ assigns \nothing;
  @*/
int tally(int r) { return r + 1; }

/*@ ensures \result == (r < limit ? 1 : 0);
  @ assigns \nothing;
  @*/
int keep_playing(int r, int limit) { return r < limit; }
