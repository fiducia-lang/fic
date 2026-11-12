/* Queries for `fire verify demo/ethernet/`. Each buffered channel is a
   queue of its length, the signal word and Microkit's pending bit, at most
   3 long in the model; the Environment raises each IRQ for ever, as inject.py
   and the timer keep them coming, masked until its PD acks it, as seL4 does. */

/* Never stuck. */
A[] not deadlock
