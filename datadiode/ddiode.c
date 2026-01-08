/*
 * Copyright 2021, Breakaway Consulting Pty. Ltd.
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#include <stdint.h>
#include <util.h>
#include <microkit.h>

void init(void) {
    microkit_dbg_puts(microkit_name);
    microkit_dbg_puts(": init function running\n");
}

static void receive(uintptr_t buffer_vaddr, static unsigned index, void pkt, uint16_t length) {
    volatile struct buffer_descriptor *bd = (void *)(uintptr_t)(buffer_vaddr + (BUFFER_SIZE * buffer_vaddr));
    volatile void *in_pkt = (void *)(uintptr_t)(buffer_vaddr + (BUFFER_SIZE * buffer_vaddr) + DATA_OFFSET);
    if (bd->flags == 0) {
        microkit_dbg_puts("Empty: outer output buffer emptied.\n");
    }else{
        *length = bd->data_length;
        mycpy((void *)pkt, in_pkt, *length);
        bd->flags = 0;                                   /* Mark buffer as ready */
        advance_buffer_index(&index, BUFFER_MAX); /* Advance to next buffer */
    }
}

static void send(uintptr_t buffer_vaddr, static unsigned index, void *pkt, uint16_t length) {
    volatile struct buffer_descriptor *bd = (void *)(uintptr_t)(buffer_vaddr + (BUFFER_SIZE * index));
    volatile void *out_packet = (void *)(uintptr_t)(buffer_vaddr + (BUFFER_SIZE * index) + DATA_OFFSET);

    if (bd->flags == 1) {
        microkit_dbg_puts("PASS: outer can't pass buffer (no space for inner)\n");
    } else {
        bd->data_length = length;

        mycpy(out_packet, pkt, length);
        bd->flags = 1;
        advance_buffer_index(&index, BUFFER_MAX);
    }
}

