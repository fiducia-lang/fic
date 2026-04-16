/*
 * timer_driver.c — stub for timer_driver.
 * TODO: replace with sddf/drivers/timer/arm/timer.c
 */
#include <microkit.h>
#include <stdint.h>

uint64_t irq_ch;
uint64_t ch_timer_client0;
uint64_t ch_timer_client1;

void init(void) {}
void notified(microkit_channel ch) { (void)ch; }
microkit_msginfo protected(microkit_channel ch, microkit_msginfo msginfo)
{
    (void)ch; (void)msginfo;
    return microkit_msginfo_new(0, 0);
}
