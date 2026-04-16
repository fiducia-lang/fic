/*
 * virt_rx.c — RX virtualiser stub for the sDDF echo server demo.
 *
 * Receives packet descriptors from the driver and distributes them to
 * copy0 and copy1 (round-robin or policy-based).  Does NOT copy packet
 * data — only manages ring buffer descriptors.
 *
 * Memory regions (populated by Microkit via setvar_vaddr):
 *   ring_rx_free_drv   — RX free ring shared with driver
 *   ring_rx_active_drv — RX active ring shared with driver
 *   ring_rx_free_c0    — RX free ring shared with copy0
 *   ring_rx_active_c0  — RX active ring shared with copy0
 *   ring_rx_free_c1    — RX free ring shared with copy1
 *   ring_rx_active_c1  — RX active ring shared with copy1
 */
#include <microkit.h>
#include <stdint.h>

/* Channel IDs — patched by Microkit loader at boot */
uint64_t ch_drv_virt_rx;    /* driver ↔ virt_rx */
uint64_t ch_virt_rx_copy0;  /* virt_rx ↔ copy0 */
uint64_t ch_virt_rx_copy1;  /* virt_rx ↔ copy1 */

uintptr_t ring_rx_free_drv;
uintptr_t ring_rx_active_drv;
uintptr_t ring_rx_free_c0;
uintptr_t ring_rx_active_c0;
uintptr_t ring_rx_free_c1;
uintptr_t ring_rx_active_c1;

void init(void)
{
    /* TODO: initialise RX descriptor rings */
}

void notified(microkit_channel ch)
{
    (void)ch;
    /*
     * ch == ch_drv_virt_rx: driver has new RX descriptors — dequeue from
     *   rx_active_drv and distribute to copy0 / copy1 active rings.
     * ch == ch_virt_rx_copy0 / ch_virt_rx_copy1: copy PD returned free
     *   descriptors — recycle back to driver's free ring.
     */
}
