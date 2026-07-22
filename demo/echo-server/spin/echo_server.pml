// Copyright 2025, UNSW
// SPDX-License-Identifier: BSD-2-Clause

// Merged Spin model of the echo-server's networking signalling protocol
// (queue head/tail/notify bookkeeping between CLIENT, COPY, VIRT_RX,
// VIRT_TX, the ETH driver, and the DEV device). Replaces the 5 separate
// per-focus models this repo used to carry (driver/RxTx.pml,
// client/RxTx.pml, copy/RxOnly.pml, virt_rx/RxOnly.pml,
// virt_tx/TxOnly.pml): each of those reused the same proctype names but
// with a different body, because whichever components weren't that
// file's focus were modeled as a cheap `stored`-counter stand-in instead
// of their real logic, to keep the state space verifiable.
//
// Composition/abstraction-level selection mirrors Uppaal's
// `system P1, P2;` line, but via the C preprocessor (`spin -D...`), since
// Promela has no declarative composition construct:
//
//   spin -DMODEL_DRIVER   -a echo_server.pml   -- VIRT_RX/VIRT_TX abstracted, ETH+DEV real
//   spin -DMODEL_CLIENT   -a echo_server.pml   -- CLIENT real, COPY/VIRT_TX abstracted
//   spin -DMODEL_COPY     -a echo_server.pml   -- COPY real, CLIENT(RX-only)/VIRT_RX abstracted
//   spin -DMODEL_VIRT_RX  -a echo_server.pml   -- VIRT_RX real, COPY(restricted)/ETH abstracted
//   spin -DMODEL_VIRT_TX  -a echo_server.pml   -- VIRT_TX real, CLIENT(TX-only)/ETH abstracted
//   spin                  -a echo_server.pml   -- MODEL_FULL (default, no flag): all 6 real
//
// See README.md for depth limits and the per-flag conformance results
// against the 5 models this file replaces. MODEL_FULL is new coverage —
// no original file ever verified all 6 components together.

#if defined(MODEL_DRIVER) && (defined(MODEL_CLIENT) || defined(MODEL_COPY) || defined(MODEL_VIRT_RX) || defined(MODEL_VIRT_TX))
#error "at most one MODEL_* flag may be defined"
#endif
#if defined(MODEL_CLIENT) && (defined(MODEL_COPY) || defined(MODEL_VIRT_RX) || defined(MODEL_VIRT_TX))
#error "at most one MODEL_* flag may be defined"
#endif
#if defined(MODEL_COPY) && (defined(MODEL_VIRT_RX) || defined(MODEL_VIRT_TX))
#error "at most one MODEL_* flag may be defined"
#endif
#if defined(MODEL_VIRT_RX) && defined(MODEL_VIRT_TX)
#error "at most one MODEL_* flag may be defined"
#endif

#define QUEUE_CAPACITY 2
#define CLIENT_NUM 1

// VIRT_RX's and VIRT_TX's real/home bodies hardcode routing to client id 0
// (dead commented-out id-1 code in their originals never generalized this).
// Fail loudly rather than silently mis-route if this is ever bumped.
#if CLIENT_NUM != 1
#error "VIRT_RX/VIRT_TX routing is not generalized past CLIENT_NUM=1"
#endif

typedef queue {
    chan notification = [1] of {bit};
    bit flag;
    unsigned head : 2;
    unsigned tail : 2;
}

#define LEN(q)          (q.tail - q.head)
#define EMPTY(q)        (q.tail - q.head == 0)
#define FULL(q)         (q.tail - q.head == QUEUE_CAPACITY)

#define TRANSFER(from, to) { \
    d_step { \
        from.head++; \
        to.tail++; \
    } \
}

#define REMOVE(from, stored) { \
    d_step { \
        from.head++; \
        stored++; \
    } \
}

#define INSERT(to, stored) { \
    d_step { \
        to.tail++; \
        stored--; \
    } \
}

#define CURR_EMPTY(l) (l == 0)

typedef dev_queue {
    unsigned head : 2;
    unsigned tail : 2;
    unsigned next : 2;
}

