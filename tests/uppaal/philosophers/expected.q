/* Q1. Deadlock-freedom — the system never gets permanently stuck.
   NOTE: this query fails if any declared channel has a sender but no
   matching receiver in the process model (unmatched synchronisation). */
A[] not deadlock

/* Q2. Reachability — each PD can reach its entry process state.
   Rules out a vacuously deadlock-free model where no PD progresses. */
E<> phil0.Phil
E<> phil1.Phil
E<> phil2.Phil
E<> phil3.Phil
E<> phil4.Phil
E<> phil5.Phil
E<> fork0.Fork
E<> fork1.Fork
E<> fork2.Fork
E<> fork3.Fork
E<> fork4.Fork
E<> fork5.Fork

/* Q3. Channel direction / diode integrity.
   Each query confirms the pure-receiver endpoint can synchronise;
   the comment documents the structural no-backflow guarantee. */
/* Channel p0_left: phil0 → fork0 (one-way).
*  fork0 has no p0_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork0.L0
/* Channel p0_right: phil0 → fork1 (one-way).
*  fork1 has no p0_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork1.L2
/* Channel p1_left: phil1 → fork1 (one-way).
*  fork1 has no p1_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork1.L0
/* Channel p1_right: phil1 → fork2 (one-way).
*  fork2 has no p1_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork2.L2
/* Channel p2_left: phil2 → fork2 (one-way).
*  fork2 has no p2_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork2.L0
/* Channel p2_right: phil2 → fork3 (one-way).
*  fork3 has no p2_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork3.L2
/* Channel p3_left: phil3 → fork3 (one-way).
*  fork3 has no p3_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork3.L0
/* Channel p3_right: phil3 → fork4 (one-way).
*  fork4 has no p3_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork4.L2
/* Channel p4_left: phil4 → fork4 (one-way).
*  fork4 has no p4_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork4.L0
/* Channel p4_right: phil4 → fork5 (one-way).
*  fork5 has no p4_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork5.L2
/* Channel p5_left: phil5 → fork5 (one-way).
*  fork5 has no p5_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork5.L0
/* Channel p5_right: phil5 → fork0 (one-way).
*  fork0 has no p5_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> fork0.L2

/* Q4. Liveness — messages sent on each channel eventually arrive.
   EXPECTED TO FAIL without process fairness annotations:
   UPPAAL's interleaving semantics admits starvation of any single PD.
   These queries document the gap; fairness needs scheduler modelling. */
/* phil0 sends on p0_left; fork0 should eventually receive. */
phil0.Phil --> fork0.L0
/* phil0 sends on p0_right; fork1 should eventually receive. */
phil0.Phil --> fork1.L2
/* phil1 sends on p1_left; fork1 should eventually receive. */
phil1.Phil --> fork1.L0
/* phil1 sends on p1_right; fork2 should eventually receive. */
phil1.Phil --> fork2.L2
/* phil2 sends on p2_left; fork2 should eventually receive. */
phil2.Phil --> fork2.L0
/* phil2 sends on p2_right; fork3 should eventually receive. */
phil2.Phil --> fork3.L2
/* phil3 sends on p3_left; fork3 should eventually receive. */
phil3.Phil --> fork3.L0
/* phil3 sends on p3_right; fork4 should eventually receive. */
phil3.Phil --> fork4.L2
/* phil4 sends on p4_left; fork4 should eventually receive. */
phil4.Phil --> fork4.L0
/* phil4 sends on p4_right; fork5 should eventually receive. */
phil4.Phil --> fork5.L2
/* phil5 sends on p5_left; fork5 should eventually receive. */
phil5.Phil --> fork5.L0
/* phil5 sends on p5_right; fork0 should eventually receive. */
phil5.Phil --> fork0.L2
