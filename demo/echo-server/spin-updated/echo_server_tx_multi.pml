// Copyright 2026, Fiducia/ANU
// SPDX-License-Identifier: BSD-2-Clause

// Two-client tx path (CLIENT0 + CLIENT1 + VIRT_TX + an abstracted ETH
// device), standalone from ../spin/echo_server.pml -- every MODEL_* config
// there hardcodes one client (../spin/README.md's history: CLIENT_NUM-style
// parameterization was tried and reverted because VIRT_TX/VIRT_RX never
// actually routed per-client). This file builds that routing for real,
// following Uppaal's Tx_virt template (../uppaal/echo_server.xml):
// deterministic per-client sweep for provide (client -> driver, Tx_provide0
// then Tx_provide1), nondeterministic capacity-guarded pick for return
// (driver -> client) -- safe since clients are symmetric, see
// ../code_comprehension/echo_server_audit.md.
//
// Deliberately not N-parametric: `active [N] proctype CLIENT(byte id)` via
// `run` hit a 100M+-state explosion with no convergence, traced to the
// process-declaration mechanism itself, not the routing logic -- plain
// `active proctype CLIENT()` per client converges fine. To extend past two
// clients, duplicate the CLIENT2/Tx_provide2 pattern rather than
// reintroduce a loop.
//
// CLIENT0/CLIENT1 bodies are copied verbatim from MODEL_VIRT_TX's CLIENT in
// ../spin/echo_server.pml (already has the correct arm/disarm/recheck
// idiom). Kept as a separate file rather than a new MODEL_* branch there,
// to protect that file's verified state-count match against the original
// virt_tx/TxOnly.pml -- this file's extra capacity parameter would alter
// that generated pan.c.

#define QUEUE_CAPACITY 2

// Plain byte head/tail (not tightly-sized bitfields like ../spin/echo_server.pml)
// since this file makes no state-vector-width conformance claim -- every
// EMPTY/FULL/TRANSFER below does explicit modulo arithmetic (mirroring
// Uppaal's size()/dequeue()/enqueue()), so correctness doesn't depend on
// head/tail happening to wrap at a power-of-two boundary.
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

// ============================================================================
// Channel declarations
// ============================================================================

// Per-client pools.
queue CLT_TX_free0, CLT_TX_active0;
queue CLT_TX_free1, CLT_TX_active1;

// Shared driver-side pools -- one pair total, capacity 2*QUEUE_CAPACITY,
// matching Tx_virt's active[drv_tx].capacity = N*CAP / free[drv_tx].capacity
// = N*CAP in the Uppaal model (tx_queue_drv's real capacity is the sum of
// every client's tx_buffers).
queue ETH_TX_free, ETH_TX_active;

// ============================================================================
// init
// ============================================================================

// Seeds every queue's `flag` armed (matches ../spin/echo_server.pml's MODEL_VIRT_TX
// init branch) -- Promela's implicit zero-init would otherwise leave every
// queue *disarmed*, silently swallowing the very first legitimate
// buffer-return/submission instead of notifying it.
init priority 2 {
    ETH_TX_free.flag = 1;
    ETH_TX_active.flag = 1;
    CLT_TX_free0.flag = 1;
    CLT_TX_active0.flag = 1;
    CLT_TX_free1.flag = 1;
    CLT_TX_active1.flag = 1;
}

// ============================================================================
// CLIENT0 / CLIENT1
// ============================================================================

// TX-only, copied verbatim from ../spin/echo_server.pml's MODEL_VIRT_TX CLIENT
// (itself from the public au-ts/sddf CLIENT0, TxOnly-SetLoop.pml), against
// this client's own queue pair. No behavioural change -- this body was
// already correct.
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

active proctype CLIENT1() priority 1 {
    bit notify_tx = 0;
    do
    :: skip ->
        if
        :: !EMPTY(CLT_TX_free1, QUEUE_CAPACITY) ->
            goto work_clt_start;

        :: CLT_TX_free1.notification ? 1 ->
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
            :: !EMPTY(CLT_TX_free1, QUEUE_CAPACITY) && to_send > 0 ->
                TRANSFER(CLT_TX_free1, QUEUE_CAPACITY, CLT_TX_active1, QUEUE_CAPACITY);
                to_send--;
                notify_tx = 1;
            :: else -> break;
            od

            if
            :: EMPTY(CLT_TX_free1, QUEUE_CAPACITY) && to_send > 0 ->
                CLT_TX_free1.flag = 1;
            :: else ->
                CLT_TX_free1.flag = 0;
            fi

            if
            :: !EMPTY(CLT_TX_free1, QUEUE_CAPACITY) && to_send > 0 ->
                CLT_TX_free1.flag = 0;
                goto work_clt;
            :: else;
            fi;
        fi;

        if
        :: notify_tx && CLT_TX_active1.flag && !(CLT_TX_active1.notification ?? [1]) ->
            notify_tx = 0;
            CLT_TX_active1.flag = 0;
            CLT_TX_active1.notification ! 1;
        :: else;
        fi;
    od;
}