#define BUFS_PROCESSED(q) (q.next != q.head)
#define BUFS_AVAILABLE(q) (q.next != q.tail)
#define PROCESS_BUF(q) q.next++

// ============================================================================
// Channel declarations
// ============================================================================

#if !defined(MODEL_DRIVER) && !defined(MODEL_VIRT_RX) && !defined(MODEL_VIRT_TX)
queue CLT_RX_free[CLIENT_NUM];
queue CLT_RX_active[CLIENT_NUM];
#endif

#if !defined(MODEL_DRIVER) && !defined(MODEL_COPY) && !defined(MODEL_VIRT_RX)
queue CLT_TX_free[CLIENT_NUM];
queue CLT_TX_active[CLIENT_NUM];
#endif

#if !defined(MODEL_DRIVER) && !defined(MODEL_CLIENT) && !defined(MODEL_VIRT_TX)
queue CPY_RX_free[CLIENT_NUM];
queue CPY_RX_active[CLIENT_NUM];
#endif

#if !defined(MODEL_CLIENT) && !defined(MODEL_COPY) && !defined(MODEL_VIRT_TX)
queue ETH_RX_free;
queue ETH_RX_active;
#endif

#if !defined(MODEL_CLIENT) && !defined(MODEL_COPY) && !defined(MODEL_VIRT_RX)
queue ETH_TX_free;
queue ETH_TX_active;
#endif

#if !defined(MODEL_CLIENT) && !defined(MODEL_COPY) && !defined(MODEL_VIRT_RX) && !defined(MODEL_VIRT_TX)
chan IRQ_RX = [1] of {bit};
chan IRQ_TX = [1] of {bit};

dev_queue HW_RX;
dev_queue HW_TX;
#endif

// ============================================================================
// init
// ============================================================================

init priority 2 {
#if !defined(MODEL_DRIVER) && !defined(MODEL_VIRT_RX) && !defined(MODEL_VIRT_TX)
    CLT_RX_free[0].tail = 2;
    CLT_RX_active[0].flag = 1;
#endif

#if !defined(MODEL_DRIVER) && !defined(MODEL_COPY) && !defined(MODEL_VIRT_RX)
    // CLT_TX_free's expected starting state differs by which original this
    // reproduces: client/RxTx.pml (MODEL_CLIENT) only ever set `.tail = 2`;
    // virt_tx/TxOnly.pml (MODEL_VIRT_TX) only ever set `.flag = 1`. Neither
    // combination was verified with the other's real proctype present, so
    // MODEL_FULL sets both (the conservative union).
#if defined(MODEL_CLIENT)
    CLT_TX_free[0].tail = 2;
#elif defined(MODEL_VIRT_TX)
    CLT_TX_free[0].flag = 1;
#else
    CLT_TX_free[0].tail = 2;
    CLT_TX_free[0].flag = 1;
#endif
    CLT_TX_active[0].flag = 1;
#endif

#if !defined(MODEL_DRIVER) && !defined(MODEL_CLIENT) && !defined(MODEL_VIRT_TX)
    CPY_RX_active[0].flag = 1;
    CPY_RX_free[0].flag = 1;
#endif

#if !defined(MODEL_CLIENT) && !defined(MODEL_COPY) && !defined(MODEL_VIRT_TX)
    ETH_RX_free.flag = 1;
    ETH_RX_active.flag = 1;
#endif

#if !defined(MODEL_CLIENT) && !defined(MODEL_COPY) && !defined(MODEL_VIRT_RX)
    ETH_TX_free.flag = 1;
    ETH_TX_active.flag = 1;
#endif

#if !defined(MODEL_CLIENT) && !defined(MODEL_COPY) && !defined(MODEL_VIRT_RX) && !defined(MODEL_VIRT_TX)
    HW_RX.tail = 2;
    HW_TX.tail = 2;
#endif
}

// ============================================================================
// CLIENT
// ============================================================================

