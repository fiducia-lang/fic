/* Queries for `fire verify demo/copier-pancake/`, on the model fic
   generates from the program. Every ring here is worked by ring.pnk, so in
   the model a send or a receive is not one step: it is the loads and stores
   fic prescribes for a ring, one transition each, and the three PDs
   interleave between any two of them.

   `q_c.length` is the count of ring c. `q_c.sending` holds from the put of
   a send on c until that send returns: the value is in the ring, and its
   sender has yet to look at the flag and notify. */

/* Nothing ever stops. */
A[] not deadlock

/* No wake-up is lost: no PD sleeps, with no signal pending, while it could
   run and no sender is on its way to notify it. For the copier that is both
   rings holding a value. */
A[] not (!copy.awake && !pend_rx_active && !pend_cli_free && q_rx_active.length > 0 && q_cli_free.length > 0 && !q_rx_active.sending && !q_cli_free.sending)
A[] not (!virt.awake && !pend_rx_free && q_rx_free.length > 0 && !q_rx_free.sending)
A[] not (!client.awake && !pend_cli_active && q_cli_active.length > 0 && !q_cli_active.sending)

/* The join's second receive never waits (L2: after rx_active?f): a free
   buffer is there whenever the copier has taken a frame. */
A[] (copy.L2 imply q_cli_free.length > 0)

/* So its take never finds the ring empty, where the C would hang. The model
   does not make that a deadlock: this query is what says it. */
A[] not copy.L2_cli_free_empty

/* The values are the ones sent: an rx ring that holds both rx buffers holds
   two different ones. */
A[] (q_rx_active.length == 2 imply q_rx_active_val[0] != q_rx_active_val[1]) && (q_rx_free.length == 2 imply q_rx_free_val[0] != q_rx_free_val[1])

/* It does wait in place: a frame waits in rx_active, its sender done and no
   signal pending, while the copier sleeps until there is room for it. */
E<> (!copy.awake && !pend_rx_active && q_rx_active.length > 0 && !q_rx_active.sending)

/* And a free buffer waits in cli_free while the copier sleeps until a
   frame arrives. */
E<> (!copy.awake && !pend_cli_free && q_cli_free.length > 0 && !q_cli_free.sending)

/* The buffers go round: a frame is copied and reaches the client, and an
   rx buffer comes home and goes out again. */
E<> copy.copied
E<> client.got
E<> virt.refilled

/* Why `sending` is in the queries above. Between a put and its sender's
   look at the flag, both rings hold a value while the copier sleeps and
   nothing is pending. That state is reached, and it is no lost wake-up: the
   sender goes on to notify. */
E<> (!copy.awake && !pend_rx_active && !pend_cli_free && q_rx_active.length > 0 && q_cli_free.length > 0)

/* A wake-up can come for nothing: the copier took the frame before its
   sender notified. */
E<> (!copy.awake && pend_rx_active && q_rx_active.length == 0)

/* One wake-up can take two notifications; `notified` then runs twice. */
E<> copy.owed == 2
