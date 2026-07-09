/* ====================================================================
   echo_server.q — UPPAAL queries for the Fiducia echo-server model.

   Run with:   verifyta -q echo_server.xml echo_server.q

   The same queries are also embedded in echo_server.xml under <queries>;
   this file exists for command-line use of `verifyta`. Keep them in
   sync if you change one.
   ==================================================================== */

/* Q1. Application-layer deadlock-freedom (CoreFi Theorem 4.1).
   This is THE property the Fiducia type-checker would discharge by
   Wf1+Wf2+Wf3. UPPAAL exhaustively confirms it on this finite
   instance with QUEUE_CAPACITY=2. */
A[] not deadlock

/* Q2. Reachability — the system can in fact transmit. Rules out a
   degenerate model where verifyta vacuously satisfies Q1 by never
   moving. */
E<> client_tx_buf > 0

/* Q3. The paired free/active queues for RX between driver and virt_rx
   can both be simultaneously full. This is the cycle in the channel
   dependency graph that CoreFi Wf2 (as currently stated) rejects
   (FIDUCIA-TODO §3). UPPAAL still proves Q1 because the bounded
   buffers break the cycle — empirical justification for FIDUCIA-TODO
   resolution R2 / R3. */
E<> (eth_rx_active_buf == 2 && eth_rx_free_buf == 2)

/* Q4. Buffer bounds — trivially true given UPPAAL's int-range types,
   but acts as a fast smoke test if a guard is ever dropped. */
A[] (eth_rx_active_buf <= 2 && eth_rx_free_buf <= 2 &&
     eth_tx_active_buf <= 2 && eth_tx_free_buf <= 2 &&
     virt_rx_active_buf <= 2 && virt_rx_free_buf <= 2 &&
     copy_active_buf <= 2 && copy_free_buf <= 2 &&
     client_tx_buf <= 2 && virt_tx_done_buf <= 2 &&
     irq_rx_buf <= 1 && irq_tx_buf <= 1)

/* Q5. Liveness "RX interrupt eventually causes downstream traffic".
   EXPECTED TO FAIL without process fairness: UPPAAL allows runs that
   starve any single PD (e.g. the device fires interrupts forever and
   eth_driver never schedules). Included to demonstrate the gap; a
   real liveness story needs either fairness annotations or a more
   realistic scheduler model. */
irq_rx_buf > 0 --> (eth_rx_active_buf > 0 || virt_rx_active_buf > 0 ||
                    copy_active_buf > 0 || client_tx_buf > 0 ||
                    eth_tx_active_buf > 0)
