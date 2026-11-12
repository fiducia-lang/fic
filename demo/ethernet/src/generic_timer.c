/* The Arm generic timer's registers; see generic_timer.h. */
#include "generic_timer.h"

#define CNTP_CTL_ENABLE (1u << 0)

uint64_t gt_counter(void)
{
    uint64_t v;
    __asm__ volatile("mrs %0, cntpct_el0" : "=r"(v));
    return v;
}

uint64_t gt_freq(void)
{
    uint64_t v;
    __asm__ volatile("mrs %0, cntfrq_el0" : "=r"(v));
    return v;
}

void gt_set_compare(uint64_t ticks)
{
    __asm__ volatile("msr cntp_cval_el0, %0" ::"r"(ticks));
}

void gt_enable(void)
{
    uint64_t ctl = CNTP_CTL_ENABLE;
    __asm__ volatile("msr cntp_ctl_el0, %0" ::"r"(ctl));
}
