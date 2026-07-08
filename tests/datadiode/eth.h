/* NIC driver helpers shared by eth_outer and eth_inner.
 *
 * Narrow, parameter-matching functions called from the `.fi` event
 * bodies — NO init()/notified() here; the generated PD units own the
 * entry points. Ring state (descriptor pointers, cursor indices) lives
 * in this TU's statics, initialized by eth_setup() from the PD's
 * loader-patched mapping symbols (ring_buffer_vaddr, …).
 *
 * Adapted from the reference eth.c with its C defects fixed: `staic`
 * typo, `isfoward` naming, missing semicolons, and descriptor/register
 * params passed by value where pointers were meant.
 */
#ifndef ETH_H
#define ETH_H

#include <stdbool.h>
#include <stdint.h>

#include "ethtype.h"
#include "fic_types.h"

/* Boot: program the NIC, seed the descriptor rings. */
void eth_setup(void);

/* IRQ path. */
void eth_clear_irq(void);
bool eth_rx_pending(void);

/* Current receive descriptor. */
uint16_t eth_rx_flags(void);
uint16_t eth_rx_len(void);

/* Classify the current frame: 0 bad/none, 1 forward across the diode,
 * 2 ARP request for us, 3 ICMP echo request for us. */
int eth_pkt_kind(void);

void eth_restart(void);
void eth_hang(void);
void eth_advance(void);

/* Outer: pack the current frame into the o2d slot ring. */
void eth_stage_forward(void);

/* Outer: drain the shared input ring (frames simulate staged) and
 * transmit each out the NIC (baseline INPUT_CH path). */
void eth_send_input(void);

/* Outer: build the ARP/ping reply into the scratch frame; returns its
 * length (assigned to the model's `reply_len`). */
uint16_t eth_make_reply(void);

/* Transmit the scratch frame. */
void eth_send_frame(uint16_t len);

/* Inner: transmit the payload of the received d2i slot. */
void eth_send_slot(struct Slot m);

#endif /* ETH_H */
