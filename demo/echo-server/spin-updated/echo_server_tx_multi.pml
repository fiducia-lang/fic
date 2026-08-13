// Copyright 2025, UNSW
// SPDX-License-Identifier: BSD-2-Clause

// Two-client tx path (CLIENT0 + CLIENT1 + VIRT_TX + an abstracted ETH
// device), standalone from ../spin/echo_server.pml. Every MODEL_* config in that
// file hardcodes exactly one client -- ../spin/README.md's own history
// section explains why: CLIENT_NUM-style parameterization was tried once
// and reverted, because the real per-client routing in VIRT_TX/VIRT_RX was
// never built, so the parameter existed but did nothing.
//
// This file builds that routing for real, for two clients, following the
// Uppaal model's Tx_virt template (see ../uppaal/echo_server.xml): a
// deterministic per-client sweep for the provide direction (CLIENT ->
// driver, matches real tx_provide()'s `for` loop, written out as
// Tx_provide0 then Tx_provide1) and a nondeterministic capacity-guarded
// pick for the return direction (driver -> CLIENT, matches real
// tx_return()'s extract_offset()-recovered client id -- our content-free
// queues instead pick whichever client has spare capacity, which cannot
// affect deadlock-freedom since clients are symmetric; see
// ../code_comprehension/echo_server_audit.md).
//
// Deliberately not N-parametric (no arrays, no #define N, no `run`-spawned
// or array-indexed CLIENT instances): an earlier attempt at that hit a
// state-space explosion (100M+ states, no convergence, vs. the equivalent
// single-client model's already-verified 9.3M) that traced back to exactly
// how the client process is declared/started, not to the routing logic
// itself -- confirmed by bisection that `active proctype CLIENT()`
// (auto-started, no parameter, one named proctype per client) converges
// cleanly to a state count in the same ballpark as the original single-
// client model, while `proctype CLIENT(byte id)` spawned via `run` from
// `init` (needed to give each array-indexed instance a distinct id, since
// Promela's `active [N] proctype P(byte id)` does NOT pass 0..N-1 to each
// instance -- confirmed directly, every auto-started instance gets the
// same default argument) does not, for reasons not fully root-caused.
// Two clients is enough to reason about cross-client races (any bug a 3rd
// symmetric client would expose, a 2nd already exposes) -- extending to a
// 3rd would mean literally duplicating the CLIENT2/Tx_provide2/notify-check
// pattern below, the same way CLIENT1 was added, not re-introducing a loop.
//
// CLIENT0/CLIENT1's bodies are copied verbatim from ../spin/echo_server.pml's
// MODEL_VIRT_TX CLIENT (just against each client's own queue pair) -- it
// already has the arm/disarm/recheck race-avoidance idiom (from the public
// au-ts/sddf CLIENT0), so there was nothing to fix there.
//
// Kept deliberately separate from ../spin/echo_server.pml rather than added as a
// new MODEL_* branch there: that file's MODEL_VIRT_TX has a documented,
// verified bit-for-bit state-count match against the original
// virt_tx/TxOnly.pml (README.md Table 1), and this file's queues/macros
// take an extra capacity argument to support the shared driver-side pool's
// larger capacity, which is exactly the kind of change the README's own
// history section found alters the generated pan.c elsewhere in that
// file. This file makes no such conformance claim -- new coverage, same
// framing as ../spin/echo_server.pml's own MODEL_FULL.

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
