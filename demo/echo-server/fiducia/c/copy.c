#include "queue.h"

bool cli_notified, rx_notified;

void init_copy(void) {
    signal_request(q_rxvirt_copy_active);
}

void copy_rx_return(void) {

    bool client_enqueued = false;
    bool virt_enqueued = false;
    bool reprocess = true;

    while (reprocess) {
        while (!is_empty(q_rxvirt_copy_active)) {
            if (is_empty(q_client_copy_free)) {
                int cli_buffer = dequeue(q_client_copy_free);
                microkit_dbg_puts("copy: dequeue(q_client_copy_free)\n");
                int rx_buffer = dequeue(q_rxvirt_copy_active);
                microkit_dbg_puts("copy: dequeue(q_rxvirt_copy_active)\n");
                enqueue(q_copy_client_active, cli_buffer);
                microkit_dbg_puts("copy: enqueue(q_copy_client_active)\n");
                enqueue(q_copy_rxvirt_free, rx_buffer);
                microkit_dbg_puts("copy: enqueue(q_copy_rxvirt_free)\n");

                client_enqueued = true;
            } else {
                microkit_dbg_puts("copy: no free client buffers available!\n");
                int rx_buffer = dequeue(q_rxvirt_copy_active);
                microkit_dbg_puts("copy: dequeue(q_rxvirt_copy_active)\n");
                enqueue(q_copy_rxvirt_free, rx_buffer);
                microkit_dbg_puts("copy: enqueue(q_copy_rxvirt_free)\n");
            }
            virt_enqueued = true;
        }

        signal_request(q_rxvirt_copy_active);
        microkit_dbg_puts("copy: signal_request(q_rxvirt_copy_active)\n");
        reprocess = false;

        if (!is_empty(q_rxvirt_copy_active)) {
            signal_cancel(q_rxvirt_copy_active);
            microkit_dbg_puts("copy: signal_cancel(q_rxvirt_copy_active)\n");
            reprocess = true;
        }
    }

    if (client_enqueued && signal_require(q_copy_client_active)) {
        signal_cancel(q_copy_client_active);
        cli_notified = true;
        microkit_dbg_puts("copy: set cli_notified, signal_cancel(q_rxvirt_copy_active)\n");
    }

    if (virt_enqueued && signal_require(q_copy_rxvirt_free)) {
        signal_cancel(q_copy_rxvirt_free);
        rx_notified = true;
        microkit_dbg_puts("copy: set rx_notified, signal_cancel(q_rxvirt_copy_active)\n");
    }
}