/* Queries for
   `fire verify demo/minimal-queues-example/example-internal-buffer/`.
   Each active queue and its free queue are a channel cycle, so WF2 is
   skipped (fire.toml) and these queries decide deadlock freedom. Each ring
   is a queue of its length, the signal word and Microkit's pending bit,
   with as many slots as its pool has buffers. */

/* The only way to stop is the intended end: every frame with the client,
   every rx buffer home with virt and the client buffer free with the
   copier. A buffer lost at a full ring, or a PD left asleep with a value
   queued, would stop the run short of that. */
A[] (deadlock imply (client.got == FRAMES && virt.home == RX_BUFS && copy.frames == 0 && copy.spares == CLI_BUFS))

/* Every run gets there. */
A<> (client.got == FRAMES && virt.home == RX_BUFS)

/* The copier waits both ways, in its own state: both frames taken and no
   client buffer to copy into (sDDF drops them), and the client buffer taken
   with no frame to copy (sDDF leaves it in the free queue). */
E<> (copy.frames == 2 && copy.spares == 0)
E<> (copy.frames == 0 && copy.spares == 1)

/* It never holds more than there is. */
A[] (copy.frames <= RX_BUFS && copy.spares <= CLI_BUFS)

/* No lost wake-up: a parked copier with a value in either queue is always
   notified. */
A[] not (!copy.awake && q_rx_active.length > 0 && !pend_rx_active)
A[] not (!copy.awake && q_cli_free.length > 0 && !pend_cli_free)
