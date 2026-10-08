/* Slot rings: o2d in `eth_outer_output`, d2i in `eth_inner_input`. Each
 * SLOT_SIZE slot is a `struct Slot` header followed by its payload;
 * `msg.offset` is the payload's byte offset from the region base.
 */
#ifndef CHANNEL_H
#define CHANNEL_H

#include <stdbool.h>
#include <stdint.h>

#include "gen/types.h"

#define SLOT_HEADER ((uint32_t)sizeof(struct Slot))
#define MAX_INDEX 1024 /* 0x200000 region / SLOT_SIZE slots */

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