#if !defined(MODEL_DRIVER) && !defined(MODEL_VIRT_RX)
active [CLIENT_NUM] proctype CLIENT(byte id) priority 1 {
#if defined(MODEL_COPY)
    // RX-only, from copy/RxOnly.pml's CLIENT.
    bit notify_rx;
    do
    :: skip ->
        if
        :: CLT_RX_active[id].notification ? 1 ->
            work_clt: ;
            do
            :: !EMPTY(CLT_RX_active[id]) ->
                TRANSFER(CLT_RX_active[id], CLT_RX_free[id]);
                notify_rx = 1;
            :: else -> break;
            od
        fi;

        CLT_RX_active[id].flag = 1;

        if
        :: !EMPTY(CLT_RX_active[id]) ->
            CLT_RX_active[id].flag = 0;
            goto work_clt;
        :: else;
        fi

        if
        :: notify_rx && CLT_RX_free[id].flag && !(CLT_RX_free[id].notification ?? [1]) ->
            notify_rx = 0;
            CLT_RX_free[id].flag = 0;
            CLT_RX_free[id].notification ! 1;
        :: else;
        fi;
    od;
#elif defined(MODEL_VIRT_TX)
    // TX-only, from virt_tx/TxOnly.pml's CLIENT0.
    bit notify_tx = 0;
    do
    :: skip ->
        if
        :: !EMPTY(CLT_TX_free[id]) ->
            goto work_clt_start;

        :: CLT_TX_free[id].notification ? 1 ->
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
            :: !EMPTY(CLT_TX_free[id]) && to_send > 0 ->
                TRANSFER(CLT_TX_free[id], CLT_TX_active[id]);
                to_send--;
                notify_tx = 1;
            :: else -> break;
            od

            if
            :: EMPTY(CLT_TX_free[id]) && to_send > 0 ->
                CLT_TX_free[id].flag = 1;
            :: else ->
                CLT_TX_free[id].flag = 0;
            fi

            if
            :: !EMPTY(CLT_TX_free[id]) && to_send > 0 ->
                CLT_TX_free[id].flag = 0;
                goto work_clt;
            :: else;
            fi;
        fi;

        if
        :: notify_tx && CLT_TX_active[id].flag && !(CLT_TX_active[id].notification ?? [1]) ->
            notify_tx = 0;
            CLT_TX_active[id].flag = 0;
            CLT_TX_active[id].notification ! 1;
        :: else;
        fi;
    od;
#else
    // Full (MODEL_CLIENT / MODEL_FULL), from client/RxTx.pml's CLIENT.
    unsigned stored : 2;
    bit notify_rx;
    bit notify_tx;
    do
    :: skip ->
        if
        :: CLT_TX_free[id].notification ? 1 ->
            process_tx: ;

            do
            :: !CURR_EMPTY(stored) && !EMPTY(CLT_TX_free[id]) ->
                TRANSFER(CLT_TX_free[id], CLT_TX_active[id]);
                INSERT(CLT_RX_free[id], stored);
                notify_rx = 1;
                notify_tx = 1;
            :: else -> break;
            od

            if
            :: CURR_EMPTY(stored) || !EMPTY(CLT_TX_free[id]) ->
                CLT_TX_free[id].flag = 0;
            :: else ->
                CLT_TX_free[id].flag = 1;
            fi

            if
            :: !CURR_EMPTY(stored) && !EMPTY(CLT_TX_free[id]) ->
                CLT_TX_free[id].flag = 0;
                goto process_tx;
            :: else;
            fi

            goto process_rx;

        :: CLT_RX_active[id].notification ? 1 ->
            process_rx: ;

            do
            :: !EMPTY(CLT_RX_active[id]) ->
                if
                :: !EMPTY(CLT_TX_free[id]) ->
                    TRANSFER(CLT_TX_free[id], CLT_TX_active[id]);
                    TRANSFER(CLT_RX_active[id], CLT_RX_free[id]);
                    notify_rx = 1;
                    notify_tx = 1;
                :: else ->
                    CLT_TX_free[id].flag = 1;
                    REMOVE(CLT_RX_active[id], stored);
                fi
            :: else -> break;
            od

            CLT_RX_active[id].flag = 1;

            if
            :: !EMPTY(CLT_RX_active[id]) ->
                CLT_RX_active[id].flag = 0;
                goto process_rx;
            :: else;
            fi
        fi;

        if
        :: notify_rx && CLT_RX_free[id].flag && !(CLT_RX_free[id].notification ?? [1]) ->
            notify_rx = 0;
            CLT_RX_free[id].flag = 0;
            CLT_RX_free[id].notification ! 1;
        :: else;
        fi;

        if
        :: notify_tx && CLT_TX_active[id].flag && !(CLT_TX_active[id].notification ?? [1]) ->
            notify_tx = 0;
            CLT_TX_active[id].flag = 0;
            CLT_TX_active[id].notification ! 1;
        :: else;
        fi;
    od;
#endif
}
#endif

