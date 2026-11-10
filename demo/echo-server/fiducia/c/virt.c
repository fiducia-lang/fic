/*
 * The virtualisers' address translation and rx demultiplexing, as sDDF's
 * network/components/virt_rx.c and virt_tx.c do it for one client
 * (Copyright 2024, UNSW, SPDX-License-Identifier: BSD-2-Clause).
 */
#include <sddf/network/constants.h>
#include <sddf/network/mac802.h>

#include "client.h"
#include "virt.h"

static const uint8_t client_mac[] = CLIENT_MAC;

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

bool valid_offset(struct Buf b)
{
    return b.io_or_offset % NET_BUFFER_SIZE == 0 && b.io_or_offset < (uint64_t)NUM_BUFFERS * NET_BUFFER_SIZE;
}

bool for_client(uintptr_t data, struct Buf b)
{
    ether_hdr_t *hdr = (ether_hdr_t *)(data + b.io_or_offset);
    return mac802_addr_eq(hdr->dest.addr, client_mac) || mac802_addr_is_bcast(hdr->dest.addr);
}
