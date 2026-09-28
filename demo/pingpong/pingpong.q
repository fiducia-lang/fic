/* User-authored UPPAAL queries for the ping-pong demo — run with
   `fire verify demo/pingpong/` (this file is the conventional
   <src>/<name>.q that fire verify picks up).

   ping<->pong is a 2-cycle in the channel graph, so WF2 is bypassed via
   [run.target] allow_wf2_cycles in fire.toml — these queries are the
   deadlock authority that justifies that bypass.

   STATUS (verifyta, UPPAAL 5.0): all four formulas hold. Each template is
   the PD's handler loop: the @bind(microkit.init) process runs once from
   the initial location (committed, so boot is atomic) and falls through
   to the @bind(microkit.notified) head; notified's exit rejoins its head
   for the next invocation. So Init serves the first ball, then both PDs
   run their notified loop and the bounce proceeds to completion.

   Note on formula 1: the rally is *bounded* — after ROUNDS, ping stops
   serving and both PDs go quiescent. That terminal state has no enabled
   transition, which UPPAAL reports as `deadlock`. It is the intended end,
   not a bug, so the property is deadlock-freedom *except* at completion,
   not a blanket `A[] not deadlock`. */

/* Deadlock-freedom modulo intended termination: the only reachable
   quiescent state is the completed rally (rounds == ROUNDS). Any other
   deadlock — e.g. a reply with no taker mid-bounce — is a real bug. */
A[] (deadlock imply ping.rounds == ROUNDS)

/* The rally can run to completion: ping tallies all ROUNDS bounces. */
E<> ping.rounds == ROUNDS

/* Boundedness — the bounce never overshoots its ROUNDS budget (matches the
   "bounded so it terminates" claim in the .fis). */
A[] ping.rounds <= ROUNDS

/* Pong actually plays: it reaches the location right after say_pong, i.e.
   it received the ball and is about to return it. Location names follow
   the Ccfg numbering (head 0, exit 1, fresh from 2). */
E<> pong.L3