// ============================================================================
// COPY
// ============================================================================

#if !defined(MODEL_DRIVER) && !defined(MODEL_VIRT_TX)
active [CLIENT_NUM] proctype COPY(byte id) priority 1 {
#if defined(MODEL_CLIENT)
    // Abstracted toward VIRT_RX, from client/RxTx.pml's COPY.
    unsigned drv_active : 2 = 0;
    unsigned drv_free : 2 = 2;
    do
    :: drv_free > 0 ->
        drv_active++;
        drv_free--;
    :: drv_active && !EMPTY(CLT_RX_free[id]) ->
        goto work_copy;
    :: CLT_RX_free[id].notification ? 1 ->
        work_copy: ;
        bit notify_client = 0;
        do
        :: drv_active > 0 && !EMPTY(CLT_RX_free[id]) ->
            TRANSFER(CLT_RX_free[id], CLT_RX_active[id]);
            drv_active--;
            drv_free++;
            notify_client = 1;
        :: else -> break;
        od;

        if
        :: drv_active > 0 ->
            CLT_RX_free[id].flag = 1;
        :: else ->
            CLT_RX_free[id].flag = 0;
        fi;

        if
        :: notify_client && CLT_RX_active[id].flag && !(CLT_RX_active[id].notification ?? [1]) ->
            CLT_RX_active[id].flag = 0;
            CLT_RX_active[id].notification ! 1;
        :: else;
        fi;
    od;
#elif defined(MODEL_VIRT_RX)
    // Restricted (VIRT_RX-facing only), from virt_rx/RxOnly.pml's COPY0.
    do
    :: CPY_RX_active[id].notification ? 1 ->
        bit notify_rx = 0;
        work_copy: ;
        do
        :: !EMPTY(CPY_RX_active[id]) ->
            TRANSFER(CPY_RX_active[id], CPY_RX_free[id]);
            notify_rx = 1;
        :: else -> break;
        od;

        CPY_RX_active[id].flag = 1;

        if
        :: !EMPTY(CPY_RX_active[id]) ->
            CPY_RX_active[id].flag = 0;
            goto work_copy;
        :: else;
        fi

        if
        :: CPY_RX_free[id].flag && notify_rx && !(CPY_RX_free[id].notification ?? [1]) ->
            CPY_RX_free[id].flag = 0;
            CPY_RX_free[id].notification ! 1;
        :: else;
        fi;
    od;
#else
    // Full (MODEL_COPY / MODEL_FULL), from copy/RxOnly.pml's COPY.
    do
    :: CPY_RX_active[id].notification ? 1 -> goto work_copy_start;
    :: CLT_RX_free[id].notification ? 1 ->
        work_copy_start: ;
        bit enqueued = 0;
        work_copy: ;
        do
        :: !EMPTY(CPY_RX_active[id]) && !EMPTY(CLT_RX_free[id]) ->
            TRANSFER(CPY_RX_active[id], CPY_RX_free[id]);
            TRANSFER(CLT_RX_free[id], CLT_RX_active[id]);
            enqueued = 1;
        :: else -> break;
        od;

        CPY_RX_active[id].flag = 1;

        if
        :: !EMPTY(CPY_RX_active[id]) -> CLT_RX_free[id].flag = 1;
        :: else -> CLT_RX_free[id].flag = 0;
        fi;

        if
        :: !EMPTY(CPY_RX_active[id]) && !EMPTY(CLT_RX_free[id]) ->
            CPY_RX_active[id].flag = 0;
            CLT_RX_free[id].flag = 0;
            goto work_copy;
        :: else;
        fi

        if
        :: enqueued && CLT_RX_active[id].flag && !(CLT_RX_active[id].notification ?? [1]) ->
            CLT_RX_active[id].flag = 0;
            CLT_RX_active[id].notification ! 1;
        :: else;
        fi;

        if
        :: enqueued && CPY_RX_free[id].flag && !(CPY_RX_free[id].notification ?? [1]) ->
            CPY_RX_free[id].flag = 0;
            CPY_RX_free[id].notification ! 1;
        :: else;
        fi;
    od;
#endif
}
#endif

