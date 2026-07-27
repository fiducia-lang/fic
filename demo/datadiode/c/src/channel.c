#include "c/channel.h"

#include <microkit.h>

#include "c/util.h"

/* Loader-patched buffer symbols, defined by the generated unit of every
 * endpoint PD. Weak: a PD that touches only one ring (eth_outer → o2d,
 * eth_inner → d2i) has no definition for the other ring's region — the
 * unused reference resolves to 0 and its functions are simply never
 * called there. */
extern uintptr_t eth_outer_output_vaddr __attribute__((weak));
extern uintptr_t eth_inner_input_vaddr __attribute__((weak));

/* Per-PD ring roles (each PD links its own copy of this TU, so only the
 * role(s) it actually plays ever get touched — e.g. eth_outer's copy
 * only ever advances o2d_tx). */
static fic_chan_receiver_t o2d_rx = {.base = &eth_outer_output_vaddr};
static fic_chan_sender_t o2d_tx = {.base = &eth_outer_output_vaddr};
static fic_chan_sender_t d2i_tx = {.base = &eth_inner_input_vaddr};
static fic_chan_receiver_t d2i_rx = {.base = &eth_inner_input_vaddr};

static volatile struct Slot *slot_at(uintptr_t base, unsigned index)
{
    return (volatile struct Slot *)(base + ((uintptr_t)SLOT_SIZE * index));
}

/* ── Generic ring-buffer operations (mirror filib::Channel) ─────────── */

void fic_chan_send(fic_chan_sender_t *tx, volatile const void *payload, uint16_t len)
{
    volatile struct Slot *s = slot_at(*tx->base, tx->write_index);
    volatile uint8_t *dst = (volatile uint8_t *)s + SLOT_HEADER;
    mycpy(dst, payload, len);
    s->msg.length = len;
    s->msg.offset = (uint32_t)(tx->write_index * SLOT_SIZE + SLOT_HEADER);
    s->flags = 1;
    advance_buffer_index(&tx->write_index, MAX_INDEX);
}

bool fic_chan_is_full(const fic_chan_sender_t *tx)
{
    return slot_at(*tx->base, tx->write_index)->flags != 0;
}

void fic_chan_receive(fic_chan_receiver_t *rx)
{
    slot_at(*rx->base, rx->read_index)->flags = 0;
    advance_buffer_index(&rx->read_index, MAX_INDEX);
}

bool fic_chan_has_msg(const fic_chan_receiver_t *rx)
{
    return slot_at(*rx->base, rx->read_index)->flags != 0;
}

uint16_t fic_chan_msg_len(const fic_chan_receiver_t *rx)
{
    return slot_at(*rx->base, rx->read_index)->msg.length;
}

volatile const void *fic_chan_payload(const fic_chan_receiver_t *rx)
{
    return (volatile const uint8_t *)slot_at(*rx->base, rx->read_index) + SLOT_HEADER;
}

/* ── Narrow, .fi-facing wrappers ──────────────────────────────────────
 * Exact same names/signatures as before this rewrite; bodies now
 * delegate to the generic operations above instead of hand-rolling
 * ring math per channel. */

void dd_setup(void)
{
    microkit_dbg_puts("dd: diode transport ready\n");
}

bool o2d_has_msg(void)
{
    return fic_chan_has_msg(&o2d_rx);
}

void o2d_push(volatile const void *payload, uint16_t len)
{
    fic_chan_send(&o2d_tx, payload, len);
}

void o2d_read_next(void)
{
    fic_chan_receive(&o2d_rx);
}

/* dd is d2i's sender: this is a full check (is the slot at the write
 * cursor still occupied by an unconsumed message), not a has-message
 * check — see fic_chan_is_full. */
bool d2i_has_msg(void)
{
    return fic_chan_is_full(&d2i_tx);
}

/* Forward the current o2d slot across the diode: copy header + payload
 * into the d2i ring. `pkt` is the receive binder the model passed —
 * the slot header as dd observed it. */
void dd_forward(struct Slot pkt)
{
    (void)pkt; /* header travels via the ring; binder aliasing is #201 */
    uint16_t len = fic_chan_msg_len(&o2d_rx);
    fic_chan_send(&d2i_tx, fic_chan_payload(&o2d_rx), len);
    microkit_dbg_puts("dd: pass o2d -> d2i len=");
    puthex16(len);
    microkit_dbg_puts(" t=");
    puthex64(now());
    microkit_dbg_puts("\n");
}

/* Downstream ring full — the diode drops rather than blocking (the
 * baseline's "PASS: outer can't pass buffer" case). */
void dd_drop_full(void)
{
    microkit_dbg_puts("dd: can't pass buffer (no space for inner)\n");
}

volatile const void *d2i_payload(struct Slot m)
{
    (void)m;
    return fic_chan_payload(&d2i_rx);
}

/* Length of the slot under the read cursor. The receive binder's copy
 * is the #201 pending-transport gap, so consumers read the ring. */
uint16_t d2i_current_len(void)
{
    return fic_chan_msg_len(&d2i_rx);
}

void d2i_read_next(void)
{
    fic_chan_receive(&d2i_rx);
}
