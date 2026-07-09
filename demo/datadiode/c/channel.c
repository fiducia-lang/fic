#include "header/channel.h"

#include <microkit.h>

#include "header/util.h"

/* Loader-patched buffer symbols, defined by the generated unit of every
 * endpoint PD. Weak: a PD that touches only one ring (eth_outer → o2d,
 * eth_inner → d2i) has no definition for the other ring's region — the
 * unused reference resolves to 0 and its functions are simply never
 * called there. */
extern uintptr_t eth_outer_output_vaddr __attribute__((weak));
extern uintptr_t eth_inner_input_vaddr __attribute__((weak));

/* Per-PD ring cursors (each PD links its own copy of this TU). */
static unsigned o2d_read_index;
static unsigned o2d_write_index;
static unsigned d2i_read_index;
static unsigned d2i_write_index;

static volatile struct Slot *slot_at(uintptr_t base, unsigned index)
{
    return (volatile struct Slot *)(base + ((uintptr_t)SLOT_SIZE * index));
}

void dd_setup(void)
{
    microkit_dbg_puts("dd: diode transport ready\n");
}

/* ── o2d ─────────────────────────────────────────────────────────── */

bool o2d_has_msg(void)
{
    return slot_at(eth_outer_output_vaddr, o2d_read_index)->flags != 0;
}

void o2d_push(volatile const void *payload, uint16_t len)
{
    volatile struct Slot *s = slot_at(eth_outer_output_vaddr, o2d_write_index);
    volatile uint8_t *dst = (volatile uint8_t *)s + SLOT_HEADER;
    mycpy(dst, payload, len);
    s->msg.length = len;
    s->msg.offset = (uint32_t)(o2d_write_index * SLOT_SIZE + SLOT_HEADER);
    s->flags = 1;
    advance_buffer_index(&o2d_write_index, MAX_INDEX);
}

void o2d_read_next(void)
{
    slot_at(eth_outer_output_vaddr, o2d_read_index)->flags = 0;
    advance_buffer_index(&o2d_read_index, MAX_INDEX);
}

/* ── d2i ─────────────────────────────────────────────────────────── */

bool d2i_has_msg(void)
{
    return slot_at(eth_inner_input_vaddr, d2i_write_index)->flags != 0;
}

/* Forward the current o2d slot across the diode: copy header + payload
 * into the d2i ring. `pkt` is the receive binder the model passed —
 * the slot header as dd observed it. */
void dd_forward(struct Slot pkt)
{
    volatile const struct Slot *src = slot_at(eth_outer_output_vaddr, o2d_read_index);
    volatile struct Slot *dst = slot_at(eth_inner_input_vaddr, d2i_write_index);

    uint16_t len = src->msg.length;
    (void)pkt; /* header travels via the ring; binder aliasing is #201 */
    mycpy((volatile uint8_t *)dst + SLOT_HEADER, (volatile const uint8_t *)src + SLOT_HEADER,
          len);
    dst->msg.length = len;
    dst->msg.offset = (uint32_t)(d2i_write_index * SLOT_SIZE + SLOT_HEADER);
    dst->flags = 1;
    advance_buffer_index(&d2i_write_index, MAX_INDEX);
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
    return (volatile const uint8_t *)eth_inner_input_vaddr +
           ((uintptr_t)SLOT_SIZE * d2i_read_index) + SLOT_HEADER;
}

/* Length of the slot under the read cursor. The receive binder's copy
 * is the #201 pending-transport gap, so consumers read the ring. */
uint16_t d2i_current_len(void)
{
    return slot_at(eth_inner_input_vaddr, d2i_read_index)->msg.length;
}

void d2i_read_next(void)
{
    slot_at(eth_inner_input_vaddr, d2i_read_index)->flags = 0;
    advance_buffer_index(&d2i_read_index, MAX_INDEX);
}
