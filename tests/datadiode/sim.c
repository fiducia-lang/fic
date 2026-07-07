#include "sim.h"

#include <microkit.h>

#include "ethtype.h"
#include "util.h"

/* Loader-patched symbols from the generated simulate unit: channel ids
 * plus the outer-side regions simulate maps (same mapping names as
 * eth_outer's, patched per PD). */
extern uint64_t s2o;
extern uint64_t s2o2;
extern uintptr_t ring_buffer_vaddr;
extern uintptr_t packet_buffer_vaddr;
extern uintptr_t output_buffer_vaddr;

static unsigned next_rbd;
static uint32_t seed = 0x5eed;

static uint32_t simple_rand(void)
{
    seed = seed * 1103515245 + 12345;
    return (seed >> 16) & 0x7fff;
}

/* Craft one synthetic UDP frame addressed to a foreign MAC (so eth_outer
 * classifies it as diode-forwardable) directly into the receive packet
 * buffer, and mark its descriptor as received. */
static void gen_frame(void)
{
    volatile struct rbd *rbd = (volatile struct rbd *)ring_buffer_vaddr;
    uint8_t *packet =
        (uint8_t *)(packet_buffer_vaddr + (uintptr_t)next_rbd * PACKET_BUFFER_SIZE);

    struct eth_header *hdr = (struct eth_header *)packet;
    for (unsigned i = 0; i < 6; i++) {
        hdr->dest_mac[i] = (uint8_t)(0xa0 + i); /* not eth_outer's MAC */
        hdr->src_mac[i] = (uint8_t)(0x10 + i);
    }
    hdr->ethertype = swap16(ETHERTYPE_IPV4);

    uint16_t payload_len = (uint16_t)(64 + (simple_rand() % 128));
    for (uint16_t i = 0; i < payload_len; i++) {
        hdr->payload[i] = (uint8_t)(i ^ seed);
    }

    uint16_t frame_len = (uint16_t)(sizeof(struct eth_header) + payload_len);
    setup_rbd_entry(rbd, next_rbd, RBD_COUNT, frame_len);
    advance_buffer_index(&next_rbd, RBD_COUNT);
}

void sim_gen(void)
{
    microkit_dbg_puts("simulate: injecting frames\n");
    for (unsigned i = 0; i < 4; i++) {
        gen_frame();
    }
    /* NIC interrupt path: eth_outer treats this like a receive IRQ. */
    microkit_notify((microkit_channel)s2o2);
    /* Shared-memory input path signal. */
    (void)output_buffer_vaddr;
    microkit_notify((microkit_channel)s2o);
}
