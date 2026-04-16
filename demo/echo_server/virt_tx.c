/*
 * virt_tx.c — TX virtualiser stub for the sDDF echo server demo.
 *
 * Collects TX packet descriptors from copy0 and copy1, merges them into the
 * driver TX rings, and notifies the driver.  Does NOT copy packet data.
 *
 * Memory regions (populated by Microkit via setvar_vaddr):
 *   ring_tx_free_drv   — TX free ring shared with driver
 *   ring_tx_active_drv — TX active ring shared with driver
 *   ring_tx_free_c0    — TX free ring shared with copy0
 *   ring_tx_active_c0  — TX active ring shared with copy0
 *   ring_tx_free_c1    — TX free ring shared with copy1
 *   ring_tx_active_c1  — TX active ring shared with copy1
 */
#include <microkit.h>
#include <stdint.h>

/* Channel IDs — patched by Microkit loader at boot */
uint64_t ch_virt_tx_drv;    /* virt_tx ↔ driver */
uint64_t ch_copy0_virt_tx;  /* copy0 ↔ virt_tx */
uint64_t ch_copy1_virt_tx;  /* copy1 ↔ virt_tx */

uintptr_t ring_tx_free_drv;
uintptr_t ring_tx_active_drv;
uintptr_t ring_tx_free_c0;
uintptr_t ring_tx_active_c0;
uintptr_t ring_tx_free_c1;
uintptr_t ring_tx_active_c1;

void init(void)
{
    /* TODO: initialise TX descriptor rings */
}

void notified(microkit_channel ch)
{
    (void)ch;
    /*
     * ch == ch_copy0_virt_tx / ch_copy1_virt_tx: copy PD submitted TX
     *   descriptors — dequeue from tx_active_c0/c1, enqueue to driver's
     *   tx_active_drv, notify driver.
     * ch == ch_virt_tx_drv: driver returned free TX buffers — recycle to
     *   copy PDs' free rings.
     */
}
