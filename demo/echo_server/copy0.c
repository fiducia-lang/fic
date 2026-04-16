/*
 * copy0.c — Copy PD stub for client0 in the sDDF echo server demo.
 *
 * Copies received packet data from the driver's shared DMA pool
 * (dma_rx_src) into client0's private DMA pool (dma_rx_dst), then
 * posts the filled descriptor to client0's RX active ring.  On the TX
 * path, forwards client0's TX descriptors toward virt_tx.
 *
 * Memory regions (populated by Microkit via setvar_vaddr):
 *   ring_rx_free_virt    — RX free ring shared with virt_rx
 *   ring_rx_active_virt  — RX active ring shared with virt_rx
 *   ring_tx_free_virt    — TX free ring shared with virt_tx
 *   ring_tx_active_virt  — TX active ring shared with virt_tx
 *   ring_rx_free_cli     — RX free ring shared with client0
 *   ring_rx_active_cli   — RX active ring shared with client0
 *   ring_tx_free_cli     — TX free ring shared with client0
 *   ring_tx_active_cli   — TX active ring shared with client0
 *   dma_rx_src           — driver RX DMA pool (read-only source)
 *   dma_rx_dst           — client0 RX DMA pool (write destination)
 *   dma_tx               — client0 TX DMA pool (read-only for forwarding)
 */
#include <microkit.h>
#include <stdint.h>
#include <string.h>

/* Channel IDs — patched by Microkit loader at boot */
uint64_t ch_virt_rx_copy0;  /* virt_rx ↔ copy0 */
uint64_t ch_copy0_client0;  /* copy0 ↔ client0 */
uint64_t ch_copy0_virt_tx;  /* copy0 ↔ virt_tx */

uintptr_t ring_rx_free_virt;
uintptr_t ring_rx_active_virt;
uintptr_t ring_tx_free_virt;
uintptr_t ring_tx_active_virt;
uintptr_t ring_rx_free_cli;
uintptr_t ring_rx_active_cli;
uintptr_t ring_tx_free_cli;
uintptr_t ring_tx_active_cli;
uintptr_t dma_rx_src;
uintptr_t dma_rx_dst;
uintptr_t dma_tx;

void init(void)
{
    /* TODO: initialise descriptor rings and DMA bookkeeping */
}

void notified(microkit_channel ch)
{
    (void)ch;
    /*
     * ch == ch_virt_rx_copy0: virt_rx dispatched RX descriptors —
     *   copy packet data from dma_rx_src → dma_rx_dst, post to client0.
     * ch == ch_copy0_client0: client0 submitted TX descriptors —
     *   forward to virt_tx's active ring, notify virt_tx.
     * ch == ch_copy0_virt_tx: virt_tx returned free TX buffers —
     *   recycle to client0's TX free ring.
     */
}
