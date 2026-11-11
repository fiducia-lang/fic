/* Queries for `fire verify demo/timer/`. The Environment raises IRQ 30 for
   ever, masked until the PD acks it, as seL4 does; the model raises it
   whether or not the timer came up, an over-approximation. Each call of
   timer_rearm asserts its contract's `requires`, so a run that broke it
   would stop verifyta with an assertion failure. */

/* Never stuck. */
A[] not deadlock

/* Both outcomes of timer_init's contract are explored. */
E<> timer.up && timer.Notified
E<> !timer.up && timer.Notified

/* Every interrupt is handled: once raised, the PD re-arms (L3 is after
   `tick`) before taking another. */
irq_30_pend --> timer.L3

/* No interrupt is lost: back at its head, the PD holds the IRQ masked only
   while one is pending, so it has acked every one it took. */
A[] (timer.Notified && irq_30_masked imply irq_30_pend)
