#include "c/pd_driver.h"
#include <microkit.h>
#include "c/queue.h"
#include "c/virtqueue.h"
#include "c/util.h"

static bool notify_txvirt, notify_rxvirt, notify_virtio_rx, notify_virtio_tx;
extern uintptr_t q_tx_eth_a_vaddr;
extern uintptr_t q_eth_tx_f_vaddr;
extern uintptr_t q_eth_rx_a_vaddr;
extern uintptr_t q_rx_eth_f_vaddr;
extern uintptr_t q_eth_virtio_tx_vaddr;
extern uintptr_t q_virtio_eth_rx_vaddr;

void init_driver(void) {
    if(!((struct Queue *)q_tx_eth_a_vaddr)->init_done) queue_init(q_tx_eth_a_vaddr);
    if(!((struct Queue *)q_eth_tx_f_vaddr)->init_done) queue_init(q_eth_tx_f_vaddr);
    if(!((struct Queue *)q_eth_rx_a_vaddr)->init_done) queue_init(q_eth_rx_a_vaddr);
    if(!((struct Queue *)q_rx_eth_f_vaddr)->init_done) queue_init(q_rx_eth_f_vaddr);

    signal_request(q_tx_eth_a_vaddr);
    signal_request(q_rx_eth_f_vaddr);
    microkit_dbg_puts("driver: signal_request tx_a, rx_f\n");
}


bool eth_tx_provide(void) {
    bool transferred = false;
    bool reprocess = true;
    while (reprocess) {
        while (!virt_avail_full(q_eth_virtio_tx_vaddr) && !is_empty(q_tx_eth_a_vaddr)) {
            int tx_buffer = dequeue(q_tx_eth_a_vaddr);
            virt_avail_enqueue(q_eth_virtio_tx_vaddr, tx_buffer);
            transferred = true;
        }

        signal_request(q_tx_eth_a_vaddr);
        reprocess = false;

        if (!is_empty(q_tx_eth_a_vaddr) && !virt_avail_full(q_eth_virtio_tx_vaddr)) {
            signal_cancel(q_tx_eth_a_vaddr);
            reprocess = true;
        }
    }

    if (transferred)
        notify_virtio_tx=1;

    return notify_virtio_tx;
}

bool eth_rx_provide(void) {
    bool transferred = false;
    bool reprocess = true;
    while (reprocess) {
        while (!virt_avail_full(q_virtio_eth_rx_vaddr) && !is_empty(q_rx_eth_f_vaddr)) {
            int rx_buffer = dequeue(q_rx_eth_f_vaddr);
            virt_avail_enqueue(q_virtio_eth_rx_vaddr, rx_buffer);
            transferred = true;
        }

        signal_request(q_rx_eth_f_vaddr);
        reprocess = false;

        if (!is_empty(q_rx_eth_f_vaddr) && !virt_avail_full(q_virtio_eth_rx_vaddr)) {
            signal_cancel(q_rx_eth_f_vaddr);
            reprocess = true;
        }
    }

    if (transferred)
        notify_virtio_rx=1;

    return notify_virtio_rx;
}

bool eth_tx_return(void) {
    bool enqueued = false;
    bool reprocess = true;
    while (!virt_used_empty(q_eth_virtio_tx_vaddr) && !is_full(q_eth_tx_f_vaddr)) {
            int vio_used = virt_used_dequeue(q_eth_virtio_tx_vaddr);
            virt_avail_enqueue(q_eth_tx_f_vaddr, vio_used);
            enqueued = true;
    }

    if (enqueued && signal_require(q_eth_tx_f_vaddr)) {
        signal_cancel(q_eth_tx_f_vaddr);
        notify_txvirt=1;
    }
    return notify_txvirt;
}

bool eth_rx_return(void) {
    bool enqueued = false;
    bool reprocess = true;
    while (!virt_used_empty(q_virtio_eth_rx_vaddr) && !is_full(q_eth_rx_a_vaddr)) {
            int vio_used = virt_used_dequeue(q_virtio_eth_rx_vaddr);
            virt_avail_enqueue(q_eth_rx_a_vaddr, vio_used);
            enqueued = true;
    }

    if (enqueued && signal_require(q_eth_rx_a_vaddr)) {
        signal_cancel(q_eth_rx_a_vaddr);
        notify_rxvirt=1;
    }

    return notify_rxvirt;
}

// void driver_notified_tx(void) {
//     microkit_dbg_puts("driver: notified by txvirt\n");
//     eth_tx_provide();
// }

// void driver_notified_rx(void) {
//     microkit_dbg_puts("driver: notified by rxvirt\n");
//     eth_rx_provide();
// }

// void driver_notified_irq(void) {
//     microkit_dbg_puts("driver: notified by device\n");
//     eth_tx_return();
//     eth_tx_provide();
//     eth_rx_return();
// }