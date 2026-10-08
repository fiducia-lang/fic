#ifndef QUEUE_H
#define QUEUE_H

#include <stdbool.h>
#include "gen/types.h"

void queue_init(uintptr_t shared_ptr);
bool is_empty(uintptr_t shared_ptr);
bool is_full(uintptr_t shared_ptr);
void enqueue(uintptr_t shared_ptr, int c);
int dequeue(uintptr_t shared_ptr);
void transfer(uintptr_t from_ptr, uintptr_t to_ptr);

// Consumer: ask the producer for a notification.
void signal_request(uintptr_t shared_ptr);
// Producer: does the consumer want a notification?
bool signal_require(uintptr_t shared_ptr);
// Producer: the consumer has been notified.
void signal_cancel(uintptr_t shared_ptr);

#endif