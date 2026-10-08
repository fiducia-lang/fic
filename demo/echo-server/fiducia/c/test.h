#ifndef TEST_H
#define TEST_H

#include "gen/types.h"

// a_b: PD a woken up by PD b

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