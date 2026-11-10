/*
 * sDDF's copier (network/components/copy.c, Copyright 2024, UNSW,
 * SPDX-License-Identifier: BSD-2-Clause): a frame from rx_dma into a client
 * buffer.
 */
#include <string.h>

#include "copier.h"

struct Buf copy_frame(uintptr_t to, struct Buf c, uintptr_t from, struct Buf v)
{
    memcpy((void *)(to + c.io_or_offset), (const void *)(from + v.io_or_offset), v.len);
    c.len = v.len;
    return c;
}
