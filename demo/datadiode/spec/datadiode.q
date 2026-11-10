/* Queries for `fire verify demo/datadiode/`. Each buffered channel is a
   queue of its length, the signal word and Microkit's pending bit, at most
   3 long in the model; the Environment raises each NIC's IRQ for ever, as
   inject.py keeps feeding frames, masked until the driver acks it, as seL4
   does (#355, #601). */

/* Never stuck: the device always has a move unless a driver never takes or
   never acks its IRQ, so a deadlock would be a stuck driver. */
A[] not deadlock

/* A frame crosses each hop: dd takes one from o2d, eth_inner one from d2i. */
E<> dd.L2
E<> eth_inner.Deliver

/* No lost wake-up: a parked receiver with a value waiting is always
   notified. A receiver stuck this way is not a deadlock, since eth_outer
   keeps running; these two catch it. */
A[] not (!dd.awake && q_o2d.length > 0 && !pend_o2d)
A[] not (!eth_inner.awake && q_d2i.length > 0 && !pend_d2i)

/* Secrecy: no Low PD, and nothing in o2d, ever holds a frame that came in
   on the inner (High) network. Frames carry the NIC they came in on, set by
   eth_frame's contract and proved on eth.c. */
A[] not (eth_outer.frame.origin == ORIGIN_INNER || dd.f.origin == ORIGIN_INNER || (exists (i : int[0, 2]) q_o2d_val[i].origin == ORIGIN_INNER))

/* The origin travels: dd receives a frame tagged with the outer network. */
E<> dd.f.origin == ORIGIN_OUTER

