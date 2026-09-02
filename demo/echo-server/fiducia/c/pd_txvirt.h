#ifndef PD_TXVIRT_H
#define PD_TXVIRT_H

#include <stdbool.h>
#include <stdint.h>
#include "echo_server_types.h"

void init_txvirt(void);
bool txvirt_return(void);
bool txvirt_provide(void);

#endif