// ============================================================================
// VIRT_RX
// ============================================================================

#if !defined(MODEL_CLIENT) && !defined(MODEL_VIRT_TX)
active proctype VIRT_RX() priority 1 {
#if defined(MODEL_DRIVER)
    // Abstracted toward COPY, from driver/RxTx.pml's VIRT_RX (ETH-side real).
    unsigned stored : 2 = 0;
    do
    :: stored > 0 -> goto work_virt_rx;
    :: ETH_RX_active.notification ? 1 ->

        work_virt_rx: ;
        bit notify_eth = 0;
        do
        :: !EMPTY(ETH_RX_active) ->
            if
            :: skip ->
                TRANSFER(ETH_RX_active, ETH_RX_free);
                notify_eth = 1;
            :: skip ->
                REMOVE(ETH_RX_active, stored);
            fi
        :: else -> break;
        od

        ETH_RX_active.flag = 1;

        if
        :: !EMPTY(ETH_RX_active) ->
            ETH_RX_active.flag = 0;
            goto work_virt_rx;
        :: else;
        fi;

        do
        :: stored > 0 ->
            INSERT(ETH_RX_free, stored);
            notify_eth = 1;
        :: else -> break;
        od

        if
        :: notify_eth && ETH_RX_free.flag && !(ETH_RX_free.notification ?? [1]) ->
            ETH_RX_free.flag = 0;
            ETH_RX_free.notification ! 1;
        :: else;
        fi
    od;
#elif defined(MODEL_COPY)
    // Abstracted toward ETH, from copy/RxOnly.pml's VIRT_RX (COPY-side real).
    unsigned stored : 2 = 2;
    do
    :: stored > 0 -> goto work_RX_active;
    :: CPY_RX_free[0].notification ? 1 ->

        work_RX_active: ;
        bit notify_copy = 0;
        do
        :: stored > 0 ->
            INSERT(CPY_RX_active[0], stored);
            notify_copy = 1;
        :: else -> break;
        od

        if
        :: notify_copy && CPY_RX_active[0].flag && !(CPY_RX_active[0].notification ?? [1]) ->
            CPY_RX_active[0].flag = 0;
            CPY_RX_active[0].notification ! 1;
        :: else;
        fi

        work_RX_free: ;
        do
        :: !EMPTY(CPY_RX_free[0]) ->
            REMOVE(CPY_RX_free[0], stored);
        :: else -> break;
        od

        CPY_RX_free[0].flag = 1;

        if
        :: !EMPTY(CPY_RX_free[0]) ->
            CPY_RX_free[0].flag = 0;
            goto work_RX_free;
        :: else;
        fi
    od;
#else
    // Full (MODEL_VIRT_RX / MODEL_FULL), from virt_rx/RxOnly.pml's VIRT_RX.
    // The original's dead, commented-out id-1 path (CPY1_RX_*) is dropped;
    // see the CLIENT_NUM != 1 guard above.
    do
    :: ETH_RX_active.notification ? 1 -> goto work_virt_rx_start;
    :: CPY_RX_free[0].notification ? 1 ->

        work_virt_rx_start: ;
        bit notify_client[CLIENT_NUM] = {0};
        bit notify_eth = 0;

        work_virt_rx_active: ;
        do
        :: !EMPTY(ETH_RX_active) ->
            if
            :: skip ->
                TRANSFER(ETH_RX_active, CPY_RX_active[0]);
                notify_client[0] = 1;
            :: skip ->
                TRANSFER(ETH_RX_active, ETH_RX_free);
                notify_eth = 1;
            fi;
        :: else -> break;
        od

        ETH_RX_active.flag = 1;

        if
        :: !EMPTY(ETH_RX_active) ->
            ETH_RX_active.flag = 0;
            goto work_virt_rx_active;
        :: else;
        fi

        if
        :: notify_client[0] && CPY_RX_active[0].flag && !(CPY_RX_active[0].notification ?? [1]) ->
            CPY_RX_active[0].flag = 0;
            CPY_RX_active[0].notification ! 1;
        :: else;
        fi

        work_virt_rx_free_0: ;
        do
        :: !EMPTY(CPY_RX_free[0]) ->
            TRANSFER(CPY_RX_free[0], ETH_RX_free);
            notify_eth = 1;
        :: else -> break;
        od

        CPY_RX_free[0].flag = 1;

        if
        :: !EMPTY(CPY_RX_free[0]) ->
            CPY_RX_free[0].flag = 0;
            goto work_virt_rx_free_0;
        :: else;
        fi

        if
        :: notify_eth && ETH_RX_free.flag && !(ETH_RX_free.notification ?? [1]) ->
            ETH_RX_free.flag = 0;
            ETH_RX_free.notification ! 1;
        :: else;
        fi
    od;
#endif
}
#endif

