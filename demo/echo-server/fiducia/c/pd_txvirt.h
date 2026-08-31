#ifndef PD_TXVIRT_H
#define PD_TXVIRT_H

#include <stdbool.h>
#include <stdint.h>
#include "echo_server_types.h"

void init_txvirt(void);
void txvirt_return(void);
void txvirt_provide(void);
void txvirt_notified(void);

#endif