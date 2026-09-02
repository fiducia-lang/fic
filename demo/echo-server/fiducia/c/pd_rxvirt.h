#ifndef PD_RXVIRT_H
#define PD_RXVIRT_H

#include <stdbool.h>
#include <stdint.h>
#include "echo_server_types.h"

void init_rxvirt(void);
bool rxvirt_return(void);
bool rxvirt_provide(void);

#endif