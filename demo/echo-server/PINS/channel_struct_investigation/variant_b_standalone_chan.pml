// Copyright 2026, Fiducia/ANU
// SPDX-License-Identifier: BSD-2-Clause

// VARIANT B: same as variant_a_struct_field.pml, except `notification` is
// a standalone global channel per queue instead of a `queue` struct field.
// Every other line is byte-for-byte identical -- diff the two files to
// confirm nothing else changed. See variant_a_struct_field.pml's header
// comment for the full context.

#define CAP 2

typedef queue {
    bit flag;
    byte head;
    byte tail;
}

#define LEN(q, cap)   ((q.tail - q.head + 2*(cap)) % (2*(cap)))
#define EMPTY(q, cap) (LEN(q, cap) == 0)

queue FREE, ACTIVE;
chan FREE_notification = [1] of {bit};
chan ACTIVE_notification = [1] of {bit};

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
        :: FREE_notification ? 1 -> skip;
        fi;

        if
        :: notify && ACTIVE.flag && !(ACTIVE_notification ?? [1]) ->
            notify = 0;
            ACTIVE.flag = 0;
            ACTIVE_notification ! 1;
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
        :: ACTIVE_notification ? 1 -> skip;
        fi;

        if
        :: notify && FREE.flag && !(FREE_notification ?? [1]) ->
            notify = 0;
            FREE.flag = 0;
            FREE_notification ! 1;
        :: else -> skip;
        fi;
    od
}
