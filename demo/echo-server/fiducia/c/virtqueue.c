#include "c/queue.h"
#include <microkit.h>
#include "c/util.h"

void virtqueue_init(uintptr_t shared_ptr) {
    struct Virtq *shared = (struct Virtq *)shared_ptr;
    shared->avail_head = 0;
    shared->avail_tail = 0;
    for(int i = 0; i < QUEUE_CAPACITY; i++)
        shared->avail[i] = 0;

    for(int i = 0; i < QUEUE_CAPACITY; i++)
        shared->used[i] = 0;

    for(int i = 0; i < QUEUE_CAPACITY; i++)
        shared->avail_active[i] = 0;
    
    for(int i = 0; i < QUEUE_CAPACITY; i++)
        shared->used_active[i] = 0;
}

bool virt_avail_empty(uintptr_t shared_ptr) {
    struct Virtq *shared = (struct Virtq *)shared_ptr;
    return !shared->avail_active[shared->avail_head];
}

bool virt_used_empty(uintptr_t shared_ptr) {
    struct Virtq *shared = (struct Virtq *)shared_ptr;
    return !shared->used_active[shared->used_head];
}

bool virt_avail_full(uintptr_t shared_ptr) {
    struct Virtq *shared = (struct Virtq *)shared_ptr;
    return shared->avail_active[shared->avail_tail];
}

bool virt_used_full(uintptr_t shared_ptr) {
    struct Virtq *shared = (struct Virtq *)shared_ptr;
    return shared->avail_active[shared->avail_tail];
}

void virt_avail_enqueue(uintptr_t shared_ptr, int c) {
    struct Virtq *shared = (struct Virtq *)shared_ptr;
    int b = shared->avail_active[shared->avail_tail];
    if(b) return; //queue points to an active index, so queue is full, do nothing
    else {
    shared->avail[shared->avail_tail] = c;
    shared->avail_active[shared->avail_tail] = 1;
    shared->avail_tail = (shared->avail_tail+1)%QUEUE_CAPACITY;
    }
}

void virt_used_enqueue(uintptr_t shared_ptr, int c) {
    struct Virtq *shared = (struct Virtq *)shared_ptr;
    int b = shared->used_active[shared->used_tail];
    if(b) return; //queue points to an active index, so queue is full, do nothing
    else {
    shared->used[shared->used_tail] = c;
    shared->used_active[shared->used_tail] = 1;
    shared->used_tail = (shared->used_tail+1)%QUEUE_CAPACITY;
    }
}

int virt_avail_dequeue(uintptr_t shared_ptr) {
    struct Virtq *shared = (struct Virtq *)shared_ptr;
    int c = shared->avail_active[shared->avail_head];
    shared->avail_active[shared->avail_head] = 0;
    shared->avail_head = (shared->avail_head+1)%QUEUE_CAPACITY;
    return c;
}

int virt_used_dequeue(uintptr_t shared_ptr) {
    struct Virtq *shared = (struct Virtq *)shared_ptr;
    int c = shared->used_active[shared->used_head];
    shared->used_active[shared->used_head] = 0;
    shared->used_head = (shared->used_head+1)%QUEUE_CAPACITY;
    return c;
}