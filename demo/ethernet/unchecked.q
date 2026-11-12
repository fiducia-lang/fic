/* Further queries for demo/ethernet, NOT yet checked: the state space at
   the model's ring cap of 3 is too large (see README.md). They are kept
   here, outside spec/, so `fire verify` does not run them; check one with
   `fire verify demo/ethernet/ -q demo/ethernet/unchecked.q`. */

/* A frame crosses each way, keeping the network it came in on: eth_inner
   transmits one from the outer network, eth_outer one from the inner. */
E<> eth_inner.L7 && eth_inner.f.origin == ORIGIN_OUTER
E<> eth_outer.L7 && eth_outer.f.origin == ORIGIN_INNER

/* No lost wake-up: a parked receiver with a value waiting is always
   notified, on each of the four rings. */
A[] not (!pass.awake && q_o2p.length > 0 && !pend_o2p)
A[] not (!pass.awake && q_i2p.length > 0 && !pend_i2p)
A[] not (!eth_outer.awake && q_p2o.length > 0 && !pend_p2o)
A[] not (!eth_inner.awake && q_p2i.length > 0 && !pend_p2i)

/* No reflection: a frame goes only to the other network. Nothing from the
   outer network is ever on its way back to eth_outer, nor anything from the
   inner network to eth_inner. Frames carry their origin, set by eth_frame's
   contract and proved on eth.c. */
A[] not (eth_outer.f.origin == ORIGIN_OUTER || (exists (i : int[0, 2]) q_p2o_val[i].origin == ORIGIN_OUTER))
A[] not (eth_inner.f.origin == ORIGIN_INNER || (exists (i : int[0, 2]) q_p2i_val[i].origin == ORIGIN_INNER))

/* The timeout is set by call: gpt serves it, and runs its protected
   handler only while pass waits for the answer. */
E<> gpt.Serve
A[] (gpt.Serve || gpt.protected_L2 imply pass.call_arm)
