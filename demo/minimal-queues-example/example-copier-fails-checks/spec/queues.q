/* Queries for
   `fire verify demo/minimal-queues-example/example-copier-fails-checks/`:
   those of ../example-internal-buffer/spec/queues.q that apply to a copier
   which holds nothing. The first two hold, as in this small system the
   copier still finishes. The last two FAIL, and are meant to: each finds
   the copier asleep with a message queued and no signal pending, the state
   that fic's rule on receives keeps out by construction. */

/* The only way to stop is the intended end: every frame with the client
   and every rx buffer home with virt. */
A[] (deadlock imply (client.got == FRAMES && virt.home == RX_BUFS))

/* Every run gets there. */
A<> (client.got == FRAMES && virt.home == RX_BUFS)

/* FAILS: the copier sleeps in Fill, waiting for a free buffer, while a
   frame waits in rx_active with no signal pending. */
A[] not (!copy.awake && q_rx_active.length > 0 && !pend_rx_active)

/* FAILS: the copier sleeps at its head, waiting for a frame, while the free
   buffer waits in cli_free with no signal pending. sDDF's copier leaves free
   buffers queued in just this way. */
A[] not (!copy.awake && q_cli_free.length > 0 && !pend_cli_free)
