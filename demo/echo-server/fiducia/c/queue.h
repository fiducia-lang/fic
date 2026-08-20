#include <stdbool.h>
#define NUM_CLIENTS 1
#define QUEUE_CAPACITY 1

typedef struct {
    int head;
    int tail;
    bool signalled;
    int buffer[QUEUE_CAPACITY];
    bool active[QUEUE_CAPACITY];
} Queue;

Queue q_client_txvirt_active, q_txvirt_client_free, q_client_copy_free, q_copy_client_active,
q_txvirt_eth_active,  q_eth_txvirt_free, q_eth_rxvirt_active, q_rxvirt_eth_free,
q_rxvirt_copy_active, q_copy_rxvirt_free;

bool is_empty(Queue shared) {
    return !shared.active[shared.head];
}

bool is_full(Queue shared) {
    return shared.active[shared.tail];
}

void enqueue(Queue shared, int c) {
    int b = shared.active[shared.tail];
    if(b) return; //queue points to an active index, so queue is full, do nothing
    else {
    shared.buffer[shared.tail] = c;
    shared.active[shared.tail] = 1;
    shared.tail = (shared.tail+1)%QUEUE_CAPACITY;
    }
}

int dequeue(Queue shared) {
    int c = shared.buffer[shared.head];
    shared.active[shared.head] = 0;
    shared.head = (shared.head+1)%QUEUE_CAPACITY;
    return c;
}

void transfer(Queue from, Queue to) {
    int buf = from.buffer[from.head];
    dequeue(from);
    enqueue(to, buf);
}

// Indicate to producer of the queue that consumer requires signalling.
void signal_request(Queue shared) {
    shared.signalled = 1;
}

// Consumer of the queue requires signalling.
bool signal_require(Queue shared) {
    return shared.signalled;
}

// Indicate to producer of the queue that consumer has been signalled.
void signal_cancel(Queue shared) {
    shared.signalled = 0;
}
