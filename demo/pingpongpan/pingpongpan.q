/* Queries for `fire verify demo/pingpongpan/`. ping<->pong is a 2-cycle, so
   WF2 is bypassed (fire.toml) and these queries decide deadlock freedom. */

/* The only deadlock is the finished rally: after ROUNDS both PDs wait. */
A[] (deadlock imply ping.rounds == ROUNDS)

/* The rally can finish. */
E<> ping.rounds == ROUNDS

/* It never overshoots. */
A[] ping.rounds <= ROUNDS

/* Pong receives the ball (L2: after the receive). */
E<> pong.L2

/* The rally finishes on every path: no PD idles while it can move, so the
   ball is always delivered. */
A<> ping.rounds == ROUNDS
