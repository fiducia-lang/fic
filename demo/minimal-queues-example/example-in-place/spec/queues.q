/* Queries for `fire verify demo/minimal-queues-example/example-in-place/`.
   The copier holds nothing: what has arrived waits in its queue until the
   copier can use it. Q3 and Q4 FAIL, and are meant to: they are the states
   fic's rule on receives keeps out, which this copier is built on. Q5 is
   what holds instead. */

/* The only way to stop is the intended end: every frame with the client
   and every rx buffer home with virt. */
A[] (deadlock imply (client.got == FRAMES && virt.home == RX_BUFS))

/* Every run gets there. */
A<> (client.got == FRAMES && virt.home == RX_BUFS)

/* FAILS by design: a frame waits in rx_active, with no signal pending,
   while the copier sleeps until there is room for it. */
A[] not (!copy.awake && q_rx_active.length > 0 && !pend_rx_active)

/* FAILS by design: a free buffer waits in cli_free, with no signal
   pending, while the copier sleeps until a frame arrives. */
A[] not (!copy.awake && q_cli_free.length > 0 && !pend_cli_free)

/* The copier never sleeps, with no signal pending, when it could copy:
   whatever waits in one queue waits for the other. */
A[] not (!copy.awake && !pend_rx_active && !pend_cli_free && q_rx_active.length > 0 && q_cli_free.length > 0)
