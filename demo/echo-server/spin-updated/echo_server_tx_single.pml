// Copyright 2026, Fiducia/ANU
// SPDX-License-Identifier: BSD-2-Clause

// Single-client tx path, translated directly from ../uppaal/echo_server.xml
// at N=1, one proctype per Uppaal template with matching names: Client,
// Tx_virt, Driver, Device. Driver and Device are translated in FULL,
// including every rx-side location/transition/variable (Rx_provide,
// Reprocess_rx_provide, Hw_rx_done, booted, in_irq, enqueued_rx, rx_provide_one()-
// /rx_return()-equivalents) even though nothing in this file ever produces
// real rx traffic (Copy/Rx_virt aren't modelled here, same as Uppaal's own
// tx-path system composition, which excludes Rx_virt but still instantiates
// the whole Driver/Device templates unchanged) -- this is a structural
// no-op, not dead weight to trim: Driver's boot sequence genuinely detours
// through Rx_provide/Reprocess_rx_provide before ever reaching Tx_provide
// (matches Uppaal's Init->Rx_provide transition, unconditional), and every
// irq_drv completion genuinely checks both tx and rx rings (matches real
// hardware's shared-interrupt-line semantics -- see Driver's own tx_return()/
// rx_return() declaration comment in the Uppaal source). An earlier version
// of this file collapsed Driver+Device into one "ETH" process and dropped
// the rx-side entirely as a hand-simplified "tx-only slice" -- both were
// judged unfaithful shortcuts and reverted in favour of this literal,
// complete translation.
//
// Status: Spin verification of this design was abandoned (exact search on
// this file needed too much memory to run unmonitored -- see this
// directory's README.md) in favour of the NuSMV/TLA+ translations of the
// same Uppaal model (../nusmv/, ../tla/). `../PINS/echo_server_tx_single_ltsmin.pml`
// was NOT updated to match this file's Driver/Device design -- it still
// reflects the earlier merged-ETH version and is stale; do not treat it as
// a SpinS-compatible variant of this file.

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

// CLT_TX_*: Client's own free/active pair (Uppaal free[tx_cli]/active[tx_cli]).
// DRV_TX_*/DRV_RX_*: the driver-side shared pools (Uppaal free[drv_tx]/
// active[drv_tx]/free[drv_rx]/active[drv_rx] -- drv_tx's capacity is N*CAP,
// N=1 here so QUEUE_CAPACITY same as every other pair; drv_rx is never
// populated in this tx-only file, same as Uppaal's own tx-path composition).
// HW_TX/HW_TX_USED/HW_RX/HW_RX_USED: the modelled hardware TX/RX rings,
// submitted vs. completed (Uppaal hw_tx/hw_tx_used/hw_rx/hw_rx_used,
// capacity CAP always, not scaled by client count).
queue CLT_TX_free, CLT_TX_active;
queue DRV_TX_free, DRV_TX_active;
queue DRV_RX_free, DRV_RX_active;
queue HW_TX, HW_TX_USED;
queue HW_RX, HW_RX_USED;

// Device -> Driver completion IRQ (Uppaal's ch_notify[irq_drv], shared by
// both tx and rx completions -- see Device below). No flag/arming here to
// match: real hardware interrupts fire freely on every completion, not
// gated by software arming like every other notify in this file -- see
// Uppaal Device's own declaration comment.
chan IRQ_DRV = [1] of {bit};

init priority 2 {
    CLT_TX_free.flag = 1;
    CLT_TX_active.flag = 1;
    DRV_TX_free.flag = 1;
    DRV_TX_active.flag = 1;
    DRV_RX_free.flag = 1;
    DRV_RX_active.flag = 1;
}

active proctype Client() priority 1 {
    bit notify_tx = 0;

    // Mirrors Uppaal's init_client() -> initQ(free[tx_cli]): the one
    // genesis seed for the whole tx path's buffer supply. Everything else
    // (DRV_TX_*/HW_TX/HW_TX_USED) legitimately starts empty and stays idle
    // until this lands -- no ordering/priority needed against the other
    // proctypes, since none of their guards can fire on an all-empty system
    // anyway.
    CLT_TX_free.tail = QUEUE_CAPACITY;

    do
    :: skip ->
        if
        :: !EMPTY(CLT_TX_free, QUEUE_CAPACITY) ->
            goto work_clt_start;

        :: CLT_TX_free.notification ? 1 ->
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
            :: !EMPTY(CLT_TX_free, QUEUE_CAPACITY) && to_send > 0 ->
                TRANSFER(CLT_TX_free, QUEUE_CAPACITY, CLT_TX_active, QUEUE_CAPACITY);
                to_send--;
                notify_tx = 1;
            :: else -> break;
            od

            if
            :: EMPTY(CLT_TX_free, QUEUE_CAPACITY) && to_send > 0 ->
                CLT_TX_free.flag = 1;
            :: else ->
                CLT_TX_free.flag = 0;
            fi

            if
            :: !EMPTY(CLT_TX_free, QUEUE_CAPACITY) && to_send > 0 ->
                CLT_TX_free.flag = 0;
                goto work_clt;
            :: else;
            fi;
        fi;

        if
        :: notify_tx && CLT_TX_active.flag && !(CLT_TX_active.notification ?? [1]) ->
            notify_tx = 0;
            CLT_TX_active.flag = 0;
            CLT_TX_active.notification ! 1;
        :: else;
        fi;
    od;
}

