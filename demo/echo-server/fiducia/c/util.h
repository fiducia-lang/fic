#ifndef UTIL_H
#define UTIL_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include "echo_server_types.h"

void put8(uint8_t x);
void put16(uint16_t x);
void puthex16(uint16_t x);
void puthex64(uint64_t x);

#endif