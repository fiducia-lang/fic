/* Q1. Deadlock-freedom — the headline check. */
A[] not deadlock

/* Q2. Reachability sanity — each PD with a boolean activity flag
   can reach the active state. Rules out a vacuously deadlock-free
   model in which no PD ever progresses. */
E<> phil0.eating
E<> phil1.eating
E<> phil2.eating
E<> phil3.eating
E<> phil4.eating
E<> phil5.eating

/* Q3. Fairness / liveness — once a PD reaches the head of its
   entry process it eventually reaches its active state.
   EXPECTED TO FAIL without process fairness annotations:
   UPPAAL's interleaving semantics admits traces that starve
   any single PD. Included to flag the gap; a real liveness
   story needs explicit fairness modelling or scheduler
   instrumentation. */
phil0.Phil --> phil0.eating
phil1.Phil --> phil1.eating
phil2.Phil --> phil2.eating
phil3.Phil --> phil3.eating
phil4.Phil --> phil4.eating
phil5.Phil --> phil5.eating