// Tx_virt (Uppaal Tx_virt): unchanged by the Driver/Device split below --
// its own interface is still just DRV_TX_free/active, same as when a merged
// ETH process sat behind them.
active proctype Tx_virt() priority 1 {
    bool enqueued = false;
    bool notify_client = false;

Tx_provide0:
    do
    :: !EMPTY(CLT_TX_active, QUEUE_CAPACITY) ->
        TRANSFER(CLT_TX_active, QUEUE_CAPACITY, DRV_TX_active, QUEUE_CAPACITY);
        enqueued = true;
    :: else -> break;
    od;

    CLT_TX_active.flag = 1;

    if
    :: !EMPTY(CLT_TX_active, QUEUE_CAPACITY) ->
        CLT_TX_active.flag = 0;
        goto Tx_provide0;
    :: else -> skip;
    fi;

Maybe_notify_drv:
    if
    :: enqueued && DRV_TX_active.flag && !(DRV_TX_active.notification ?? [1]) ->
        DRV_TX_active.flag = 0;
        DRV_TX_active.notification ! 1;
    :: else -> skip;
    fi;

Notified:
    if
    :: DRV_TX_free.notification ? 1 -> skip;
    :: CLT_TX_active.notification ? 1 -> skip;
    fi;

    notify_client = false;

Tx_return:
    // Uppaal's id10 guard also requires the destination client's own pair
    // to have spare capacity (LEN(active)+LEN(free) < CAP) before
    // transferring -- provably always true here whenever DRV_TX_free is
    // nonempty (single client, CAP total buffers conserved: if one is in
    // DRV_TX_free, this pair can't already hold all CAP), but kept
    // explicit rather than dropped as "provably redundant", matching this
    // file's own literal-translation standard.
    do
    :: !EMPTY(DRV_TX_free, QUEUE_CAPACITY) &&
       (LEN(CLT_TX_active, QUEUE_CAPACITY) + LEN(CLT_TX_free, QUEUE_CAPACITY)) < QUEUE_CAPACITY ->
        TRANSFER(DRV_TX_free, QUEUE_CAPACITY, CLT_TX_free, QUEUE_CAPACITY);
        notify_client = true;
    :: else -> break;
    od;

    DRV_TX_free.flag = 1;

    if
    :: !EMPTY(DRV_TX_free, QUEUE_CAPACITY) ->
        DRV_TX_free.flag = 0;
        goto Tx_return;
    :: else -> skip;
    fi;

Maybe_notify_clients:
    if
    :: notify_client && CLT_TX_free.flag && !(CLT_TX_free.notification ?? [1]) ->
        notify_client = false;
        CLT_TX_free.flag = 0;
        CLT_TX_free.notification ! 1;
    :: else -> skip;
    fi;

    enqueued = false;
    goto Tx_provide0;
}

