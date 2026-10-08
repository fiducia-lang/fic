#ifndef PD_CLIENT_H
#define PD_CLIENT_H

#include <stdbool.h>
#include <stdint.h>
#include "gen/types.h"

void init_client(void);
bool client_receive(void);

#endif