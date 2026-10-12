#ifndef TESTFOO_H
#define TESTFOO_H

#include <stdbool.h>
#include <stdint.h>
#include "gen/types.h"

// Operate on the int at int_store_vaddr.
void foo_store_val(int val);
void foo_lookup(void);
void foo_two(void);


// Returns its argument doubled.
int64_t foo_two_c(int64_t);

#endif