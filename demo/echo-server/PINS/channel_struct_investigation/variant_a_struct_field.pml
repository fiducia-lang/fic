// Copyright 2026, Fiducia/ANU
// SPDX-License-Identifier: BSD-2-Clause

// Minimal isolated repro: does putting `chan notification` INSIDE a
// `queue` typedef (vs as a standalone global) change reachable state
// count, holding everything else byte-for-byte identical?
//
// This is a deliberately small 2-process/2-queue slice of the real
// CLIENT0<->VIRT_TX interaction (../echo_server_tx_single_ltsmin.pml's
// cli2tx0/tx2cli0 pair), with ETH/the driver layer removed entirely --
// TX moves ACTIVE->FREE directly rather than routing through a separate
// device process, since that layer isn't needed to exercise the thing
// being isolated (struct-field channel access vs standalone channel).
//
// VARIANT A (this file): channel embedded in the queue struct, same as
// the original ../../spin-updated/echo_server_tx_single.pml design.
// VARIANT B (variant_b_standalone_chan.pml): channel hoisted out to a
// standalone global, same as ../echo_server_tx_single_ltsmin.pml's fix.
// Every other line is identical between the two files -- diff them to
// confirm.

#define CAP 2

typedef queue {
    chan notification = [1] of {bit};
    bit flag;
    byte head;
    byte tail;
}

#define LEN(q, cap)   ((q.tail - q.head + 2*(cap)) % (2*(cap)))
#define EMPTY(q, cap) (LEN(q, cap) == 0)

queue FREE, ACTIVE;

init {
    FREE.flag = 1;
    ACTIVE.flag = 1;
    FREE.tail = CAP;
}

active proctype CLIENT() {
    bit notify = 0;
    do
    :: skip ->
        if
        :: !EMPTY(FREE, CAP) ->
            d_step {
                FREE.head = (FREE.head + 1) % (2*CAP);
                ACTIVE.tail = (ACTIVE.tail + 1) % (2*CAP);
            }
            notify = 1;
        :: FREE.notification ? 1 -> skip;
        fi;

        if
        :: notify && ACTIVE.flag && !(ACTIVE.notification ?? [1]) ->
            notify = 0;
            ACTIVE.flag = 0;
            ACTIVE.notification ! 1;
        :: else -> skip;
        fi;
    od
}

active proctype TX() {
    bit notify = 0;
    do
    :: skip ->
        if
        :: !EMPTY(ACTIVE, CAP) ->
            d_step {
                ACTIVE.head = (ACTIVE.head + 1) % (2*CAP);
                FREE.tail = (FREE.tail + 1) % (2*CAP);
            }
            notify = 1;
        :: ACTIVE.notification ? 1 -> skip;
        fi;

        if
        :: notify && FREE.flag && !(FREE.notification ?? [1]) ->
            notify = 0;
            FREE.flag = 0;
            FREE.notification ! 1;
        :: else -> skip;
        fi;
    od
}
