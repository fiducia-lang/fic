#pragma once

//This should be provided as Fiducia Library

#ifndef CHANNEL_H
#define CHANNEL_H

#include <stdint.h>

//#define BUFFER_SIZE (2 * 1024)
#define OFFSET 32 //size of 2 * uint_16_t

#define MAX_INDEX 1024 //need to compute based on buffer size and slot size
/* Make the minimum frame buffer 2k. This is a bit of a waste of memory, but ensure alignment */
#define SLOT_SIZE (2 * 1024)

struct message{
    uint16_t length;
    void* data;
}

struct slot {
    uint16_t flags;
    struct message msg;
    // Alternatively: uint8 pkt[PACKET_BUFFER_SIZE - DATAOFFSET];//__attribute__((aligned(64)));
};

void set_buffer(uintptr_t vaddr);
bool has_msg();
void send(void *packet);
void write_next();
void receive(void *packet);
void read_next();
void get_message(struct message *msg, void * data, uint16_t length);
void advance_buffer_index(unsigned *index, unsigned max_count);

#endif // CHANNEL_H



