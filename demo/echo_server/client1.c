/*
 * client1.c — Echo server client stub for client1 (symmetric to client0).
 *
 * Receives packets on the RX path via copy1 and echoes them back on the
 * TX path.
 *
 * Memory regions (populated by Microkit via setvar_vaddr):
 *   ring_rx_free    — RX free ring shared with copy1
 *   ring_rx_active  — RX active ring shared with copy1
 *   ring_tx_free    — TX free ring shared with copy1
 *   ring_tx_active  — TX active ring shared with copy1
 *   dma_rx          — received packet data (read-only, copied by copy1)
 *   dma_tx          — transmit packet data (client writes echoed packets here)
 */
#include <microkit.h>
#include <stdint.h>
#include <string.h>

/* Channel IDs — patched by Microkit loader at boot */
uint64_t ch_copy1_client1;  /* copy1 ↔ client1 */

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
     * ch == ch_copy1_client1: copy1 delivered new RX packets —
     *   dequeue from rx_active, copy payload into tx buffer,
     *   enqueue to tx_active, notify copy1 for TX forwarding.
     * ch == ch_copy1_client1 (TX return path): copy1 returned free
     *   TX buffers — recycle to tx_free ring.
     */
}