// ============================================================================
// VIRT_TX
// ============================================================================

#if !defined(MODEL_COPY) && !defined(MODEL_VIRT_RX)
active proctype VIRT_TX() priority 1 {
#if defined(MODEL_DRIVER)
    // Abstracted toward CLIENT, from driver/RxTx.pml's VIRT_TX (ETH-side real).
    unsigned stored : 2 = 0;
    do
    :: stored > 0 -> goto work_virt_tx_start;
    :: ETH_TX_free.notification ? 1->
        work_virt_tx_start: ;
        bit notify_eth = 0;
        work_virt_tx: ;
        do
        :: !EMPTY(ETH_TX_free) ->
            REMOVE(ETH_TX_free, stored);
        :: else -> break;
        od;

        ETH_TX_free.flag = 1;

        if
        :: !EMPTY(ETH_TX_free) ->
            ETH_TX_free.flag = 0;
            goto work_virt_tx;
        :: else;
        fi;

        do
        :: stored > 0 ->
            INSERT(ETH_TX_active, stored);
            notify_eth = 1;
        :: else -> break;
        od;

        if
        :: notify_eth && ETH_TX_active.flag && !(ETH_TX_active.notification ?? [1]) ->
            ETH_TX_active.flag = 0;
            ETH_TX_active.notification ! 1;
        :: else;
        fi
    od;
#elif defined(MODEL_CLIENT)
    // Abstracted toward ETH, from client/RxTx.pml's VIRT_TX (client-side real).
    unsigned stored : 2 = 0;
    do
    :: stored > 0 -> goto work_TX_free;
    :: CLT_TX_active[0].notification ? 1 ->

    work_TX_free: ;
    bit notify_client = 0;
    do
    :: stored > 0 ->
        INSERT(CLT_TX_free[0], stored);
        notify_client = 1;
    :: else -> break;
    od;

    if
    :: notify_client && CLT_TX_free[0].flag && !(CLT_TX_free[0].notification ?? [1]) ->
        CLT_TX_free[0].flag = 0;
        CLT_TX_free[0].notification ! 1;
    :: else;
    fi

    work_TX_active: ;
    do
    :: !EMPTY(CLT_TX_active[0]) ->
        REMOVE(CLT_TX_active[0], stored);
    :: else -> break;
    od;

    CLT_TX_active[0].flag = 1;

    if
    :: !EMPTY(CLT_TX_active[0]) ->
        CLT_TX_active[0].flag = 0;
        goto work_TX_active;
    :: else;
    fi;
    od;
#else
    // Full (MODEL_VIRT_TX / MODEL_FULL), from virt_tx/TxOnly.pml's VIRT_TX.
    do
    :: ETH_TX_free.notification ? 1 -> goto work_virt_tx_start;
    :: CLT_TX_active[0].notification ? 1 ->

        work_virt_tx_start: ;
        bit notify_eth = 0;
        bit notify_client[CLIENT_NUM] = {0};

        work_virt_tx_free: ;
        do
        :: !EMPTY(ETH_TX_free) ->
            TRANSFER(ETH_TX_free, CLT_TX_free[0]);
            notify_client[0] = 1;
        :: else -> break;
        od

        ETH_TX_free.flag = 1;

        if
        :: !EMPTY(ETH_TX_free) ->
            ETH_TX_free.flag = 0;
            goto work_virt_tx_free;
        :: else;
        fi;

        if
        :: notify_client[0] && CLT_TX_free[0].flag && !(CLT_TX_free[0].notification ?? [1]) ->
            CLT_TX_free[0].flag = 0;
            CLT_TX_free[0].notification ! 1;
        :: else;
        fi

        work_virt_tx_active_0: ;
        do
        :: !EMPTY(CLT_TX_active[0]) ->
            TRANSFER(CLT_TX_active[0], ETH_TX_active);
            notify_eth = 1;
        :: else -> break;
        od;

        CLT_TX_active[0].flag = 1;

        if
        :: !EMPTY(CLT_TX_active[0]) ->
            CLT_TX_active[0].flag = 0;
            goto work_virt_tx_active_0;
        :: else;
        fi;

        if
        :: notify_eth && ETH_TX_active.flag && !(ETH_TX_active.notification ?? [1]) ->
            ETH_TX_active.flag = 0;
            ETH_TX_active.notification ! 1;
        :: else;
        fi
    od;
#endif
}
#endif

