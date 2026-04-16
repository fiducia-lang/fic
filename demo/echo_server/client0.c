/*
 * client0.c — Echo server client stub for the sDDF echo server demo.
 *
 * Receives packets on the RX path and echoes them back on the TX path.
 * In a real implementation the client would swap source/destination MAC/IP
 * addresses before re-queuing the packet for transmission.
 *
 * Memory regions (populated by Microkit via setvar_vaddr):
 *   ring_rx_free    — RX free ring shared with copy0
 *   ring_rx_active  — RX active ring shared with copy0
 *   ring_tx_free    — TX free ring shared with copy0
 *   ring_tx_active  — TX active ring shared with copy0
 *   dma_rx          — received packet data (read-only, copied by copy0)
 *   dma_tx          — transmit packet data (client writes echoed packets here)
 */
#include <microkit.h>
#include <stdint.h>
#include <string.h>

/* Channel IDs — patched by Microkit loader at boot */
uint64_t ch_copy0_client0;  /* copy0 ↔ client0 */

uintptr_t ring_rx_free;
uintptr_t ring_rx_active;
uintptr_t ring_tx_free;
uintptr_t ring_tx_active;
uintptr_t dma_rx;
uintptr_t dma_tx;

void init(void)
{
    /* TODO: seed TX free ring with empty transmit buffers */
}

void notified(microkit_channel ch)
{
    (void)ch;
    /*
     * ch == ch_copy0_client0: copy0 delivered new RX packets —
     *   dequeue from rx_active, copy payload into tx buffer,
     *   enqueue to tx_active, notify copy0 for TX forwarding.
     * ch == ch_copy0_client0 (TX return path): copy0 returned free
     *   TX buffers — recycle to tx_free ring.
     */
}
