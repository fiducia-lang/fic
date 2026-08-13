// Copyright 2025, UNSW
// SPDX-License-Identifier: BSD-2-Clause

// One-client cut-down of echo_server_tx_multi.pml (CLIENT1 and its wiring
// removed, 2*QUEUE_CAPACITY -> QUEUE_CAPACITY for the shared driver-side
// pool). Not a new capability -- a same-ground-truth comparison artifact,
// kept only so the single-client NuSMV/TLA+ translations
// (../nusmv/echo_server_tx.smv, ../tla/echo_server_tx.tla) have something
// to compare their state counts against that shares the *same* design
// (this file's own CLIENT0/VIRT_TX/ETH), not just the older, independently-
// written ../spin/echo_server.pml MODEL_VIRT_TX. See README.md's
// cross-tool comparison table.

#define QUEUE_CAPACITY 2

typedef queue {
    chan notification = [1] of {bit};
    bit flag;
    byte head;
    byte tail;
}

#define LEN(q, cap)     ((q.tail - q.head + 2*(cap)) % (2*(cap)))
#define EMPTY(q, cap)   (LEN(q, cap) == 0)
#define FULL(q, cap)    (LEN(q, cap) == (cap))

#define TRANSFER(from, fcap, to, tcap) { \
    d_step { \
        from.head = (from.head + 1) % (2*(fcap)); \
        to.tail = (to.tail + 1) % (2*(tcap)); \
    } \
}
#define REMOVE(q, cap, counter) { \
    d_step { \
        q.head = (q.head + 1) % (2*(cap)); \
        counter++; \
    } \
}
#define INSERT(q, cap, counter) { \
    d_step { \
        q.tail = (q.tail + 1) % (2*(cap)); \
        counter--; \
    } \
}

queue CLT_TX_free0, CLT_TX_active0;
queue ETH_TX_free, ETH_TX_active;

init priority 2 {
    ETH_TX_free.flag = 1;
    ETH_TX_active.flag = 1;
    CLT_TX_free0.flag = 1;
    CLT_TX_active0.flag = 1;
}

active proctype CLIENT0() priority 1 {
    bit notify_tx = 0;
    do
    :: skip ->
        if
        :: !EMPTY(CLT_TX_free0, QUEUE_CAPACITY) ->
            goto work_clt_start;

        :: CLT_TX_free0.notification ? 1 ->
            work_clt_start: ;

            unsigned to_send : 2 = 1;
            do
            :: to_send < QUEUE_CAPACITY ->
                to_send++;
            :: skip ->
                break;
            od;

            work_clt: ;

            do
            :: !EMPTY(CLT_TX_free0, QUEUE_CAPACITY) && to_send > 0 ->
                TRANSFER(CLT_TX_free0, QUEUE_CAPACITY, CLT_TX_active0, QUEUE_CAPACITY);
                to_send--;
                notify_tx = 1;
            :: else -> break;
            od

            if
            :: EMPTY(CLT_TX_free0, QUEUE_CAPACITY) && to_send > 0 ->
                CLT_TX_free0.flag = 1;
            :: else ->
                CLT_TX_free0.flag = 0;
            fi

            if
            :: !EMPTY(CLT_TX_free0, QUEUE_CAPACITY) && to_send > 0 ->
                CLT_TX_free0.flag = 0;
                goto work_clt;
            :: else;
            fi;
        fi;

        if
        :: notify_tx && CLT_TX_active0.flag && !(CLT_TX_active0.notification ?? [1]) ->
            notify_tx = 0;
            CLT_TX_active0.flag = 0;
            CLT_TX_active0.notification ! 1;
        :: else;
        fi;
    od;
}

active proctype ETH() priority 1 {
    byte dev_active = QUEUE_CAPACITY;
    byte dev_free = 0;
    do
    :: dev_active > 0 ->
        dev_active--;
        dev_free++;
    :: ETH_TX_active.notification ? 1 ->
        work_eth_tx: ;
        do
        :: !EMPTY(ETH_TX_active, QUEUE_CAPACITY) ->
            REMOVE(ETH_TX_active, QUEUE_CAPACITY, dev_active);
        :: else -> break
        od

        ETH_TX_active.flag = 1;

        if
        :: !EMPTY(ETH_TX_active, QUEUE_CAPACITY) ->
            ETH_TX_active.flag = 0;
            goto work_eth_tx;
        :: else;
        fi;

    :: dev_free > 0 ->
        bit notify_tx = 0;
        do
        :: dev_free > 0 ->
            INSERT(ETH_TX_free, QUEUE_CAPACITY, dev_free);
            notify_tx = 1;
        :: else -> break;
        od

        if
        :: notify_tx && ETH_TX_free.flag && !(ETH_TX_free.notification ?? [1]) ->
            ETH_TX_free.flag = 0;
            ETH_TX_free.notification ! 1;
        :: else;
        fi
    od
}

active proctype VIRT_TX() priority 1 {
    bool enqueued = false;
    bool notify_client0 = false;

Tx_provide0:
    do
    :: !EMPTY(CLT_TX_active0, QUEUE_CAPACITY) ->
        TRANSFER(CLT_TX_active0, QUEUE_CAPACITY, ETH_TX_active, QUEUE_CAPACITY);
        enqueued = true;
    :: else -> break;
    od;

    CLT_TX_active0.flag = 1;

    if
    :: !EMPTY(CLT_TX_active0, QUEUE_CAPACITY) ->
        CLT_TX_active0.flag = 0;
        goto Tx_provide0;
    :: else -> skip;
    fi;

Maybe_notify_drv:
    if
    :: enqueued && ETH_TX_active.flag && !(ETH_TX_active.notification ?? [1]) ->
        ETH_TX_active.flag = 0;
        ETH_TX_active.notification ! 1;
    :: else -> skip;
    fi;

Notified:
    if
    :: ETH_TX_free.notification ? 1 -> skip;
    :: CLT_TX_active0.notification ? 1 -> skip;
    fi;

    notify_client0 = false;

Tx_return:
    do
    :: !EMPTY(ETH_TX_free, QUEUE_CAPACITY) ->
        TRANSFER(ETH_TX_free, QUEUE_CAPACITY, CLT_TX_free0, QUEUE_CAPACITY);
        notify_client0 = true;
    :: else -> break;
    od;

    ETH_TX_free.flag = 1;

    if
    :: !EMPTY(ETH_TX_free, QUEUE_CAPACITY) ->
        ETH_TX_free.flag = 0;
        goto Tx_return;
    :: else -> skip;
    fi;

Maybe_notify_clients:
    if
    :: notify_client0 && CLT_TX_free0.flag && !(CLT_TX_free0.notification ?? [1]) ->
        notify_client0 = false;
        CLT_TX_free0.flag = 0;
        CLT_TX_free0.notification ! 1;
    :: else -> skip;
    fi;

    enqueued = false;
    goto Tx_provide0;
}