// ============================================================================
// ETH (abstracted device, TX-only)
// ============================================================================

// Adapted from ../spin/echo_server.pml's MODEL_VIRT_TX ETH body. Total in-flight
// buffers scale with client count (dev_active seeded at
// 2*QUEUE_CAPACITY, matching Tx_virt's active[drv_tx].capacity = N*CAP) --
// everything else unchanged.
active proctype ETH() priority 1 {
    byte dev_active = 2 * QUEUE_CAPACITY;
    byte dev_free = 0;
    do
    :: dev_active > 0 ->
        dev_active--;
        dev_free++;
    :: ETH_TX_active.notification ? 1 ->
        work_eth_tx: ;
        do
        :: !EMPTY(ETH_TX_active, 2*QUEUE_CAPACITY) ->
            REMOVE(ETH_TX_active, 2*QUEUE_CAPACITY, dev_active);
        :: else -> break
        od

        ETH_TX_active.flag = 1;

        if
        :: !EMPTY(ETH_TX_active, 2*QUEUE_CAPACITY) ->
            ETH_TX_active.flag = 0;
            goto work_eth_tx;
        :: else;
        fi;

    :: dev_free > 0 ->
        bit notify_tx = 0;
        do
        :: dev_free > 0 ->
            INSERT(ETH_TX_free, 2*QUEUE_CAPACITY, dev_free);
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

// ============================================================================
// VIRT_TX
// ============================================================================

// Generalizes ../spin/echo_server.pml's MODEL_VIRT_TX VIRT_TX body to two clients,
// following the Uppaal model's Tx_virt template: Tx_provide0/1 ->
// Maybe_notify_drv -> Notified -> Tx_return -> Maybe_notify_clients -> (back
// to Tx_provide0). Provide direction drains client0 then client1
// deterministically (matches real tx_provide()'s `for` loop and Tx_virt's
// cid loop, written out for 2 clients instead of looped); return direction
// nondeterministically picks whichever client has spare capacity (matches
// Tx_virt's `select c : int[0,N-1]` self-loop and its identical capacity
// guard) and notifies every client it actually touched.
active proctype VIRT_TX() priority 1 {
    bool enqueued = false;
    bool notify_client0 = false;
    bool notify_client1 = false;

Tx_provide0:
    do
    :: !EMPTY(CLT_TX_active0, QUEUE_CAPACITY) ->
        TRANSFER(CLT_TX_active0, QUEUE_CAPACITY, ETH_TX_active, 2*QUEUE_CAPACITY);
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

Tx_provide1:
    do
    :: !EMPTY(CLT_TX_active1, QUEUE_CAPACITY) ->
        TRANSFER(CLT_TX_active1, QUEUE_CAPACITY, ETH_TX_active, 2*QUEUE_CAPACITY);
        enqueued = true;
    :: else -> break;
    od;

    CLT_TX_active1.flag = 1;

    if
    :: !EMPTY(CLT_TX_active1, QUEUE_CAPACITY) ->
        CLT_TX_active1.flag = 0;
        goto Tx_provide1;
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
    :: CLT_TX_active1.notification ? 1 -> skip;
    fi;

    notify_client0 = false;
    notify_client1 = false;

Tx_return:
    do
    :: !EMPTY(ETH_TX_free, 2*QUEUE_CAPACITY) ->
        if
        :: LEN(CLT_TX_active0, QUEUE_CAPACITY) + LEN(CLT_TX_free0, QUEUE_CAPACITY) < QUEUE_CAPACITY ->
            TRANSFER(ETH_TX_free, 2*QUEUE_CAPACITY, CLT_TX_free0, QUEUE_CAPACITY);
            notify_client0 = true;
        :: LEN(CLT_TX_active1, QUEUE_CAPACITY) + LEN(CLT_TX_free1, QUEUE_CAPACITY) < QUEUE_CAPACITY ->
            TRANSFER(ETH_TX_free, 2*QUEUE_CAPACITY, CLT_TX_free1, QUEUE_CAPACITY);
            notify_client1 = true;
        fi;
    :: else -> break;
    od;

    ETH_TX_free.flag = 1;

    if
    :: !EMPTY(ETH_TX_free, 2*QUEUE_CAPACITY) ->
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

    if
    :: notify_client1 && CLT_TX_free1.flag && !(CLT_TX_free1.notification ?? [1]) ->
        notify_client1 = false;
        CLT_TX_free1.flag = 0;
        CLT_TX_free1.notification ! 1;
    :: else -> skip;
    fi;

    enqueued = false;
    goto Tx_provide0;
}