// Driver (Uppaal Driver): literal translation of every location and
// transition in the template, tx AND rx sides both included -- see this
// file's header for why the rx side is kept even though it's provably
// inert here (nothing produces DRV_RX_free/HW_RX content in this tx-only
// file, same as Uppaal's own tx-path system composition).
active proctype Driver() priority 1 {
    bool booted = false;
    bool in_irq = false;
    bool enqueued_tx;
    bool enqueued_rx;

    // init_driver(): no capacity fields to set in Promela (baked into the
    // TRANSFER/EMPTY/FULL macros' arguments instead) -- structurally just
    // the unconditional Init -> Rx_provide transition.

Rx_provide:
    do
    :: !EMPTY(DRV_RX_free, QUEUE_CAPACITY) && !FULL(HW_RX, QUEUE_CAPACITY) ->
        // rx_provide_one(): transfer(free[drv_rx], hw_rx)
        TRANSFER(DRV_RX_free, QUEUE_CAPACITY, HW_RX, QUEUE_CAPACITY);
    :: else -> break;
    od;

    DRV_RX_free.flag = 1;

Reprocess_rx_provide:
    if
    :: !EMPTY(DRV_RX_free, QUEUE_CAPACITY) && !FULL(HW_RX, QUEUE_CAPACITY) ->
        DRV_RX_free.flag = 0;
        goto Rx_provide;
    :: (EMPTY(DRV_RX_free, QUEUE_CAPACITY) || FULL(HW_RX, QUEUE_CAPACITY)) && booted ->
        goto Notified;
    :: (EMPTY(DRV_RX_free, QUEUE_CAPACITY) || FULL(HW_RX, QUEUE_CAPACITY)) && !booted ->
        booted = true;
        goto Tx_provide;
    fi;

Tx_provide:
    do
    :: !EMPTY(DRV_TX_active, QUEUE_CAPACITY) && !FULL(HW_TX, QUEUE_CAPACITY) ->
        // tx_provide_one(): transfer(active[drv_tx], hw_tx)
        TRANSFER(DRV_TX_active, QUEUE_CAPACITY, HW_TX, QUEUE_CAPACITY);
    :: else -> break;
    od;

    DRV_TX_active.flag = 1;

Reprocess_tx_provide:
    if
    :: !EMPTY(DRV_TX_active, QUEUE_CAPACITY) && !FULL(HW_TX, QUEUE_CAPACITY) ->
        DRV_TX_active.flag = 0;
        goto Tx_provide;
    :: (EMPTY(DRV_TX_active, QUEUE_CAPACITY) || FULL(HW_TX, QUEUE_CAPACITY)) && !in_irq ->
        goto Notified;
    :: (EMPTY(DRV_TX_active, QUEUE_CAPACITY) || FULL(HW_TX, QUEUE_CAPACITY)) && in_irq ->
        // rx_return(): drain HW_RX_USED into DRV_RX_active, bounded batch
        // (CAP iterations, matching the real per-call batch drain).
        enqueued_rx = false;
        byte j = 0;
        do
        :: j < QUEUE_CAPACITY ->
            if
            :: !EMPTY(HW_RX_USED, QUEUE_CAPACITY) ->
                TRANSFER(HW_RX_USED, QUEUE_CAPACITY, DRV_RX_active, QUEUE_CAPACITY);
                enqueued_rx = true;
            :: else -> skip;
            fi;
            j++;
        :: else -> break;
        od;
        goto Hw_rx_done;
    fi;

Notified:
    if
    :: DRV_TX_active.notification ? 1 -> goto Tx_provide;
    :: DRV_RX_free.notification ? 1 -> goto Rx_provide;
    :: IRQ_DRV ? 1 ->
        // tx_return(): drain HW_TX_USED into DRV_TX_free, bounded batch.
        enqueued_tx = false;
        in_irq = true;
        byte i = 0;
        do
        :: i < QUEUE_CAPACITY ->
            if
            :: !EMPTY(HW_TX_USED, QUEUE_CAPACITY) ->
                TRANSFER(HW_TX_USED, QUEUE_CAPACITY, DRV_TX_free, QUEUE_CAPACITY);
                enqueued_tx = true;
            :: else -> skip;
            fi;
            i++;
        :: else -> break;
        od;
        goto Hw_tx_done;
    fi;

Hw_tx_done:
    if
    :: enqueued_tx && DRV_TX_free.flag && !(DRV_TX_free.notification ?? [1]) ->
        DRV_TX_free.flag = 0;
        DRV_TX_free.notification ! 1;
    :: else -> skip;
    fi;
    goto Tx_provide;

Hw_rx_done:
    if
    :: enqueued_rx && DRV_RX_active.flag && !(DRV_RX_active.notification ?? [1]) ->
        DRV_RX_active.flag = 0;
        DRV_RX_active.notification ! 1;
    :: else -> skip;
    fi;
    in_irq = false;
    goto Notified;
}

// Device (Uppaal Device): the modelled hardware itself -- tx AND rx sides
// both included (see Driver's own header note above for why). Both
// self-loops nondeterministically complete a submitted buffer and always
// signal the shared completion IRQ, unconditionally (no flag/arming check,
// matching real hardware interrupts firing freely -- see Uppaal Device's
// own declaration comment).
active proctype Device() priority 1 {
    do
    :: !EMPTY(HW_TX, QUEUE_CAPACITY) && !FULL(HW_TX_USED, QUEUE_CAPACITY) ->
        TRANSFER(HW_TX, QUEUE_CAPACITY, HW_TX_USED, QUEUE_CAPACITY);
        if
        :: !(IRQ_DRV ?? [1]) -> IRQ_DRV ! 1;
        :: else -> skip;
        fi;
    :: !EMPTY(HW_RX, QUEUE_CAPACITY) && !FULL(HW_RX_USED, QUEUE_CAPACITY) ->
        TRANSFER(HW_RX, QUEUE_CAPACITY, HW_RX_USED, QUEUE_CAPACITY);
        if
        :: !(IRQ_DRV ?? [1]) -> IRQ_DRV ! 1;
        :: else -> skip;
        fi;
    od;
}
