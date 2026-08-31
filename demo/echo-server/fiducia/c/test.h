#ifndef TEST_H
#define TEST_H

#include "echo_server_types.h"

//PD1_PD2 : PD1 woken up by PD2

void client_copy(void);
void client_tx(void);

void copy_client(void);
void copy_rx(void);

void tx_client(void);
void tx_eth(void);

void rx_copy(void);
void rx_eth(void);

void eth_tx(void);
void eth_rx(void);
void eth_dev(void);

void dev_eth(void);
void dev_tally(int r);
#endif