/* Queries for `fire verify demo/minimal-queues-example/example-drop/`.
   The system runs for ever. The copier waits for frames only: a free client
   buffer it looks for, and drops the frame if there is none. fic accepts
   the program by rule; these queries check the same things on the model,
   and that the copier does both copy and drop. */

/* Nothing ever stops. */
A[] not deadlock

/* No wake-up is lost: no PD sleeps, with no signal pending, while it could
   run. For virt that is a burst and a buffer to put its first frame in. */
A[] not (!copy.awake && !pend_rx_active && q_rx_active.length > 0)
A[] not (!virt.awake && !pend_arrived && !pend_rx_free && q_arrived.length > 0 && q_rx_free.length > 0)
A[] not (!client.awake && !pend_cli_active && q_cli_active.length > 0)
A[] not (!wire.awake && !pend_again && q_again.length > 0)

/* A free buffer can wait in cli_free, with no signal pending, while the
   copier sleeps: the copier does not wait for it, so nothing is lost. */
E<> (!copy.awake && !pend_cli_free && q_cli_free.length > 0)

/* The copier copies, and it drops. */
E<> copy.copied
E<> copy.dropped

/* The buffers go round: a frame reaches the client, an rx buffer comes
   home and goes out again, and a second burst arrives. */
E<> client.got
E<> virt.refilled
E<> wire.burst
