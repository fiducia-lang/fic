/* The virtualisers' address translation, rx routing and buffer ownership. */
#ifndef VIRT_H
#define VIRT_H

#include <stdbool.h>
#include <stdint.h>

#include "gen/types.h"

struct Buf nth_io(int64_t i, uintptr_t io_base);
struct Buf nth_offset(int64_t i);
struct Buf to_offset(struct Buf b, uintptr_t io_base);
struct Buf to_io(struct Buf b, uintptr_t io_base);
bool valid_offset(struct Buf b);
int64_t route(uintptr_t data, struct Buf b);
bool release(struct Buf b);
int64_t owner(struct Buf b, uintptr_t io0, uintptr_t io1);
struct Buf owned_offset(struct Buf b, uintptr_t io0, uintptr_t io1);

#endif
