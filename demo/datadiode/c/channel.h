/* Slot-ring transport over the diode's channel-buffer regions.
 *
 * The o2d ring lives in `eth_outer_output`, the d2i ring in
 * `eth_inner_input` — both loader-patched as `<region>_vaddr` into each
 * endpoint PD (the channels declare `via <region><Slot>`). Each 2 KiB
 * slot starts with the communication type `struct Slot` (datadiode_types.h);
 * the payload bytes follow the header inside the same slot, and
 * `msg.offset` records the payload's byte offset from the region base.
 *
 * The generic fic_chan_*() operations below hand-mirror filib's Channel
 * trait (send/receive/is_full/has_msg) — a temporary C translation until
 * fic grows a Rust emit target and this behavior can live in that crate
 * instead of being duplicated by hand per demo.
 *
 * Fixes folded in from the reference channel.c: `has_msg` read an
 * undefined `index`; the .fis bound both rings to o2d (`set_buffer`
 * mixup) — here each ring is keyed to its own region symbol.
 */
#ifndef CHANNEL_H
#define CHANNEL_H

#include <stdbool.h>
#include <stdint.h>

#include "datadiode_types.h"

#define SLOT_HEADER ((uint32_t)sizeof(struct Slot))
#define MAX_INDEX 1024 /* 0x200000 region / SLOT_SIZE slots */

/* A ring's write role: the slot this endpoint will write next. `base`
 * points at the loader-patched `<region>_vaddr` symbol. */
typedef struct {
    const uintptr_t *base;
    unsigned write_index;
} fic_chan_sender_t;

/* A ring's read role: the slot this endpoint will read next. */
typedef struct {
    const uintptr_t *base;
    unsigned read_index;
} fic_chan_receiver_t;

/* Generic ring-buffer operations, mirroring filib::Channel's methods. */
void fic_chan_send(fic_chan_sender_t *tx, volatile const void *payload, uint16_t len);
bool fic_chan_is_full(const fic_chan_sender_t *tx);

void fic_chan_receive(fic_chan_receiver_t *rx);
bool fic_chan_has_msg(const fic_chan_receiver_t *rx);
uint16_t fic_chan_msg_len(const fic_chan_receiver_t *rx);
volatile const void *fic_chan_payload(const fic_chan_receiver_t *rx);

/* dd: one-shot setup banner. */
void dd_setup(void);

/* o2d ring (producer: eth_outer; consumer: dd). */
bool o2d_has_msg(void);
void o2d_push(volatile const void *payload, uint16_t len);
void o2d_read_next(void);

/* d2i ring (producer: dd; consumer: eth_inner). */
bool d2i_has_msg(void);
void dd_forward(struct Slot pkt);
void dd_drop_full(void);
volatile const void *d2i_payload(struct Slot m);
uint16_t d2i_current_len(void);
void d2i_read_next(void);

#endif /* CHANNEL_H */
