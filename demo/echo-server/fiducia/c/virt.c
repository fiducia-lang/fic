/*
 * The virtualisers' address translation, rx routing and buffer ownership,
 * as sDDF's network/components/virt_rx.c (get_mac_addr_match, buffer_refs)
 * and virt_tx.c (extract_offset) do it (Copyright 2024, UNSW,
 * SPDX-License-Identifier: BSD-2-Clause).
 */
#include <sddf/network/constants.h>
#include <sddf/network/mac802.h>

#include "client.h"
#include "virt.h"

#define BOTH 2

static const uint8_t client_macs[CLIENTS][6] = CLIENT_MACS;

/* How many copiers still hold each rx buffer. */
static uint8_t refs[RX_BUFFERS];

struct Buf nth_io(int64_t i, uintptr_t io_base)
{
    return (struct Buf) { .io_or_offset = io_base + (uint64_t)i * NET_BUFFER_SIZE };
}

struct Buf nth_offset(int64_t i)
{
    return (struct Buf) { .io_or_offset = (uint64_t)i * NET_BUFFER_SIZE };
}

struct Buf to_offset(struct Buf b, uintptr_t io_base)
{
    b.io_or_offset -= io_base;
    return b;
}

struct Buf to_io(struct Buf b, uintptr_t io_base)
{
    b.io_or_offset += io_base;
    return b;
}

/* Whether `b` is the offset of one of a pool's `n` buffers. */
static bool nth_of(struct Buf b, uint64_t n)
{
    return b.io_or_offset % NET_BUFFER_SIZE == 0 && b.io_or_offset < n * NET_BUFFER_SIZE;
}

bool valid_offset(struct Buf b)
{
    return nth_of(b, TX_BUFFERS);
}

int64_t route(uintptr_t data, struct Buf b)
{
    if (!nth_of(b, RX_BUFFERS)) {
        return -1;
    }
    ether_hdr_t *hdr = (ether_hdr_t *)(data + b.io_or_offset);
    uint8_t *ref = &refs[b.io_or_offset / NET_BUFFER_SIZE];
    for (int c = 0; c < CLIENTS; c++) {
        if (mac802_addr_eq(hdr->dest.addr, client_macs[c])) {
            *ref = 1;
            return c;
        }
    }
    if (mac802_addr_is_bcast(hdr->dest.addr)) {
        *ref = CLIENTS;
        return BOTH;
    }
    return -1;
}

bool release(struct Buf b)
{
    uint8_t *ref = &refs[b.io_or_offset / NET_BUFFER_SIZE];
    if (*ref > 0) {
        --*ref;
    }
    return *ref == 0;
}

static bool in(struct Buf b, uintptr_t io)
{
    return b.io_or_offset >= io && b.io_or_offset < io + (uint64_t)TX_BUFFERS * NET_BUFFER_SIZE;
}

int64_t owner(struct Buf b, uintptr_t io0, uintptr_t io1)
{
    return in(b, io0) ? 0 : in(b, io1) ? 1 : -1;
}

struct Buf owned_offset(struct Buf b, uintptr_t io0, uintptr_t io1)
{
    return to_offset(b, in(b, io0) ? io0 : io1);
}
