#include "c/pd_rxvirt.h"
#include <microkit.h>
#include "c/queue.h"
#include "c/util.h"

static bool notify_drv;

extern uintptr_t q_eth_rx_a_vaddr;
extern uintptr_t q_rx_eth_f_vaddr;
extern uintptr_t q_rx_cpy0_a_vaddr;
extern uintptr_t q_cpy0_rx_f_vaddr;

void init_rxvirt(void) {

    if(!((struct Queue *)q_rx_cpy0_a_vaddr)->init_done) queue_init(q_rx_cpy0_a_vaddr);
    if(!((struct Queue *)q_cpy0_rx_f_vaddr)->init_done) queue_init(q_cpy0_rx_f_vaddr);
    if(!((struct Queue *)q_eth_rx_a_vaddr)->init_done) queue_init(q_eth_rx_a_vaddr);
    if(!((struct Queue *)q_rx_eth_f_vaddr)->init_done) queue_init(q_rx_eth_f_vaddr);

    while(!is_full(q_rx_eth_f_vaddr))
        enqueue(q_rx_eth_f_vaddr, 0);

    //request active buffers from driver, and free buffers from copies

    signal_request(q_eth_rx_a_vaddr); 
    signal_request(q_cpy0_rx_f_vaddr);

    // TODO: notify eth-rx-free queue

    microkit_dbg_puts("rxvirt: signal_request eth_f, copy_f\n");
}

void rxvirt_return(void)
{
    bool reprocess = true;
    bool notify_clients[NUM_CLIENTS] = { false };
    while (reprocess) {
        while (!is_empty(q_eth_rx_a_vaddr)) {
            int eth_buffer = dequeue(q_eth_rx_a_vaddr);
            enqueue(q_rx_cpy0_a_vaddr, eth_buffer);
            //abstraction : the queue buffers store the copy/client ID
            //so we can notify the client/copy associated with the ID we just dequeued from the eth-rx-active queue
            notify_clients[eth_buffer] = 1; 
        }

        signal_request(q_eth_rx_a_vaddr);
        microkit_dbg_puts("rxvirt: signal_request(q_eth_rx_a_vaddr)\n");
        reprocess = false;

        if (!is_empty(q_eth_rx_a_vaddr)) {
            signal_cancel(q_eth_rx_a_vaddr);
            reprocess = true;
        }
    }

    for (int client = 0; client < NUM_CLIENTS; client++) {
        if (notify_clients[client] && signal_require(q_rx_cpy0_a_vaddr)) {
            signal_cancel(q_rx_cpy0_a_vaddr);
            microkit_dbg_puts("rxvirt: signal_cancel(q_rx_cpy0_a_vaddr)\n");
            // TODO: set notify bit
        }
    }
}

void rxvirt_provide(void)
{
    for (int client = 0; client < NUM_CLIENTS; client++) {
        bool reprocess = true;
        while (reprocess) {
            while (!is_empty(q_cpy0_rx_f_vaddr)) {

                int cpy_buffer = dequeue(q_cpy0_rx_f_vaddr);
                enqueue(q_eth_rx_a_vaddr, cpy_buffer);
                notify_drv = true;
            }

            signal_request(q_cpy0_rx_f_vaddr);
            microkit_dbg_puts("rxvirt: signal_request(q_cpy0_rx_f_vaddr)\n");
            reprocess = false;

            if (!is_empty(q_cpy0_rx_f_vaddr)) {
                signal_cancel(q_cpy0_rx_f_vaddr);
                microkit_dbg_puts("rxvirt: signal_cancel(q_cpy0_rx_f_vaddr)\n");
                reprocess = true;
            }
        }
    }

    if (notify_drv && signal_require(q_rx_eth_f_vaddr)) {
        signal_cancel(q_rx_eth_f_vaddr);
        microkit_dbg_puts("rxvirt: signal_cancel(q_rx_eth_f_vaddr)\n");
        notify_drv = false;
        //TODO: notify bit
    }
}

void rxvirt_notified(void) {
    microkit_dbg_puts("rxvirt: notified\n");
    rxvirt_return();
    rxvirt_provide();
}