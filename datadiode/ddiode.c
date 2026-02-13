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



