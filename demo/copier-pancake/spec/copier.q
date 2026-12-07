/* Queries for `fire verify demo/copier-pancake/`: those of
   demo/minimal-queues-example/example-in-place, unchanged, since the model
   of a ring does not depend on what works it. The system runs for ever,
   and the copier holds nothing: what has arrived waits in its queue until
   the copier can use it. fic accepts the program by rule; these queries
   check the same things on the model, and that the copier does wait in
   place. */

/* Nothing ever stops. */
A[] not deadlock

/* No wake-up is lost: no PD sleeps, with no signal pending, while it could
   run. For the copier that is both rings holding a value. */
A[] not (!copy.awake && !pend_rx_active && !pend_cli_free && q_rx_active.length > 0 && q_cli_free.length > 0)
A[] not (!virt.awake && !pend_rx_free && q_rx_free.length > 0)
A[] not (!client.awake && !pend_cli_active && q_cli_active.length > 0)

/* The join's second receive never waits (L2: after rx_active?f): a free
   buffer is there whenever the copier has taken a frame. */
A[] (copy.L2 imply q_cli_free.length > 0)

/* It does wait in place: a frame waits in rx_active, with no signal
   pending, while the copier sleeps until there is room for it. */
E<> (!copy.awake && !pend_rx_active && q_rx_active.length > 0)

/* And a free buffer waits in cli_free while the copier sleeps until a
   frame arrives. */
E<> (!copy.awake && !pend_cli_free && q_cli_free.length > 0)

/* The buffers go round: a frame is copied and reaches the client, and an
   rx buffer comes home and goes out again. */
E<> copy.copied
E<> client.got
E<> virt.refilled
