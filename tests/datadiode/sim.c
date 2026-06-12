/*
 * NIC simulator for the data-diode demo: stands in for the i.MX ENET
 * receive engine on QEMU by writing descriptors into the shared ring
 * that eth_outer drains. Alternating packet lengths exercise both
 * classify() outcomes (forward / sink).
 *
 * This file is #include'd into the fic-generated translation unit.
 * The includes and externs below restate that contract: struct Rbd and
 * RBD_COUNT come from fic_types.h, the mapping symbols are defined by
 * the generated unit and patched by the Microkit loader.
 */
#include <microkit.h>
#include <stdint.h>
#include "fic_types.h"

extern uintptr_t ring_buffer_vaddr;
extern uintptr_t packet_buffer_vaddr;

#define SIM_RBD_FULL 1u
#define SIM_SLOT_BYTES 64

static unsigned sim_next;

void gen_packet(int64_t n) {
    volatile struct Rbd *rbd = (volatile struct Rbd *)ring_buffer_vaddr;
    volatile uint8_t *pkt =
        (volatile uint8_t *)packet_buffer_vaddr + sim_next * SIM_SLOT_BYTES;
    pkt[0] = (uint8_t)n;
    rbd[sim_next].length = (uint16_t)(60 + n); /* even/odd alternates fwd/sink */
    rbd[sim_next].addr = (uint32_t)(sim_next * SIM_SLOT_BYTES);
    rbd[sim_next].flags = SIM_RBD_FULL;
    sim_next = (sim_next + 1) % RBD_COUNT;
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": packet injected\n");
}

void report(int64_t sent) {
    (void)sent;
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": all packets injected\n");
}
