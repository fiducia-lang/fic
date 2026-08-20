#include "client.h"

bool tx_notified, rx_notified;

void init_client(void) {
    for(int i = 0; i < QUEUE_CAPACITY; i++) {
        enqueue(q_txvirt_client_free, 0);
    }
}

void client_receive() {
    /*
    While the copy-active queue and the pbuf pool are non-empty, the client:
	1. Dequeues from copy-active
	2. Adds the data to the pbuf pool
	3. Enqueues to copy free (so here, the client assumes responsibility for the buffer). 
    4. If enqueued to copy-free, sets a `notify_rx` flag to notify the copy.
	4. Tries to transmit:
		1.  if the tx-client free queue is empty, the client drops the packet by freeing the relevant pbuf. 
            If the TxVirt has signalled the active queue, and there's a previously enqueued buffer in the queue, notify the TxVirt
		2.  else, the client dequeues from tx-client free, enqueues into client-tx active and set the `notify_tx` flag
*/
    // echo.c line 85 calls network/lib_sddf_lwip/lib_sddf_lwip.c/sddf_lwip_process_rx()
    bool notify_rx = false;
    bool notify_tx = false;
    bool reprocess = true;
    while (reprocess) {
    while(!is_empty(q_copy_client_active)) { 
        int buffer = dequeue(q_copy_client_active);
        microkit_dbg_puts("client: dequeue(q_copy_client_active)\n");
        enqueue(q_client_copy_free, buffer); // create_interface_buffer() -> interface_free_buffer()
        microkit_dbg_puts("client: enqueue(q_client_copy_free)\n");
        notify_rx = 1;

        
        /*
        //TODO: do we consider the client pbuf pool - how abstract should we be?

        At this point the client has accepted and stored the buffer, and repopulated the copy-free queue. It now tries to transmit the buffer.
        lines 378-380: Client tries to echo the data through lwip_state.netif.input. If it receives an error, it frees the pbuf
        lib_sddf_lwip.c/ethernet_init() (line 413) had set netif->linkoutput = lwip_eth_send;
        lwip_eth_send() lines 333-349 - tx-free -> tx-active
        line 333: if tx_free queue is empty, client drops the packet and returns an error (return sddf_err_to_lwip_err(lwip_state.handle_empty_tx_free(p));) 
        
        so the echo client doesn't store anything in the pbuf long term. Removing it from the model does not affect deadlock freedom
        */

        if(is_empty(q_txvirt_client_free)) { 
            if(signal_require(q_client_txvirt_active) && notify_tx) {
                tx_notified = true;
                signal_cancel(q_client_txvirt_active);
                microkit_dbg_puts("client: set tx_notified, signal_cancel(q_client_txvirt_active)\n");
            }
        }
        else {
            dequeue(q_txvirt_client_free);
            microkit_dbg_puts("client: dequeue(q_txvirt_client_free)\n");
            enqueue(q_client_txvirt_active, buffer);
            microkit_dbg_puts("client: enqueue(q_client_txvirt_active)\n");
            notify_tx = true;
        }
    }
    signal_request(q_copy_client_active);
    microkit_dbg_puts("client: signal_request(q_copy_client_active)\n");
    reprocess = false;

    if (!is_empty(q_copy_client_active)) {
            signal_cancel(q_copy_client_active);
            microkit_dbg_puts("client: signal_cancel(q_copy_client_active)\n");
            reprocess = true;
        }
    }

    //echo.c sddf_lwip_maybe_notify()
    if(notify_tx && signal_require(q_client_txvirt_active)) {
        tx_notified = true;
        notify_tx = false;
        signal_cancel(q_client_txvirt_active);
        microkit_dbg_puts("client: set tx_notified, signal_cancel(q_client_txvirt_active)\n");
    }
        
    if(notify_rx && signal_require(q_client_copy_free)) {
        rx_notified = true;
        notify_rx = false;
        signal_cancel(q_client_copy_free);
        microkit_dbg_puts("client: set rx_notified, signal_cancel(q_client_copy_free)\n");
    }
}