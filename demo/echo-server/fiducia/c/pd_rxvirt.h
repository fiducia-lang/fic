#ifndef PD_RXVIRT_H
#define PD_RXVIRT_H

#include <stdbool.h>
#include <stdint.h>
#include "echo_server_types.h"

void init_rxvirt(void);
void rxvirt_notified(void);
void rxvirt_return(void);
void rxvirt_provide(void);

#endif