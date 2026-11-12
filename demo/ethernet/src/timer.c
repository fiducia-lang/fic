/* A periodic timer over the Arm generic timer; see timer.h.
 *
 * Conversions between ticks and nanoseconds follow sDDF's timer_common.c:
 * split the period into whole units and a remainder, so nothing overflows
 * until the result itself would. Every path is total: a count or deadline
 * past what 64 bits hold saturates instead of wrapping. */
#include <stdint.h>

#include "generic_timer.h"
#include "timer.h"

#define GIGA 1000000000ULL
#define NS_PER_MS 1000000ULL

/* Ticks per second; 0 until timer_init accepts the firmware's. */
static uint64_t freq;

/*@ requires 0 < input <= GIGA && 0 < target <= GIGA;
    requires period / input < UINT64_MAX / target;
    assigns \nothing;
    ensures \result == (period * target) / input; */
static uint64_t period_transform(uint64_t period, uint64_t target, uint64_t input)
{
    uint64_t whole = (period / input) * target;
    uint64_t rest = ((period % input) * target) / input;
    return whole + rest;
}

/*@ requires 0 < f <= GIGA;
    assigns \nothing;
    ensures ticks / f < UINT64_MAX / GIGA ==> \result == (ticks * GIGA) / f;
    ensures ticks / f >= UINT64_MAX / GIGA ==> \result == UINT64_MAX; */
static uint64_t ticks_to_ns(uint64_t ticks, uint64_t f)
{
    if (ticks / f >= UINT64_MAX / GIGA) {
        return UINT64_MAX;
    }
    return period_transform(ticks, GIGA, f);
}

/*@ requires 0 < f <= GIGA;
    assigns \nothing;
    ensures ns / GIGA < UINT64_MAX / f ==> \result == (ns * f) / GIGA;
    ensures ns / GIGA >= UINT64_MAX / f ==> \result == UINT64_MAX; */
static uint64_t ns_to_ticks(uint64_t ns, uint64_t f)
{
    if (ns / GIGA >= UINT64_MAX / f) {
        return UINT64_MAX;
    }
    return period_transform(ns, f, GIGA);
}

/*@ assigns \nothing;
    ensures \result == now + period || \result == UINT64_MAX;
    ensures now <= UINT64_MAX - period ==> \result == now + period; */
static uint64_t deadline_after(uint64_t now, uint64_t period)
{
    if (now > UINT64_MAX - period) {
        return UINT64_MAX;
    }
    return now + period;
}

bool timer_init(void)
{
    uint64_t f = gt_freq();
    if (f == 0 || f > GIGA) {
        return false;
    }
    freq = f;
    gt_set_compare(UINT64_MAX);
    gt_enable();
    return true;
}

uint64_t timer_now_ns(void)
{
    if (freq == 0 || freq > GIGA) {
        return 0;
    }
    return ticks_to_ns(gt_counter(), freq);
}

void timer_rearm(uint64_t period_ms)
{
    uint64_t f = freq;
    if (f == 0 || f > GIGA) {
        return;
    }
    uint64_t period_ns = period_ms <= UINT64_MAX / NS_PER_MS ? period_ms * NS_PER_MS : UINT64_MAX;
    uint64_t deadline = deadline_after(ticks_to_ns(gt_counter(), f), period_ns);
    gt_set_compare(ns_to_ticks(deadline, f));
}

void timer_stop(void)
{
    gt_set_compare(UINT64_MAX);
}
