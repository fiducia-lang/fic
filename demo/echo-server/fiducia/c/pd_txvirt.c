#include "c/pd_txvirt.h"
#include <microkit.h>
#include "c/queue.h"
#include "c/util.h"

extern uintptr_t q_tx_eth_a_vaddr;
extern uintptr_t q_eth_tx_f_vaddr;
extern uintptr_t q_cli0_tx_a_vaddr;
extern uintptr_t q_tx_cli0_f_vaddr;


void init_txvirt(void) {
    if(!((struct Queue *)q_tx_eth_a_vaddr)->init_done) queue_init(q_tx_eth_a_vaddr);
    if(!((struct Queue *)q_eth_tx_f_vaddr)->init_done) queue_init(q_eth_tx_f_vaddr);
    if(!((struct Queue *)q_cli0_tx_a_vaddr)->init_done) queue_init(q_cli0_tx_a_vaddr);
    if(!((struct Queue *)q_tx_cli0_f_vaddr)->init_done) queue_init(q_tx_cli0_f_vaddr);

    //request free buffers from driver, and active buffers from clients

    signal_request(q_eth_tx_f_vaddr);
    signal_request(q_cli0_tx_a_vaddr);

    microkit_dbg_puts("txvirt: signal_request eth_f, cli_a\n");
}

void txvirt_provide(void)
{
    bool enqueued = false;
    for (int client = 0; client < NUM_CLIENTS; client++) {
        bool reprocess = true;
        while (reprocess) {
            while (!is_empty(q_cli0_tx_a_vaddr)) {
                int cli_buffer = dequeue(q_cli0_tx_a_vaddr);
                enqueue(q_tx_eth_a_vaddr, cli_buffer);
                enqueued = true;
            }

            signal_request(q_cli0_tx_a_vaddr);
            microkit_dbg_puts("txvirt: signal_request(q_cli0_tx_a_vaddr)\n");
            reprocess = false;

            if (!is_empty(q_cli0_tx_a_vaddr)) {
                signal_cancel(q_cli0_tx_a_vaddr);
                microkit_dbg_puts("txvirt: signal_cancel(q_cli0_tx_a_vaddr)\n");
                reprocess = true;
            }
        }
    }

    if (enqueued && signal_require(q_tx_eth_a_vaddr)) {
        signal_cancel(q_tx_eth_a_vaddr);
        microkit_dbg_puts("txvirt: signal_cancel(q_tx_eth_a_vaddr)\n");
        //TODO notify
    }
}

void txvirt_return(void)
{
    bool reprocess = true;
    bool notify_clients[NUM_CLIENTS] = { false };
    while (reprocess) {
        while (!is_empty(q_eth_tx_f_vaddr)) {
            int cli = dequeue(q_eth_tx_f_vaddr);

            enqueue(q_tx_cli0_f_vaddr, cli);
            notify_clients[cli] = true;
        }

        signal_request(q_eth_tx_f_vaddr);
        microkit_dbg_puts("txvirt: signal_request(q_eth_tx_f_vaddr)\n");
        reprocess = false;

        if (!is_empty(q_eth_tx_f_vaddr)) {
            signal_cancel(q_eth_tx_f_vaddr);
            microkit_dbg_puts("txvirt: signal_cancel(q_eth_tx_f_vaddr)\n");
            reprocess = true;
        }
    }

    for (int client = 0; client < NUM_CLIENTS; client++) {
        if (notify_clients[client] && signal_require(q_tx_cli0_f_vaddr)) {
            signal_cancel(q_tx_cli0_f_vaddr);
            microkit_dbg_puts("txvirt: signal_cancel(q_tx_cli0_f_vaddr)\n");
            //TODO:notify
        }
    }
}

void txvirt_notified(void) {
    microkit_dbg_puts("txvirt: notified\n");
    txvirt_return();
    txvirt_provide();
}