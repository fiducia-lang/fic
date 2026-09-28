/* User-authored UPPAAL queries for the Pancake ping-pong demo — run with
   `fire verify demo/pingpongpan/` (this file is the conventional
   <src>/<name>.q that fire verify picks up).

   These are the same four properties as `demo/pingpong`, but they now rest
   on a different foundation. There, `rounds` was incremented by a Fiducia
   assignment and the guard was a Fiducia expression, so the model was
   self-contained. Here both come from Pancake: the model's
   `rounds = (rounds) + (1)` is `tally`'s `ensures`, and the guard
   `(rounds) < (ROUNDS)` is `keep_playing`'s. `fire verify` proves those two
   contracts with pancake2viper *before* running these queries, so a PASS
   below is a statement about the compiled Pancake code, not about a
   hand-written model of it.

   ping<->pong is a 2-cycle in the channel graph, so WF2 is bypassed via
   [run.target] allow_wf2_cycles in fire.toml — these queries are the
   deadlock authority that justifies that bypass.

   Note on formula 1: the rally is *bounded* — after ROUNDS, `keep_playing`
   is false, ping stops serving and both PDs go quiescent. That terminal
   state has no enabled transition, which UPPAAL reports as `deadlock`. It
   is the intended end, not a bug, so the property is deadlock-freedom
   *except* at completion, not a blanket `A[] not deadlock`. */

/* Deadlock-freedom modulo intended termination: the only reachable
   quiescent state is the completed rally (rounds == ROUNDS). Any other
   deadlock — e.g. a reply with no taker mid-bounce — is a real bug. */
A[] (deadlock imply ping.rounds == ROUNDS)

/* The rally can run to completion: ping tallies all ROUNDS bounces. This is
   the property that `tally`'s contract carries: without the `ensures`, the
   model could not count at all. */
E<> ping.rounds == ROUNDS

/* Boundedness — the bounce never overshoots its ROUNDS budget. This is
   `keep_playing`'s contract doing the work; Viper proves the Pancake code
   really implements that predicate. */
A[] ping.rounds <= ROUNDS

/* Pong actually plays: it reaches the location right after say_pong, i.e.
   it received the ball and is about to return it. Location names follow
   the Ccfg numbering (head 0, exit 1, fresh from 2). */
E<> pong.L3
