/*
 * driver.c — Ethernet driver stub for the sDDF echo server demo.
 *
 * Handles hardware interrupts (IRQ 79), DMA into the shared RX DMA pool, and
 * TX packet submission via virt_tx.  This file is a compilable stub; a real
 * implementation would use the sDDF ethernet driver library.
 *
 * Memory regions (populated by Microkit via setvar_vaddr):
 *   eth_hw          — ethernet MMIO registers (64 KiB)
 *   dma_rx          — shared RX DMA packet buffer pool (2 MiB)
 *   ring_rx_free    — RX free ring shared with virt_rx
 *   ring_rx_active  — RX active ring shared with virt_rx
 *   ring_tx_free    — TX free ring shared with virt_tx
 *   ring_tx_active  — TX active ring shared with virt_tx
 *
 * Channels:
 *   ch_drv_virt_rx  — notify virt_rx on RX packet arrival / receive free-buf notifications
 *   ch_virt_tx_drv  — receive TX-ready notifications from virt_tx / notify virt_tx on TX done
 */
#include <microkit.h>
#include <stdint.h>

/* Channel IDs — patched by Microkit loader at boot (uint64_t per Microkit ABI) */
uint64_t irq_ch;           /* hardware IRQ 79 */
uint64_t ch_drv_virt_rx;   /* driver ↔ virt_rx */
uint64_t ch_virt_tx_drv;   /* virt_tx ↔ driver */

/* Memory-mapped regions — vaddrs set by Microkit SDF loader */
uintptr_t eth_hw;
uintptr_t dma_rx;
uintptr_t ring_rx_free;
uintptr_t ring_rx_active;
uintptr_t ring_tx_free;
uintptr_t ring_tx_active;

void init(void)
{
    /* TODO: initialise ethernet hardware, set up DMA rings */
}

void notified(microkit_channel ch)
{
    (void)ch;
    /*
     * ch == IRQ channel (79): new packets arrived — process RX rings,
     *   post filled descriptors to rx_active, notify virt_rx.
     * ch == ch_virt_tx_drv: TX free buffers returned by virt_tx —
     *   reclaim descriptors, acknowledge virt_tx.
     * ch == ch_drv_virt_rx: virt_rx returned free RX buffers.
     */
}
