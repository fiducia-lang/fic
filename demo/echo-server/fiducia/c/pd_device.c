#include "c/pd_device.h"
#include <microkit.h>
#include "c/queue.h"
#include "c/util.h"

extern uintptr_t q_eth_virtio_tx_vaddr;
extern uintptr_t q_virtio_eth_rx_vaddr;

void init_device(void) {
    if(!((struct Queue *)q_eth_virtio_tx_vaddr)->init_done) queue_init(q_eth_virtio_tx_vaddr);
    if(!((struct Queue *)q_virtio_eth_rx_vaddr)->init_done) queue_init(q_virtio_eth_rx_vaddr);
    
    microkit_dbg_puts("device: init\n");
}

void device_notified(void) {
    microkit_dbg_puts("device: notified\n");
}