// ============================================================================
// ETH
// ============================================================================

#if !defined(MODEL_CLIENT) && !defined(MODEL_COPY)
active proctype ETH() priority 1 {
#if defined(MODEL_VIRT_RX)
    // Abstracted device (RX-only), from virt_rx/RxOnly.pml's ETH. dev_active
    // is `unsigned:2` here — deliberately narrower than the MODEL_VIRT_TX
    // variant's `unsigned:3` below; both preserved verbatim from their
    // originals, not reconciled (see PR description).
    unsigned dev_active : 2 = 0;
    unsigned dev_free : 2 = 2;
    do
    :: dev_free > 0 ->
        dev_active++;
        dev_free--;

    :: ETH_RX_free.notification ? 1 ->
        work_eth_rx: ;
        do
        :: !EMPTY(ETH_RX_free) ->
            REMOVE(ETH_RX_free, dev_free);
        :: else -> break
        od

        if
        :: dev_free + dev_active < QUEUE_CAPACITY ->
            ETH_RX_free.flag = 1;
        :: else ->
            ETH_RX_free.flag = 0;
        fi

        if
        :: !EMPTY(ETH_RX_free) ->
            ETH_RX_free.flag = 0;
            goto work_eth_rx;
        :: else;
        fi;

    :: dev_active > 0 ->
        bit notify_rx = 0;

        do
        :: dev_active > 0 ->
            INSERT(ETH_RX_active, dev_active);
            notify_rx = 1;
        :: else -> break;
        od

        if
        :: notify_rx && ETH_RX_active.flag && !(ETH_RX_active.notification ?? [1]) ->
            ETH_RX_active.flag = 0;
            ETH_RX_active.notification ! 1;
        :: else;
        fi

        goto work_eth_rx;
    od
#elif defined(MODEL_VIRT_TX)
    // Abstracted device (TX-only), from virt_tx/TxOnly.pml's ETH. See the
    // MODEL_VIRT_RX arm's note on the dev_active width mismatch.
    unsigned dev_active : 3 = 2;
    unsigned dev_free : 2 = 0;
    do
    :: dev_active > 0 ->
        dev_active--;
        dev_free++;
    :: ETH_TX_active.notification ? 1 ->
        work_eth_tx: ;
        do
        :: !EMPTY(ETH_TX_active)->
            REMOVE(ETH_TX_active, dev_active);
        :: else -> break
        od

        ETH_TX_active.flag = 1;

        if
        :: !EMPTY(ETH_TX_active) ->
            ETH_TX_active.flag = 0;
            goto work_eth_tx;
        :: else;
        fi;

    :: dev_free > 0 ->
        bit notify_tx = 0;

        do
        :: dev_free > 0 ->
            INSERT(ETH_TX_free, dev_free);
            notify_tx = 1;
        :: else -> break;
        od

        if
        :: notify_tx && ETH_TX_free.flag && !(ETH_TX_free.notification ?? [1])->
            ETH_TX_free.flag = 0;
            ETH_TX_free.notification ! 1;
        :: else;
        fi
    od
#else
    // Full (MODEL_DRIVER / MODEL_FULL), from driver/RxTx.pml's ETH (real, DEV-backed).
    do
    :: ETH_TX_active.notification ? 1 ->
        work_eth_tx: ;
        do
        :: !EMPTY(ETH_TX_active) ->
            TRANSFER(ETH_TX_active, HW_TX);
        :: else -> break
        od

        ETH_TX_active.flag = 1;

        if
        :: !EMPTY(ETH_TX_active) ->
            ETH_TX_active.flag = 0;
            goto work_eth_tx;
        :: else;
        fi;

    :: ETH_RX_free.notification ? 1 ->
        work_eth_rx: ;

        do
        :: !EMPTY(ETH_RX_free) ->
            TRANSFER(ETH_RX_free, HW_RX);
        :: else -> break
        od

        if
        :: !FULL(HW_RX) ->
            ETH_RX_free.flag = 1;
        :: else ->
            ETH_RX_free.flag = 0;
        fi

        if
        :: !EMPTY(ETH_RX_free) ->
            ETH_RX_free.flag = 0;
            goto work_eth_rx;
        :: else;
        fi;

    :: IRQ_TX ? 1 ->
        bit notify_tx = 0;
        do
        :: !EMPTY(HW_TX) && BUFS_PROCESSED(HW_TX) ->
            TRANSFER(HW_TX, ETH_TX_free);
            notify_tx = 1;
        :: else -> break;
        od

        if
        :: notify_tx && ETH_TX_free.flag && !(ETH_TX_free.notification ?? [1])->
            ETH_TX_free.flag = 0;
            ETH_TX_free.notification ! 1;
        :: else;
        fi

        goto work_eth_tx;

    :: IRQ_RX ? 1 ->
        bit notify_rx = 0;
        do
        :: !EMPTY(HW_RX) && BUFS_PROCESSED(HW_RX) ->
            TRANSFER(HW_RX, ETH_RX_active);
            notify_rx = 1;
        :: else -> break;
        od

        if
        :: notify_rx && ETH_RX_active.flag && !(ETH_RX_active.notification ?? [1]) ->
            ETH_RX_active.flag = 0;
            ETH_RX_active.notification ! 1;
        :: else;
        fi

        goto work_eth_rx;
    od
#endif
}
#endif

// ============================================================================
// DEV
// ============================================================================

#if !defined(MODEL_CLIENT) && !defined(MODEL_COPY) && !defined(MODEL_VIRT_RX) && !defined(MODEL_VIRT_TX)
active proctype DEV() priority 1 {
    do
    :: !EMPTY(HW_RX) && BUFS_AVAILABLE(HW_RX) ->
        PROCESS_BUF(HW_RX);

        if
        :: IRQ_RX ?? [1];
        :: else -> IRQ_RX ! 1;
        fi

    :: !EMPTY(HW_TX) && BUFS_AVAILABLE(HW_TX) ->
        PROCESS_BUF(HW_TX);

        if
        :: IRQ_TX ?? [1];
        :: else -> IRQ_TX ! 1;
        fi
    od
}
#endif
