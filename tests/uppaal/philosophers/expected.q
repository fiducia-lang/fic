/* Q1. Deadlock-freedom — the system never gets permanently stuck.
   NOTE: this query fails if any declared channel has a sender but no
   matching receiver in the process model (unmatched synchronisation). */
A[] not deadlock

/* Q2. Reachability — each PD can reach its entry process state.
   Rules out a vacuously deadlock-free model where no PD progresses. */
E<> Phil0.Phil
E<> Phil1.Phil
E<> Phil2.Phil
E<> Phil3.Phil
E<> Phil4.Phil
E<> Phil5.Phil
E<> Fork0.Fork
E<> Fork1.Fork
E<> Fork2.Fork
E<> Fork3.Fork
E<> Fork4.Fork
E<> Fork5.Fork

/* Q3. Channel direction / diode integrity.
   Each query confirms the pure-receiver endpoint can synchronise;
   the comment documents the structural no-backflow guarantee. */
/* Channel p0_left: Phil0 → Fork0 (one-way).
*  Fork0 has no p0_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork0.L0
/* Channel p0_right: Phil0 → Fork1 (one-way).
*  Fork1 has no p0_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork1.L2
/* Channel p1_left: Phil1 → Fork1 (one-way).
*  Fork1 has no p1_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork1.L0
/* Channel p1_right: Phil1 → Fork2 (one-way).
*  Fork2 has no p1_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork2.L2
/* Channel p2_left: Phil2 → Fork2 (one-way).
*  Fork2 has no p2_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork2.L0
/* Channel p2_right: Phil2 → Fork3 (one-way).
*  Fork3 has no p2_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork3.L2
/* Channel p3_left: Phil3 → Fork3 (one-way).
*  Fork3 has no p3_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork3.L0
/* Channel p3_right: Phil3 → Fork4 (one-way).
*  Fork4 has no p3_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork4.L2
/* Channel p4_left: Phil4 → Fork4 (one-way).
*  Fork4 has no p4_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork4.L0
/* Channel p4_right: Phil4 → Fork5 (one-way).
*  Fork5 has no p4_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork5.L2
/* Channel p5_left: Phil5 → Fork5 (one-way).
*  Fork5 has no p5_left! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork5.L0
/* Channel p5_right: Phil5 → Fork0 (one-way).
*  Fork0 has no p5_right! transitions — it is a pure receiver.
*  Structural guarantee: information cannot flow back on this channel. */
E<> Fork0.L2

/* Q4. Liveness — messages sent on each channel eventually arrive.
   EXPECTED TO FAIL without process fairness annotations:
   UPPAAL's interleaving semantics admits starvation of any single PD.
   These queries document the gap; fairness needs scheduler modelling. */
/* Phil0 sends on p0_left; Fork0 should eventually receive. */
Phil0.Phil --> Fork0.L0
/* Phil0 sends on p0_right; Fork1 should eventually receive. */
Phil0.Phil --> Fork1.L2
/* Phil1 sends on p1_left; Fork1 should eventually receive. */
Phil1.Phil --> Fork1.L0
/* Phil1 sends on p1_right; Fork2 should eventually receive. */
Phil1.Phil --> Fork2.L2
/* Phil2 sends on p2_left; Fork2 should eventually receive. */
Phil2.Phil --> Fork2.L0
/* Phil2 sends on p2_right; Fork3 should eventually receive. */
Phil2.Phil --> Fork3.L2
/* Phil3 sends on p3_left; Fork3 should eventually receive. */
Phil3.Phil --> Fork3.L0
/* Phil3 sends on p3_right; Fork4 should eventually receive. */
Phil3.Phil --> Fork4.L2
/* Phil4 sends on p4_left; Fork4 should eventually receive. */
Phil4.Phil --> Fork4.L0
/* Phil4 sends on p4_right; Fork5 should eventually receive. */
Phil4.Phil --> Fork5.L2
/* Phil5 sends on p5_left; Fork5 should eventually receive. */
Phil5.Phil --> Fork5.L0
/* Phil5 sends on p5_right; Fork0 should eventually receive. */
Phil5.Phil --> Fork0.L2
