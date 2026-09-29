/* The ping-pong demo's computation, in C with ACSL contracts.
 *
 * Kept apart from pingpong.c on purpose. This file has no includes at all,
 * so Frama-C can parse it and prove these bodies against the contracts
 * above them; pingpong.c talks to Microkit and could not be analysed the
 * same way. `fire verify` sends exactly the files that carry an
 * annotation, so this one is proved and that one is left alone.
 *
 * The contracts sit on the definitions, so there is one copy of each: fic
 * reads them here (`import "rounds.c" as io;`) and Frama-C proves them
 * here. The round bound is not written in this file either — it is passed
 * in as `limit`, so the `.fis` constant ROUNDS stays the only place the
 * number lives.
 */

/*@ ensures \result == r + 1;
  @ assigns \nothing;
  @*/
int tally(int r) { return r + 1; }

/*@ ensures \result == (r < limit ? 1 : 0);
  @ assigns \nothing;
  @*/
int keep_playing(int r, int limit) { return r < limit; }
