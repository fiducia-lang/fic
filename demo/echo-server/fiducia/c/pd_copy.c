#include "c/pd_copy.h"
#include "c/queue.h"

static bool cli_notified, rx_notified;
extern uintptr_t q_cli0_cpy0_f_vaddr;
extern uintptr_t q_cpy0_cli0_a_vaddr;
extern uintptr_t q_rx_cpy0_a_vaddr;
extern uintptr_t q_cpy0_rx_f_vaddr;

void init_copy(void) {

    if(!((struct Queue *)q_rx_cpy0_a_vaddr)->init_done) queue_init(q_rx_cpy0_a_vaddr);
    if(!((struct Queue *)q_cpy0_rx_f_vaddr)->init_done) queue_init(q_cpy0_rx_f_vaddr);
    if(!((struct Queue *)q_cli0_cpy0_f_vaddr)->init_done) queue_init(q_cli0_cpy0_f_vaddr);
    if(!((struct Queue *)q_cpy0_cli0_a_vaddr)->init_done) queue_init(q_cpy0_cli0_a_vaddr);


    signal_request(q_rx_cpy0_a_vaddr);
}

int copy_rx_return(void) {

    bool client_enqueued = false;
    bool virt_enqueued = false;
    bool reprocess = true;

    while (reprocess) {
        while (!is_empty(q_rx_cpy0_a_vaddr)) {
            if (!is_empty(q_cli0_cpy0_f_vaddr)) {
                int cli_buffer = dequeue(q_cli0_cpy0_f_vaddr);
                int rx_buffer = dequeue(q_rx_cpy0_a_vaddr);
                enqueue(q_cpy0_cli0_a_vaddr, cli_buffer);
                enqueue(q_cpy0_rx_f_vaddr, rx_buffer);

                client_enqueued = true;
            } else {
                int rx_buffer = dequeue(q_rx_cpy0_a_vaddr);
                enqueue(q_cpy0_rx_f_vaddr, rx_buffer);
            }
            virt_enqueued = true;
        }

        signal_request(q_rx_cpy0_a_vaddr);
        reprocess = false;

        if (!is_empty(q_rx_cpy0_a_vaddr)) {
            signal_cancel(q_rx_cpy0_a_vaddr);
            reprocess = true;
        }
    }

    if (client_enqueued && signal_require(q_cpy0_cli0_a_vaddr)) {
        signal_cancel(q_cpy0_cli0_a_vaddr);
        cli_notified = true;
    }

    if (virt_enqueued && signal_require(q_cpy0_rx_f_vaddr)) {
        signal_cancel(q_cpy0_rx_f_vaddr);
        rx_notified = true;
    }
    return rx_notified*10+cli_notified;
}