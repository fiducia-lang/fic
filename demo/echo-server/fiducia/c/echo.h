/* The echo client's replies: ARP, ICMP echo, UDP echo (port 7). */
#ifndef ECHO_H
#define ECHO_H

#include <stdbool.h>
#include <stdint.h>

#include "gen/types.h"

struct Buf nth_rx(int64_t i);
bool wants_reply(int64_t client, uintptr_t rx, struct Buf b);
struct Buf build_reply(int64_t client, uintptr_t tx, struct Buf t, uintptr_t rx, struct Buf b);

#endif
