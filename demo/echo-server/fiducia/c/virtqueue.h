#ifndef VIRTQUEUE_H
#define VIRTQUEUE_H

#include <stdbool.h>
#include "echo_server_types.h"

void virtqueue_init(uintptr_t shared_ptr);
bool virt_avail_empty(uintptr_t shared_ptr);
bool virt_used_empty(uintptr_t shared_ptr);
bool virt_avail_full(uintptr_t shared_ptr);
bool virt_used_full(uintptr_t shared_ptr);
void virt_avail_enqueue(uintptr_t shared_ptr, int c);
int virt_avail_dequeue(uintptr_t shared_ptr);
void virt_used_enqueue(uintptr_t shared_ptr, int c);
int virt_used_dequeue(uintptr_t shared_ptr);
// void virt_transfer(uintptr_t from_ptr, uintptr_t to_ptr);

#endif