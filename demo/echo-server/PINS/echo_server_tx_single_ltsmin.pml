// Copyright 2026, Fiducia/ANU
// SPDX-License-Identifier: BSD-2-Clause

// SpinS/LTSmin-compatible variant of ../spin-updated/echo_server_tx_single.pml.
// Three changes, all forced by real SpinS gaps -- see known_issues.md for
// the full writeup of each:
//
// 1. `unsigned to_send : 2` -> `byte to_send` (SpinS lacks bitfield
//    support; no wraparound was relied on, so behaviorally free).
// 2. Each queue's `chan notification` field moves out of the `queue`
//    typedef into a standalone global (`CLT_TX_free0_notification`, etc.)
//    -- SpinS crashes on a channel accessed as a struct field.
// 3. `priority`-based init ordering replaced with load-time scalar
//    initializers -- SpinS silently ignores `priority` (no warning),
//    which produced a false-positive deadlock report until fixed.
//
// A fancier rewrite (Uppaal-style synchronous relay process) was tried and
// abandoned -- it deadlocked, see ../spin-updated/myths_of_state_count.md.
//
// Verification: exact search, 0 errors, 76-byte vector, 140,599,130
// states, depth 26,115,463. SpinS itself separately reports 70,833,869
// states, 0 deadlocks, on the identical file -- different tools, different
// raw counts, same pass/fail verdict (see known_issues.md).

#define QUEUE_CAPACITY 2

typedef queue {
    byte head;
    byte tail;
}

// `flag` (armed/net_require_signal state): standalone global, load-time
// initializer, not a `priority`-ordered runtime `init` -- see change #3
// above and known_issues.md.
bit CLT_TX_free0_flag = 1;
bit CLT_TX_active0_flag = 1;
bit ETH_TX_free_flag = 1;
bit ETH_TX_active_flag = 1;

chan CLT_TX_free0_notification = [1] of {bit};
chan CLT_TX_active0_notification = [1] of {bit};
chan ETH_TX_free_notification = [1] of {bit};
chan ETH_TX_active_notification = [1] of {bit};

queue CLT_TX_free0, CLT_TX_active0;
queue ETH_TX_free, ETH_TX_active;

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

active proctype CLIENT0() {
    bit notify_tx = 0;
    do
    :: skip ->
        if
        :: !EMPTY(CLT_TX_free0, QUEUE_CAPACITY) ->
            goto work_clt_start;

        :: CLT_TX_free0_notification ? 1 ->
            work_clt_start: ;

            byte to_send = 1;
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
                CLT_TX_free0_flag = 1;
            :: else ->
                CLT_TX_free0_flag = 0;
            fi

            if
            :: !EMPTY(CLT_TX_free0, QUEUE_CAPACITY) && to_send > 0 ->
                CLT_TX_free0_flag = 0;
                goto work_clt;
            :: else;
            fi;
        fi;

        if
        :: notify_tx && CLT_TX_active0_flag && !(CLT_TX_active0_notification ?? [1]) ->
            notify_tx = 0;
            CLT_TX_active0_flag = 0;
            CLT_TX_active0_notification ! 1;
        :: else;
        fi;
    od;
}

active proctype ETH() {
    byte dev_active = QUEUE_CAPACITY;
    byte dev_free = 0;
    do
    :: dev_active > 0 ->
        dev_active--;
        dev_free++;
    :: ETH_TX_active_notification ? 1 ->
        work_eth_tx: ;
        do
        :: !EMPTY(ETH_TX_active, QUEUE_CAPACITY) ->
            REMOVE(ETH_TX_active, QUEUE_CAPACITY, dev_active);
        :: else -> break
        od

        ETH_TX_active_flag = 1;

        if
        :: !EMPTY(ETH_TX_active, QUEUE_CAPACITY) ->
            ETH_TX_active_flag = 0;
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
        :: notify_tx && ETH_TX_free_flag && !(ETH_TX_free_notification ?? [1]) ->
            ETH_TX_free_flag = 0;
            ETH_TX_free_notification ! 1;
        :: else;
        fi
    od
}

active proctype VIRT_TX() {
    bool enqueued = false;
    bool notify_client0 = false;

Tx_provide0:
    do
    :: !EMPTY(CLT_TX_active0, QUEUE_CAPACITY) ->
        TRANSFER(CLT_TX_active0, QUEUE_CAPACITY, ETH_TX_active, QUEUE_CAPACITY);
        enqueued = true;
    :: else -> break;
    od;

    CLT_TX_active0_flag = 1;

    if
    :: !EMPTY(CLT_TX_active0, QUEUE_CAPACITY) ->
        CLT_TX_active0_flag = 0;
        goto Tx_provide0;
    :: else -> skip;
    fi;

Maybe_notify_drv:
    if
    :: enqueued && ETH_TX_active_flag && !(ETH_TX_active_notification ?? [1]) ->
        ETH_TX_active_flag = 0;
        ETH_TX_active_notification ! 1;
    :: else -> skip;
    fi;

Notified:
    if
    :: ETH_TX_free_notification ? 1 -> skip;
    :: CLT_TX_active0_notification ? 1 -> skip;
    fi;

    notify_client0 = false;

Tx_return:
    do
    :: !EMPTY(ETH_TX_free, QUEUE_CAPACITY) ->
        TRANSFER(ETH_TX_free, QUEUE_CAPACITY, CLT_TX_free0, QUEUE_CAPACITY);
        notify_client0 = true;
    :: else -> break;
    od;

    ETH_TX_free_flag = 1;

    if
    :: !EMPTY(ETH_TX_free, QUEUE_CAPACITY) ->
        ETH_TX_free_flag = 0;
        goto Tx_return;
    :: else -> skip;
    fi;

Maybe_notify_clients:
    if
    :: notify_client0 && CLT_TX_free0_flag && !(CLT_TX_free0_notification ?? [1]) ->
        notify_client0 = false;
        CLT_TX_free0_flag = 0;
        CLT_TX_free0_notification ! 1;
    :: else -> skip;
    fi;

    enqueued = false;
    goto Tx_provide0;
}
