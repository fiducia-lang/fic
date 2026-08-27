#ifndef TESTBAR_H
#define TESTBAR_H

#include <stdbool.h>
#include <stdint.h>
#include "foobar_types.h"


// for memory manipulation

//stores an int value in the shared memory region
void bar_store_val(int val);
//finds the int value stored in the shared memory region
void bar_lookup(void);
//triples the int found in shared memory and stores it back
void bar_three(void);


//triples the int sent by foo through channel communication and sends it back
int bar_three_c(int);


#endif