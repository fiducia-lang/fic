#ifndef PD_CLIENT_H
#define PD_CLIENT_H

#include <stdbool.h>
#include <stdint.h>
#include "echo_server_types.h"

void init_client(void);
void client_receive(void);

#endif