#include "c/test.h"
#include <microkit.h>
#include "c/util.h"

void client_tx(void) {
    microkit_dbg_puts("client woken up by tx_virt\n");
}

void client_copy(void) {
    microkit_dbg_puts("client woken up by copy\n");
}

void tx_client(void) {
    microkit_dbg_puts("tx_virt woken up by client\n");
}

void tx_eth(void) {
    microkit_dbg_puts("tx_virt woken up by driver\n");
}

void copy_rx(void) {
    microkit_dbg_puts("copy woken up by rx_virt\n");
}

void copy_client(void) {
    microkit_dbg_puts("copy woken up by client\n");
}

void rx_copy(void) {
    microkit_dbg_puts("rx_virt woken up by copy\n");
}

void rx_eth(void) {
    microkit_dbg_puts("rx_virt woken up by driver\n");
}

void eth_tx(void) {
    microkit_dbg_puts("driver woken up by tx_virt\n");
}

void eth_rx(void) {
    microkit_dbg_puts("driver woken up by rx_virt\n");
}

void eth_dev(void) {
    microkit_dbg_puts("driver woken up by device\n");
}

void dev_eth(void) {
    microkit_dbg_puts("device woken up by driver\n");
}

void dev_tally(int r) {
    microkit_dbg_puts("tally: ");
    put16(r);
    microkit_dbg_puts("\n");
}