/* The Arm generic timer's EL1 physical timer, read and written from EL0
 * through system registers (seL4 exports them: EXPORT_PCNT_USER and
 * EXPORT_PTMR_USER).
 *
 * Adapted from sDDF's Arm generic timer driver (github.com/au-ts/sddf,
 * drivers/timer/arm, BSD-2-Clause).
 *
 * These contracts are assumed, not proved: each function is one inline
 * `mrs`/`msr`, which WP does not model. `assigns \nothing` lists what a
 * caller can name; the registers are the device's. */
#ifndef GENERIC_TIMER_H
#define GENERIC_TIMER_H

#include <stdint.h>

/* CNTPCT_EL0: the physical count, in ticks. */
/*@ assigns \nothing; */
uint64_t gt_counter(void);

/* CNTFRQ_EL0: ticks per second, as firmware set it. Not checked here. */
/*@ assigns \nothing; */
uint64_t gt_freq(void);

/* CNTP_CVAL_EL0: the timer fires once the count reaches `ticks`. */
/*@ assigns \nothing; */
void gt_set_compare(uint64_t ticks);

/* CNTP_CTL_EL0: enable the timer, its interrupt unmasked. */
/*@ assigns \nothing; */
void gt_enable(void);

#endif /* GENERIC_TIMER_H */
