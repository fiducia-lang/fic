#include "c/pd_device.h"
#include <microkit.h>
#include "c/queue.h"
#include "c/virtqueue.h"
#include "c/util.h"

extern uintptr_t q_eth_virtio_tx_vaddr;
extern uintptr_t q_virtio_eth_rx_vaddr;

void init_device(void) {
    if(!((struct Queue *)q_eth_virtio_tx_vaddr)->init_done) queue_init(q_eth_virtio_tx_vaddr);
    if(!((struct Queue *)q_virtio_eth_rx_vaddr)->init_done) queue_init(q_virtio_eth_rx_vaddr);
    
    microkit_dbg_puts("device: init\n");
}

void process_bufs() {
    struct Virtq *q_eth_vtx = (struct Virtq *)q_eth_virtio_tx_vaddr;
    struct Virtq *q_eth_vrx = (struct Virtq *)q_virtio_eth_rx_vaddr;
    while(!virt_avail_empty(q_eth_virtio_tx_vaddr) && !virt_used_full(q_eth_virtio_tx_vaddr)) {
        int buf = q_eth_vtx->avail[q_eth_vtx->avail_head];
        virt_avail_dequeue(q_eth_virtio_tx_vaddr);
        virt_used_enqueue(q_eth_virtio_tx_vaddr, buf);
        microkit_dbg_puts("here\n");
    }

    while(!virt_avail_empty(q_virtio_eth_rx_vaddr) && !virt_used_full(q_virtio_eth_rx_vaddr)) {
        int buf = q_eth_vrx->avail[q_eth_vrx->avail_head];
        virt_avail_dequeue(q_virtio_eth_rx_vaddr);
        virt_used_enqueue(q_virtio_eth_rx_vaddr, buf);
        microkit_dbg_puts("here2\n");
    }
}

void device_notified(void) {
    process_bufs();
}