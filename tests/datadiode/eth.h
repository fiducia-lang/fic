/* NIC driver helpers shared by eth_outer and eth_inner, backed by a
 * QEMU virtio-net device (data-diode#4 — replaces the modelled ENET
 * register file that only ran against a hand-written simulator).
 *
 * Narrow, parameter-matching functions called from the `.fi` event
 * bodies — NO init()/notified() here; the generated PD unit owns the
 * entry points. Device descriptors live in virtio_net.c, not the model.
 */
#ifndef ETH_H
#define ETH_H

#include <stdbool.h>
#include <stdint.h>

#include "datadiode_types.h"

/* Boot: bring up the `nth` virtio-net device in the shared MMIO window
 * (nth distinguishes the outer vs inner NIC — see the .fi call sites). */
void eth_setup(int nth);

/* Read-and-acknowledge the device interrupt (once per notification). */
void eth_clear_irq(void);

/* Pull the next received frame into the driver's current-frame buffer,
 * classify it, and return 1 if a frame was available (0 = ring empty). */
int eth_poll(void);

/* Class of the current frame: 0 none, 1 forward across the diode,
 * 2 ARP request for us, 3 ICMP echo request for us. */
int eth_pkt_kind(void);

/* Stage the current frame into the o2d slot ring (outer side). */
void eth_stage_forward(void);

/* Build the ARP/ping reply for the current frame; returns its length. */
uint16_t eth_make_reply(void);

/* Transmit the staged reply frame out the NIC. */
void eth_send_frame(uint16_t len);

/* Inner side: transmit the payload of the received d2i slot. */
void eth_send_slot(struct Slot m);

#endif /* ETH_H */
