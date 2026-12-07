/* Queries for `fire verify demo/copier/`. The four queues are worked by C,
   so the model does not hold them: by its contract each ring_ready is a free
   choice, and a ring may or may not hold a value whatever was put on it.
   What is checked is the signalling and the copier's policy, for every
   answer the rings could give; that a frame put on a queue comes off it is
   not. Each two-way channel is a cycle, so WF2 is bypassed (fire.toml) and
   the first query decides deadlock freedom. Every query holds with WAIT at
   0 and at 1; one that names WAIT says something for one setting only. */

/* No PD is ever stuck half way: when none can run, all four wait at their
   heads, with no signal pending. */
A[] (deadlock imply (wire.Notified && virt.Notified && copy.Notified && client.Notified))

/* A PD that waits has woken every neighbour it put something out for, and
   virt has answered the wire. */
A[] (virt.Notified imply (!virt.queued && !virt.arrived))
A[] (copy.Notified imply (!copy.for_client && !copy.for_virt))
A[] (client.Notified imply !client.returned)

/* The copier takes a frame and a client buffer only after it has seen both
   (L5: after take_both), and it can. */
A[] (copy.L5 imply (copy.has_frame && copy.has_buf))
E<> copy.L5

/* It ends a pass only when it saw no frame or, with WAIT == 1, a frame and
   no buffer for it. */
A[] (copy.WakeClient imply (!copy.has_frame || (WAIT == 1 && !copy.has_buf)))

/* WAIT == 1: a frame can be left queued. */
E<> (WAIT == 0 || (copy.WakeClient && copy.has_frame))

/* A pass that has so far only dropped has virt to wake and not the client.
   WAIT == 0: that can happen. WAIT == 1: it never does. */
E<> (WAIT == 1 || (copy.Drain && copy.for_virt && !copy.for_client))
A[] ((copy.Drain && copy.for_virt && !copy.for_client) imply WAIT == 0)

/* virt never sends more than FRAMES, and the system can come to rest with
   all of them sent. */
A[] virt.sent <= FRAMES
E<> (deadlock && virt.sent == FRAMES)
