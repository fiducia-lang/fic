/* A one-shot timer over the Arm generic timer: what gpt.fi calls. The same
 * as demo/timer's, with timer_stop added.
 *
 * The time arithmetic is proved on src/timer.c with the absence of runtime
 * errors: no conversion or deadline overflows, whatever the counter or the
 * firmware's frequency reads. */
#ifndef TIMER_H
#define TIMER_H

#include <stdbool.h>
#include <stdint.h>

/* Read the frequency and enable the timer, with no deadline set. False,
 * and the timer left off, if the frequency is 0 or above 1 GHz. The model
 * reads the contract as a choice: the timer may or may not come up. */
/*@ ensures \result == 0 || \result == 1; */
bool timer_init(void);

/* The time since boot, in nanoseconds; 0 before timer_init succeeds, and
 * UINT64_MAX once the count is past what nanoseconds can hold. */
uint64_t timer_now_ns(void);

/* Set the next interrupt `period_ms` milliseconds from now, at the latest
 * representable count if that is past it; nothing before timer_init
 * succeeds. */
/*@ requires period_ms > 0; */
void timer_rearm(uint64_t period_ms);

/* Clear the deadline: the timer fires no more until timer_rearm, and its
 * level-triggered interrupt drops. */
void timer_stop(void);

#endif /* TIMER_H */
