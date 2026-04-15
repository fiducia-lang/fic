/*
 * Copyright 2021, Breakaway Consulting Pty. Ltd.
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#include "util.h"
#include <microkit.h>
#include <stdint.h>

// #define GPT_CH 0

uint64_t o2d;
uint64_t d2i;
#define OUTER_OUTPUT_CH o2d
#define INNER_INPUT_CH d2i
/*
#define BUFFER_SIZE (2 * 1024)
#define DATA_OFFSET 64 */

#define OUTER_OUTPUT outer_output_vaddr
#define INNER_INPUT inner_input_vaddr

// #define BUFFER_MAX 1024

unsigned inner_input_index = 0;
unsigned outer_output_index = 0;

uintptr_t outer_output_vaddr;
uintptr_t inner_input_vaddr;

/* struct buffer_descriptor {
    uint16_t data_length;
    uint16_t flags;
}; */

volatile uint64_t *shared_counter = (uint64_t *)(uintptr_t)0x1800000;

/* static inline uint64_t gpt_ticks(void) {
    (void) microkit_ppcall(GPT_CH, microkit_msginfo_new(0, 0));
    return microkit_mr_get(0);
}

static inline void gpt_timer(uint64_t timeout) {
    microkit_mr_set(0, timeout);
    (void) microkit_ppcall(GPT_CH, microkit_msginfo_new(1, 1));
}
 */

void init(void) {
  microkit_dbg_puts(microkit_name);
  microkit_dbg_puts(": init function running\n");

  /*     microkit_dbg_puts("ticks: ");
      puthex32(gpt_ticks());
      microkit_dbg_puts("\n");

      gpt_timer(0x1000000); */
}

void notified(microkit_channel ch) {
  if (ch == OUTER_OUTPUT_CH) {
    /*         case GPT_CH:
                microkit_dbg_puts("tick! ticks=");
                puthex64(gpt_ticks());
                microkit_dbg_puts("\n");
                gpt_timer(0x1000000);
                break; */
    for (;;) {
      volatile struct buffer_descriptor *bd =
          (void *)(uintptr_t)(OUTER_OUTPUT +
                              (BUFFER_SIZE * outer_output_index));
      volatile void *pkt =
          (void *)(uintptr_t)(OUTER_OUTPUT +
                              (BUFFER_SIZE * outer_output_index) + DATA_OFFSET);
      if (bd->flags == 0) {
        break;
      }

      outer_output_index++;
      if (outer_output_index == BUFFER_MAX) {
        outer_output_index = 0;
      }

      volatile struct buffer_descriptor *obd =
          (void *)(uintptr_t)(INNER_INPUT + (BUFFER_SIZE * inner_input_index));
      volatile void *opkt =
          (void *)(uintptr_t)(INNER_INPUT + (BUFFER_SIZE * inner_input_index) +
                              DATA_OFFSET);
      if (obd->flags == 1) {
        microkit_dbg_puts(
            "PASS: outer can't pass buffer (no space for inner)\n");
      } else {
        obd->data_length = bd->data_length;

        mycpy(opkt, pkt, bd->data_length);
        obd->flags = 1;

        microkit_notify(INNER_INPUT_CH);

        inner_input_index++;
        if (inner_input_index == BUFFER_MAX) {
          inner_input_index = 0;
        }

        /* Ack one consumed slot back to eth_outer; dd has read-only access
         * to OUTER_OUTPUT (data-diode mapping), so eth_outer clears the
         * descriptor flag itself in response to this notification. */
        microkit_notify(OUTER_OUTPUT_CH);
      }
    }

  } else if (ch == INNER_INPUT_CH) {
    /*            for (;;) {
                    volatile struct buffer_descriptor *bd = (void
       *)(uintptr_t)(INNER_INPUT + (BUFFER_SIZE * inner_input_index)); volatile
       void *pkt = (void *)(uintptr_t)(INNER_INPUT + (BUFFER_SIZE *
       inner_input_index) + DATA_OFFSET); if (bd->flags == 0) { break;
                    }

                    inner_input_index++;
                    if (inner_input_index == BUFFER_MAX) {
                        inner_input_index = 0;
                    }

                    volatile struct buffer_descriptor *obd = (void
       *)(uintptr_t)(OUTER_OUTPUT + (BUFFER_SIZE * outer_output_index));
                    volatile void *opkt = (void *)(uintptr_t)(OUTER_OUTPUT +
       (BUFFER_SIZE * outer_output_index) + DATA_OFFSET); if (obd->flags == 1) {
                        microkit_dbg_puts("PASS: inner can't pass buffer (no
       space for outer)\n"); } else { obd->data_length = bd->data_length;
                        mycpy(opkt, pkt, bd->data_length);
                        obd->flags = 1;

                        microkit_notify(OUTER_OUTPUT_CH);

                        outer_output_index++;
                        if (outer_output_index == BUFFER_MAX) {
                            outer_output_index = 0;
                        }
                    }

                    bd->flags = 0;

                } */
  } else {
    microkit_dbg_puts("Error: received notification on unexpected channel\n");
    /* ignore any other channels */
  }
}
