/* Lamport's single-producer single-consumer queue, as sDDF's net queue is:
 * the producer alone moves `tail` and the consumer alone moves `head`, so
 * neither takes a lock. The indices run free and are reduced to a slot on
 * use. A region is zeroed at boot, which is the empty ring. */
#include "ring.h"

struct ring {
    uint32_t head;
    uint32_t tail;
    struct Desc slot[];
};

/* The slot is written before `tail` says it is there. */
static inline void barrier(void)
{
    __sync_synchronize();
}

bool ring_ready(uintptr_t ring)
{
    const volatile struct ring *r = (const volatile struct ring *)ring;
    return r->head != r->tail;
}

struct Desc ring_take(uintptr_t ring, uint8_t cap)
{
    volatile struct ring *r = (volatile struct ring *)ring;
    uint32_t head = r->head;
    struct Desc d;
    d.buf = r->slot[head % cap].buf;
    d.frame = r->slot[head % cap].frame;
    barrier();
    r->head = head + 1;
    return d;
}

void ring_put(uintptr_t ring, uint8_t cap, uint8_t buf, uint8_t frame)
{
    volatile struct ring *r = (volatile struct ring *)ring;
    uint32_t tail = r->tail;
    if (tail - r->head == cap) {
        return;
    }
    r->slot[tail % cap].buf = buf;
    r->slot[tail % cap].frame = frame;
    barrier();
    r->tail = tail + 1;
}
