#include "c/queue.h"
#include <microkit.h>
#include "c/util.h"

void queue_init(uintptr_t shared_ptr) {
    struct Queue *shared = (struct Queue *)shared_ptr;
    shared->head = 0;
    shared->tail = 0;
    for(int i = 0; i < QUEUE_CAPACITY; i++)
        shared->buffer[i] = 0;

    for(int i = 0; i < QUEUE_CAPACITY; i++)
        shared->active[i] = 0;
    
    shared->signalled = 0;
    shared->init_done = 1;
}

bool is_empty(uintptr_t shared_ptr) {
    struct Queue *shared = (struct Queue *)shared_ptr;
    return !shared->active[shared->head];
}

bool is_full(uintptr_t shared_ptr) {
    struct Queue *shared = (struct Queue *)shared_ptr;
    return shared->active[shared->tail];
}

void enqueue(uintptr_t shared_ptr, int c) {
    struct Queue *shared = (struct Queue *)shared_ptr;
    int b = shared->active[shared->tail];
    if(b) return; //queue points to an active index, so queue is full, do nothing
    else {
    shared->buffer[shared->tail] = c;
    shared->active[shared->tail] = 1;
    shared->tail = (shared->tail+1)%QUEUE_CAPACITY;
    }
}

int dequeue(uintptr_t shared_ptr) {
    struct Queue *shared = (struct Queue *)shared_ptr;
    int c = shared->buffer[shared->head];
    shared->active[shared->head] = 0;
    shared->head = (shared->head+1)%QUEUE_CAPACITY;
    return c;
}

void transfer(uintptr_t from_ptr, uintptr_t to_ptr) {
    struct Queue *from = (struct Queue *)from_ptr;
    int buf = from->buffer[from->head];
    dequeue(from_ptr);
    enqueue(to_ptr, buf);
}

//Indicate to producer of the queue that consumer requires signalling.
void signal_request(uintptr_t shared_ptr) {
    struct Queue *shared = (struct Queue *)shared_ptr;
    shared->signalled = 1;
}

// Consumer of the queue requires signalling.
bool signal_require(uintptr_t shared_ptr) {
    struct Queue *shared = (struct Queue *)shared_ptr;
    return shared->signalled;
}

// Indicate to producer of the queue that consumer has been signalled.
void signal_cancel(uintptr_t shared_ptr) {
    struct Queue *shared = (struct Queue *)shared_ptr;
    shared->signalled = 0;
}
