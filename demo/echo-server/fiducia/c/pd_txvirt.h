#ifndef PD_TXVIRT_H
#define PD_TXVIRT_H

#include <stdbool.h>
#include <stdint.h>
#include "gen/types.h"

void init_txvirt(void);
bool txvirt_return(void);
bool txvirt_provide(void);

#endif