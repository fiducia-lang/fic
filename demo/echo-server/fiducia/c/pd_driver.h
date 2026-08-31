#ifndef PD_DRIVER_H
#define PD_DRIVER_H

#include <stdbool.h>
#include <stdint.h>
#include "echo_server_types.h"

void init_driver(void);
void eth_tx_return(void);
void eth_tx_provide(void);
void eth_rx_return(void);
void eth_rx_provide(void);
void driver_notified_tx(void);
void driver_notified_rx(void);
void driver_notified_irq(void);

#endif