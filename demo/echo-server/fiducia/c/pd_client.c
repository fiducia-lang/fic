#include "c/pd_client.h"
#include <microkit.h>
#include "c/queue.h"
#include "c/util.h"

static bool tx_notified, rx_notified;
extern uintptr_t q_cli0_cpy0_f_vaddr;
extern uintptr_t q_cpy0_cli0_a_vaddr;
extern uintptr_t q_cli0_tx_a_vaddr;
extern uintptr_t q_tx_cli0_f_vaddr;

void init_client(void) {

    if(!((struct Queue *)q_cli0_cpy0_f_vaddr)->init_done) queue_init(q_cli0_cpy0_f_vaddr);
    if(!((struct Queue *)q_cpy0_cli0_a_vaddr)->init_done) queue_init(q_cpy0_cli0_a_vaddr);
    if(!((struct Queue *)q_cli0_tx_a_vaddr)->init_done) queue_init(q_cli0_tx_a_vaddr);
    if(!((struct Queue *)q_tx_cli0_f_vaddr)->init_done) queue_init(q_tx_cli0_f_vaddr);

    while(!is_full(q_cli0_cpy0_f_vaddr))
        enqueue(q_cli0_cpy0_f_vaddr, 0);

    while(!is_full(q_tx_cli0_f_vaddr)) 
        enqueue(q_tx_cli0_f_vaddr, 0);
        
    signal_request(q_tx_cli0_f_vaddr);

    signal_request(q_cpy0_cli0_a_vaddr);

    microkit_dbg_puts("cli: signal_request txvirt free and copy active queues\n");
}

bool client_receive() {
    // sDDF's sddf_lwip_process_rx (lib_sddf_lwip.c): return each copy-active
    // buffer to copy-free and echo it on tx; with tx-free empty it is dropped.
    bool notify_rx = false;
    bool notify_tx = false;
    bool reprocess = true;
    microkit_dbg_puts("client: client_receive\n");
    while (reprocess) {
    while(!is_empty(q_cpy0_cli0_a_vaddr)) { 
        int buffer = dequeue(q_cpy0_cli0_a_vaddr);
        microkit_dbg_puts("client: dequeue(q_copy_client_active)\n");
        enqueue(q_cli0_cpy0_f_vaddr, buffer);
        microkit_dbg_puts("client: enqueue(q_client_copy_free)\n");
        notify_rx = 1;

        // No pbuf pool: the echo client holds no buffer beyond this point.
        if(is_empty(q_tx_cli0_f_vaddr)) { 
            if(signal_require(q_cli0_tx_a_vaddr) && notify_tx) {
                tx_notified = true;
                notify_tx = false;
                signal_cancel(q_cli0_tx_a_vaddr);
                microkit_dbg_puts("client: set tx_notified, signal_cancel(q_client_txvirt_active)\n");
            }
        }
        else {
            dequeue(q_tx_cli0_f_vaddr);
            microkit_dbg_puts("client: dequeue(q_txvirt_client_free)\n");
            enqueue(q_cli0_tx_a_vaddr, buffer);
            microkit_dbg_puts("client: enqueue(q_client_txvirt_active)\n");
            notify_tx = true;
        }
    }
    signal_request(q_cpy0_cli0_a_vaddr);
    microkit_dbg_puts("client: signal_request(q_copy_client_active)\n");
    reprocess = false;

    if (!is_empty(q_cpy0_cli0_a_vaddr)) {
            signal_cancel(q_cpy0_cli0_a_vaddr);
            microkit_dbg_puts("client: signal_cancel(q_copy_client_active)\n");
            reprocess = true;
        }
    }

    // sDDF's sddf_lwip_maybe_notify.
    if(notify_tx && signal_require(q_cli0_tx_a_vaddr)) {
        tx_notified = true;
        notify_tx = false;
        signal_cancel(q_cli0_tx_a_vaddr);
        microkit_dbg_puts("client: set tx_notified, signal_cancel(q_client_txvirt_active)\n");
    }
        
    if(notify_rx && signal_require(q_cli0_cpy0_f_vaddr)) {
        rx_notified = true;
        notify_rx = false;
        signal_cancel(q_cli0_cpy0_f_vaddr);
        microkit_dbg_puts("client: set rx_notified, signal_cancel(q_client_copy_free)\n");
    }

    return tx_notified;
}