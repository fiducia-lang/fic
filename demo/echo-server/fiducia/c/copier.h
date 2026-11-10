/* The copier's one job. */
#ifndef COPIER_H
#define COPIER_H

#include <stdint.h>

#include "gen/types.h"

struct Buf copy_frame(uintptr_t to, struct Buf c, uintptr_t from, struct Buf v);

#endif
