#ifndef TESTFOO_H
#define TESTFOO_H

#include <stdbool.h>
#include <stdint.h>
#include "foobar_types.h"

// for memory manipulation


//stores an int value in the shared memory region
void foo_store_val(int val);
//finds the int value stored in the shared memory region
void foo_lookup(void);
//doubles the int found in shared memory and stores it back
void foo_two(void);


//doubles the int sent by bar through channel communication and sends it back
int foo_two_c(int);

#endif