#ifndef QUEUE_H
#define QUEUE_H

#include <stdbool.h>
#include "echo_server_types.h"

void queue_init(uintptr_t shared_ptr);
bool is_empty(uintptr_t shared_ptr);
bool is_full(uintptr_t shared_ptr);
void enqueue(uintptr_t shared_ptr, int c);
int dequeue(uintptr_t shared_ptr);
void transfer(uintptr_t from_ptr, uintptr_t to_ptr);

// Indicate to producer of the queue that consumer requires signalling.
void signal_request(uintptr_t shared_ptr);
// Consumer of the queue requires signalling.
bool signal_require(uintptr_t shared_ptr);
// Indicate to producer of the queue that consumer has been signalled.
void signal_cancel(uintptr_t shared_ptr);

#endif