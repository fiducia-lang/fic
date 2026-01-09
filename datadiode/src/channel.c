#include "channel.h"
#include "util.h"
#include <microkit.h>

//TODO: uintptr_t representation of the memory is not ideal. We need a fatpointer, with address boundaries.

// There should be a constructor of the channel buffer to initialize the buffer vaddr, SLOT size and MAX_INDEX(computed)

uintptr_t buffer_vaddr;
static unsigned read_index = 0; 
static unsigned write_index = 0;

// TODO: each protection domain has its own read and write pointer, we need to make this happen.

volatile struct slot* current_slot;
// TODO: This could be the place of data race, think about it later.

static void set_buffer(uintptr_t vaddr) {
    buffer_vaddr = vaddr;
}

static bool has_msg() {
    current_slot = (void *)(uintptr_t)(buffer_vaddr + (SLOT_SIZE * index));
    return !current_slot->msg.flags == 0;
}

static void send(void *packet)
{
    /* Try to copy packet to output buffer for forwarding */
    current_slot = (void *)(uintptr_t)(buffer_vaddr + (SLOT_SIZE * write_index));

    unsigned length = *((uint16_t *)packet) + OFFSET; //first two bytes indicate message length, we copy the length and the message data all together
    mycpy(current_slot->msg, packet);

    current_slot->flags = 1;
    advance_buffer_index(&write_index, MAX_INDEX);
}

static void write_next() {
    //current_slot = (void *)(uintptr_t)(buffer_vaddr + (SLOT_SIZE * index));
    current_slot->flags = 1;                                   
    advance_buffer_index(&write_index, MAX_INDEX); 
}

static void receive(void *packet){
    /* Try to copy packet to output buffer for forwarding */
    current_slot = (void *)(uintptr_t)(buffer_vaddr + (SLOT_SIZE * read_index));

    mycpy(packet, current_slot->msg, current_slot->msg.length + OFFSET);
}

static void read_next() {
    //current_slot = (void *)(uintptr_t)(buffer_vaddr + (SLOT_SIZE * index));
    current_slot->flags = 0;                                   /* Mark buffer as ready */
    advance_buffer_index(&read_index, MAX_INDEX); /* Advance to next buffer */ 
}

static void get_message(struct message *msg, void * data, uint16_t length) {
    length = msg->length;
    data = msg->data;
}

void advance_buffer_index(unsigned *index, unsigned max_count)
{
    (*index)++;
    if (*index >= max_count) {
        *index = 0;
    }
}