#ifndef TESTBAR_H
#define TESTBAR_H

#include <stdbool.h>
#include <stdint.h>
#include "gen/types.h"


// Operate on the int at int_store_vaddr.
void bar_store_val(int val);
void bar_lookup(void);
void bar_three(void);


// Returns its argument tripled.
int64_t bar_three_c(int64_t);


#endif