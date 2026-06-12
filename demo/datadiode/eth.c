/*
 * Ethernet driver shim for the data-diode demo, shared by eth_outer
 * and eth_inner (each PD's mappings alias the same symbol names:
 * ring_buffer_vaddr, packet_buffer_vaddr, eth_register_vaddr).
 *
 * On real i.MX hardware these functions would program the ENET engine
 * through eth_register_vaddr. On QEMU (no NIC at that address) they
 * emulate the receive path against the shared descriptor ring written
 * by the `simulate` PD, so the generated state machines exercise the
 * same control flow either way.
 *
 * This file is #include'd into the fic-generated translation unit.
 * The includes and externs below restate that contract: struct Rbd and
 * RBD_COUNT come from fic_types.h, the mapping symbols are defined by
 * the generated unit and patched by the Microkit loader.
 */
#include <microkit.h>
#include <stdbool.h>
#include <stdint.h>
#include "fic_types.h"

extern uintptr_t ring_buffer_vaddr;
extern uintptr_t packet_buffer_vaddr;
extern uintptr_t eth_register_vaddr;

#define ETH_EIR_RXF (1u << 25)
#define ETH_EIR_EBERR (1u << 27)
#define RBD_FLAG_FULL 1u

static volatile struct Rbd *rbd_ring(void) {
    return (volatile struct Rbd *)ring_buffer_vaddr;
}

void eth_setup(void) {
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": eth driver ready\n");
}

/* Read the interrupt/event register. Emulated: RXF while the ring
 * holds at least one full descriptor. */
uint32_t read_eir(void) {
    volatile struct Rbd *rbd = rbd_ring();
    for (unsigned i = 0; i < RBD_COUNT; i++) {
        if (rbd[i].flags & RBD_FLAG_FULL) {
            return ETH_EIR_RXF;
        }
    }
    return 0;
}

uint16_t read_flags(int64_t idx) {
    return rbd_ring()[idx].flags;
}

/* Demo policy: forward even-length packets across the diode, sink the
 * rest. A real diode would parse the frame here. */
bool classify(int64_t idx) {
    bool fwd = (rbd_ring()[idx].length % 2) == 0;
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(fwd ? ": rx packet -> forward\n" : ": rx packet -> sink\n");
    return fwd;
}

void clear_slot(int64_t idx) {
    rbd_ring()[idx].flags = 0;
}

void handle_irq(void) {
    /* Real hardware: write-1-to-clear the EIR bits. Nothing to do in
     * the emulated path. */
}

void restart_engine(void) {
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": restarting rx engine\n");
}

void send_frame(int64_t pkt) {
    (void)pkt;
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": tx frame\n");
}
