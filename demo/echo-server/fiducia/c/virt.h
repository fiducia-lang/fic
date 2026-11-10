/* The virtualisers' address translation and rx demultiplexing. */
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
bool for_client(uintptr_t data, struct Buf b);

#endif
