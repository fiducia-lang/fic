------------------------- MODULE echo_server_tx -------------------------
(* Copyright 2026, Fiducia/ANU *)
(* SPDX-License-Identifier: BSD-2-Clause *)
(*
Single-client tx path, translated directly from ../uppaal/echo_server.xml
(NOT from Spin or NuSMV -- see ../nusmv/echo_server_tx.smv's header and this
project's own history: translating tool B from tool A's derivative, instead
of from Uppaal directly, is exactly how a merged-ETH abstraction gap and a
missing Tx_return capacity guard both silently propagated undetected). One
process per Uppaal template: Client, VirtTx, Driver, Device. Driver and
Device are translated in FULL, including every rx-side label/variable
(RxProvide, ReprocessRxProvide, HwRxDone, booted, in_irq, enqueued_rx) even
though nothing in this file ever produces real rx traffic (Copy/Rx_virt
aren't modelled here) -- Driver's boot sequence genuinely detours through
RxProvide/ReprocessRxProvide before ever reaching TxProvide (matches
Uppaal's Init->Rx_provide transition, unconditional), and every irq_drv
completion genuinely checks both tx and rx rings (matches real hardware's
shared-interrupt-line semantics).

Naming matches ../nusmv/echo_server_tx.smv variable-for-variable so the two
are easy to compare line-for-line: cf=CLT_TX_free, ca=CLT_TX_active (Client's
own pair); dtxf=DRV_TX_free, dtxa=DRV_TX_active (driver-side shared tx
pool); drxf=DRV_RX_free, drxa=DRV_RX_active (driver-side shared rx pool,
never populated); hwtx/hwtxu/hwrx/hwrxu (modelled hardware TX/RX rings).
*_flag = consumer-armed bit. *_notif = a non-blocking, idempotent sticky
notification bit (not a message queue). irq_notif is the single shared
Device->Driver completion IRQ, no flag/arming (matches real hardware
interrupts firing freely on every completion).

Label granularity matches ../nusmv/echo_server_tx.smv turn-for-turn, not
Uppaal's raw transition count (e.g. a bounded batch-drain loop needs its
own label to stay individually interleavable) -- see that file's header for
the full rationale.
*)
EXTENDS Integers

CAP == 2

(* --algorithm echo_server_tx

variables
    cf_head = 0, cf_tail = CAP, cf_flag = TRUE, cf_notif = FALSE,
    ca_head = 0, ca_tail = 0, ca_flag = TRUE, ca_notif = FALSE,

    dtxf_head = 0, dtxf_tail = 0, dtxf_flag = TRUE, dtxf_notif = FALSE,
    dtxa_head = 0, dtxa_tail = 0, dtxa_flag = TRUE, dtxa_notif = FALSE,

    \* Never populated (no Rx_virt/Copy modelled) -- present for structural
    \* fidelity to the full Driver template, same reasoning as Spin's
    \* DRV_RX_free/DRV_RX_active.
    drxf_head = 0, drxf_tail = 0, drxf_flag = TRUE, drxf_notif = FALSE,
    drxa_head = 0, drxa_tail = 0, drxa_flag = TRUE, drxa_notif = FALSE,

    hwtx_head = 0, hwtx_tail = 0,
    hwtxu_head = 0, hwtxu_tail = 0,
    hwrx_head = 0, hwrx_tail = 0,
    hwrxu_head = 0, hwrxu_tail = 0,

    irq_notif = FALSE;

define
    Len(h, t) == (t - h + 2 * CAP) % (2 * CAP)
    Empty(h, t) == Len(h, t) = 0
    Full(h, t) == Len(h, t) = CAP

    \* Sanity check (not itself the property of interest): total tx-path
    \* buffers stay conserved at CAP across every reachable state. Includes
    \* hw_tx/hw_tx_used -- a buffer in flight through the modelled hardware
    \* is still a real buffer (omitting them was a real gap found and fixed
    \* in the Uppaal model this session; this file is built with them from
    \* the start).
    Conserved == Len(ca_head, ca_tail) + Len(cf_head, cf_tail)
                 + Len(dtxa_head, dtxa_tail) + Len(dtxf_head, dtxf_tail)
                 + Len(hwtx_head, hwtx_tail) + Len(hwtxu_head, hwtxu_tail) = CAP
end define;

\* Client (Uppaal Client, tx-only side -- see README.md's scope note on why
\* the rx side (process_rx/Reprocess_rx/Maybe_Notify_rx, Copy-dependent) is
\* excluded).
process Client = "Client"
variables to_send = 0, notify_tx = FALSE;
begin
Wait:
    await ~Empty(cf_head, cf_tail) \/ cf_notif;
    cf_notif := FALSE;
    either
        to_send := 1;
    or
        to_send := 2;
    end either;
Drain:
    if ~Empty(cf_head, cf_tail) /\ to_send > 0 then
        cf_head := (cf_head + 1) % (2 * CAP) ||
        ca_tail := (ca_tail + 1) % (2 * CAP);
        to_send := to_send - 1;
        notify_tx := TRUE;
        goto Drain;
    end if;
ArmSet:
    cf_flag := Empty(cf_head, cf_tail) /\ to_send > 0;
ArmRecheck:
    if ~Empty(cf_head, cf_tail) /\ to_send > 0 then
        cf_flag := FALSE;
        goto Drain;
    end if;
Notify:
    if notify_tx /\ ca_flag /\ ~ca_notif then
        notify_tx := FALSE;
        ca_flag := FALSE;
        ca_notif := TRUE;
    end if;
    goto Wait;
end process;

\* VirtTx (Uppaal Tx_virt): Provide -> NotifyDrv -> WaitTrigger -> Return ->
\* NotifyCli -> back to Provide.
process VirtTx = "VirtTx"
variables enqueued = FALSE, want_notify_client = FALSE;
begin
Provide:
    if ~Empty(ca_head, ca_tail) then
        ca_head := (ca_head + 1) % (2 * CAP) ||
        dtxa_tail := (dtxa_tail + 1) % (2 * CAP);
        enqueued := TRUE;
        goto Provide;
    end if;
ProvideArm:
    dtxa_flag := TRUE;
ProvideRecheck:
    if ~Empty(ca_head, ca_tail) then
        dtxa_flag := FALSE;
        goto Provide;
    end if;
NotifyDrv:
    if enqueued /\ dtxa_flag /\ ~dtxa_notif then
        dtxa_flag := FALSE;
        dtxa_notif := TRUE;
    end if;
WaitTrigger:
    await dtxf_notif \/ ca_notif;
    dtxf_notif := FALSE ||
    ca_notif := FALSE;
Return:
    \* Uppaal's id10 guard also requires the destination client's own pair
    \* to have spare capacity (Len(active)+Len(free) < CAP) -- provably
    \* always true here whenever dtxf is nonempty (single client, CAP total
    \* buffers conserved), but kept explicit rather than dropped as
    \* "provably redundant" (see ../nusmv/echo_server_tx.smv's header for
    \* why this matters: the omission was a real, found bug, not a
    \* stylistic choice).
    if ~Empty(dtxf_head, dtxf_tail) /\ (Len(ca_head, ca_tail) + Len(cf_head, cf_tail)) < CAP then
        dtxf_head := (dtxf_head + 1) % (2 * CAP) ||
        cf_tail := (cf_tail + 1) % (2 * CAP);
        want_notify_client := TRUE;
        goto Return;
    end if;
ReturnArm:
    dtxf_flag := TRUE;
ReturnRecheck:
    if ~Empty(dtxf_head, dtxf_tail) then
        dtxf_flag := FALSE;
        goto Return;
    end if;
NotifyCli:
    if want_notify_client /\ cf_flag /\ ~cf_notif then
        cf_flag := FALSE;
        cf_notif := TRUE;
    end if;
    want_notify_client := FALSE ||
    enqueued := FALSE;
    goto Provide;
end process;

\* Driver (Uppaal Driver): literal translation of every location and
\* transition in the template, tx AND rx sides both included (see header).
process Driver = "Driver"
variables booted = FALSE, in_irq = FALSE, enqueued_tx = FALSE, enqueued_rx = FALSE,
          drv_i = 0;
begin
RxProvide:
    \* rx_provide_one(): transfer(free[drv_rx], hw_rx).
    if ~Empty(drxf_head, drxf_tail) /\ ~Full(hwrx_head, hwrx_tail) then
        drxf_head := (drxf_head + 1) % (2 * CAP) ||
        hwrx_tail := (hwrx_tail + 1) % (2 * CAP);
        goto RxProvide;
    end if;
RxProvideArm:
    drxf_flag := TRUE;
RxProvideRecheck:
    if ~Empty(drxf_head, drxf_tail) /\ ~Full(hwrx_head, hwrx_tail) then
        drxf_flag := FALSE;
        goto RxProvide;
    elsif booted then
        goto Notified;
    else
        booted := TRUE;
        goto TxProvide;
    end if;
TxProvide:
    \* tx_provide_one(): transfer(active[drv_tx], hw_tx).
    if ~Empty(dtxa_head, dtxa_tail) /\ ~Full(hwtx_head, hwtx_tail) then
        dtxa_head := (dtxa_head + 1) % (2 * CAP) ||
        hwtx_tail := (hwtx_tail + 1) % (2 * CAP);
        goto TxProvide;
    end if;
TxProvideArm:
    dtxa_flag := TRUE;
TxProvideRecheck:
    if ~Empty(dtxa_head, dtxa_tail) /\ ~Full(hwtx_head, hwtx_tail) then
        dtxa_flag := FALSE;
        goto TxProvide;
    elsif ~in_irq then
        goto Notified;
    else
        enqueued_rx := FALSE;
        drv_i := 0;
        goto RxReturnDrain;
    end if;
Notified:
    if dtxa_notif then
        dtxa_notif := FALSE;
        goto TxProvide;
    elsif drxf_notif then
        drxf_notif := FALSE;
        goto RxProvide;
    else
        await irq_notif;
        irq_notif := FALSE;
        enqueued_tx := FALSE;
        in_irq := TRUE;
        drv_i := 0;
        goto TxReturnDrain;
    end if;
\* tx_return(): CAP-bounded batch drain of hw_tx_used into free[drv_tx].
TxReturnDrain:
    if drv_i < CAP then
        if ~Empty(hwtxu_head, hwtxu_tail) then
            hwtxu_head := (hwtxu_head + 1) % (2 * CAP) ||
            dtxf_tail := (dtxf_tail + 1) % (2 * CAP);
            enqueued_tx := TRUE;
        end if;
        drv_i := drv_i + 1;
        goto TxReturnDrain;
    end if;
HwTxDone:
    if enqueued_tx /\ dtxf_flag /\ ~dtxf_notif then
        dtxf_flag := FALSE;
        dtxf_notif := TRUE;
    end if;
    goto TxProvide;
\* rx_return(): CAP-bounded batch drain of hw_rx_used into active[drv_rx].
RxReturnDrain:
    if drv_i < CAP then
        if ~Empty(hwrxu_head, hwrxu_tail) then
            hwrxu_head := (hwrxu_head + 1) % (2 * CAP) ||
            drxa_tail := (drxa_tail + 1) % (2 * CAP);
            enqueued_rx := TRUE;
        end if;
        drv_i := drv_i + 1;
        goto RxReturnDrain;
    end if;
HwRxDone:
    if enqueued_rx /\ drxa_flag /\ ~drxa_notif then
        drxa_flag := FALSE;
        drxa_notif := TRUE;
    end if;
    in_irq := FALSE;
    goto Notified;
end process;

\* Device (Uppaal Device): tx AND rx self-loops both included (see header).
\* Splitting "transfer" and "notify-check" into separate labels matches
\* this file's own Driver/Client/VirtTx convention and the Spin/NuSMV
\* translations, not a literal reading of Uppaal's single-edge atomicity
\* for this transition.
process Device = "Device"
begin
Idle:
    if ~Empty(hwtx_head, hwtx_tail) /\ ~Full(hwtxu_head, hwtxu_tail) then
        hwtx_head := (hwtx_head + 1) % (2 * CAP) ||
        hwtxu_tail := (hwtxu_tail + 1) % (2 * CAP);
        goto TxNotify;
    elsif ~Empty(hwrx_head, hwrx_tail) /\ ~Full(hwrxu_head, hwrxu_tail) then
        hwrx_head := (hwrx_head + 1) % (2 * CAP) ||
        hwrxu_tail := (hwrxu_tail + 1) % (2 * CAP);
        goto RxNotify;
    end if;
TxNotify:
    if ~irq_notif then
        irq_notif := TRUE;
    end if;
    goto Idle;
RxNotify:
    if ~irq_notif then
        irq_notif := TRUE;
    end if;
    goto Idle;
end process;

end algorithm; *)
\* BEGIN TRANSLATION (chksum(pcal) = "fffde332" /\ chksum(tla) = "7844fc10")
VARIABLES cf_head, cf_tail, cf_flag, cf_notif, ca_head, ca_tail, ca_flag, 
          ca_notif, dtxf_head, dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
          dtxa_tail, dtxa_flag, dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
          drxf_notif, drxa_head, drxa_tail, drxa_flag, drxa_notif, hwtx_head, 
          hwtx_tail, hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
          hwrxu_tail, irq_notif, pc

(* define statement *)
Len(h, t) == (t - h + 2 * CAP) % (2 * CAP)
Empty(h, t) == Len(h, t) = 0
Full(h, t) == Len(h, t) = CAP







Conserved == Len(ca_head, ca_tail) + Len(cf_head, cf_tail)
             + Len(dtxa_head, dtxa_tail) + Len(dtxf_head, dtxf_tail)
             + Len(hwtx_head, hwtx_tail) + Len(hwtxu_head, hwtxu_tail) = CAP

VARIABLES to_send, notify_tx, enqueued, want_notify_client, booted, in_irq, 
          enqueued_tx, enqueued_rx, drv_i

vars == << cf_head, cf_tail, cf_flag, cf_notif, ca_head, ca_tail, ca_flag, 
           ca_notif, dtxf_head, dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
           dtxa_tail, dtxa_flag, dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
           drxf_notif, drxa_head, drxa_tail, drxa_flag, drxa_notif, hwtx_head, 
           hwtx_tail, hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
           hwrxu_head, hwrxu_tail, irq_notif, pc, to_send, notify_tx, 
           enqueued, want_notify_client, booted, in_irq, enqueued_tx, 
           enqueued_rx, drv_i >>

ProcSet == {"Client"} \cup {"VirtTx"} \cup {"Driver"} \cup {"Device"}

Init == (* Global variables *)
        /\ cf_head = 0
        /\ cf_tail = CAP
        /\ cf_flag = TRUE
        /\ cf_notif = FALSE
        /\ ca_head = 0
        /\ ca_tail = 0
        /\ ca_flag = TRUE
        /\ ca_notif = FALSE
        /\ dtxf_head = 0
        /\ dtxf_tail = 0
        /\ dtxf_flag = TRUE
        /\ dtxf_notif = FALSE
        /\ dtxa_head = 0
        /\ dtxa_tail = 0
        /\ dtxa_flag = TRUE
        /\ dtxa_notif = FALSE
        /\ drxf_head = 0
        /\ drxf_tail = 0
        /\ drxf_flag = TRUE
        /\ drxf_notif = FALSE
        /\ drxa_head = 0
        /\ drxa_tail = 0
        /\ drxa_flag = TRUE
        /\ drxa_notif = FALSE
        /\ hwtx_head = 0
        /\ hwtx_tail = 0
        /\ hwtxu_head = 0
        /\ hwtxu_tail = 0
        /\ hwrx_head = 0
        /\ hwrx_tail = 0
        /\ hwrxu_head = 0
        /\ hwrxu_tail = 0
        /\ irq_notif = FALSE
        (* Process Client *)
        /\ to_send = 0
        /\ notify_tx = FALSE
        (* Process VirtTx *)
        /\ enqueued = FALSE
        /\ want_notify_client = FALSE
        (* Process Driver *)
        /\ booted = FALSE
        /\ in_irq = FALSE
        /\ enqueued_tx = FALSE
        /\ enqueued_rx = FALSE
        /\ drv_i = 0
        /\ pc = [self \in ProcSet |-> CASE self = "Client" -> "Wait"
                                        [] self = "VirtTx" -> "Provide"
                                        [] self = "Driver" -> "RxProvide"
                                        [] self = "Device" -> "Idle"]

Wait == /\ pc["Client"] = "Wait"
        /\ ~Empty(cf_head, cf_tail) \/ cf_notif
        /\ cf_notif' = FALSE
        /\ \/ /\ to_send' = 1
           \/ /\ to_send' = 2
        /\ pc' = [pc EXCEPT !["Client"] = "Drain"]
        /\ UNCHANGED << cf_head, cf_tail, cf_flag, ca_head, ca_tail, ca_flag, 
                        ca_notif, dtxf_head, dtxf_tail, dtxf_flag, dtxf_notif, 
                        dtxa_head, dtxa_tail, dtxa_flag, dtxa_notif, drxf_head, 
                        drxf_tail, drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                        drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                        hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                        hwrxu_head, hwrxu_tail, irq_notif, notify_tx, enqueued, 
                        want_notify_client, booted, in_irq, enqueued_tx, 
                        enqueued_rx, drv_i >>

Drain == /\ pc["Client"] = "Drain"
         /\ IF ~Empty(cf_head, cf_tail) /\ to_send > 0
               THEN /\ /\ ca_tail' = (ca_tail + 1) % (2 * CAP)
                       /\ cf_head' = (cf_head + 1) % (2 * CAP)
                    /\ to_send' = to_send - 1
                    /\ notify_tx' = TRUE
                    /\ pc' = [pc EXCEPT !["Client"] = "Drain"]
               ELSE /\ pc' = [pc EXCEPT !["Client"] = "ArmSet"]
                    /\ UNCHANGED << cf_head, ca_tail, to_send, notify_tx >>
         /\ UNCHANGED << cf_tail, cf_flag, cf_notif, ca_head, ca_flag, 
                         ca_notif, dtxf_head, dtxf_tail, dtxf_flag, dtxf_notif, 
                         dtxa_head, dtxa_tail, dtxa_flag, dtxa_notif, 
                         drxf_head, drxf_tail, drxf_flag, drxf_notif, 
                         drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                         hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                         hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                         irq_notif, enqueued, want_notify_client, booted, 
                         in_irq, enqueued_tx, enqueued_rx, drv_i >>

ArmSet == /\ pc["Client"] = "ArmSet"
          /\ cf_flag' = (Empty(cf_head, cf_tail) /\ to_send > 0)
          /\ pc' = [pc EXCEPT !["Client"] = "ArmRecheck"]
          /\ UNCHANGED << cf_head, cf_tail, cf_notif, ca_head, ca_tail, 
                          ca_flag, ca_notif, dtxf_head, dtxf_tail, dtxf_flag, 
                          dtxf_notif, dtxa_head, dtxa_tail, dtxa_flag, 
                          dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                          drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                          drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                          hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                          hwrxu_tail, irq_notif, to_send, notify_tx, enqueued, 
                          want_notify_client, booted, in_irq, enqueued_tx, 
                          enqueued_rx, drv_i >>

ArmRecheck == /\ pc["Client"] = "ArmRecheck"
              /\ IF ~Empty(cf_head, cf_tail) /\ to_send > 0
                    THEN /\ cf_flag' = FALSE
                         /\ pc' = [pc EXCEPT !["Client"] = "Drain"]
                    ELSE /\ pc' = [pc EXCEPT !["Client"] = "Notify"]
                         /\ UNCHANGED cf_flag
              /\ UNCHANGED << cf_head, cf_tail, cf_notif, ca_head, ca_tail, 
                              ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                              dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                              dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                              drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                              drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                              hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                              hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                              notify_tx, enqueued, want_notify_client, booted, 
                              in_irq, enqueued_tx, enqueued_rx, drv_i >>

Notify == /\ pc["Client"] = "Notify"
          /\ IF notify_tx /\ ca_flag /\ ~ca_notif
                THEN /\ notify_tx' = FALSE
                     /\ ca_flag' = FALSE
                     /\ ca_notif' = TRUE
                ELSE /\ TRUE
                     /\ UNCHANGED << ca_flag, ca_notif, notify_tx >>
          /\ pc' = [pc EXCEPT !["Client"] = "Wait"]
          /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                          ca_tail, dtxf_head, dtxf_tail, dtxf_flag, dtxf_notif, 
                          dtxa_head, dtxa_tail, dtxa_flag, dtxa_notif, 
                          drxf_head, drxf_tail, drxf_flag, drxf_notif, 
                          drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                          hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                          hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                          irq_notif, to_send, enqueued, want_notify_client, 
                          booted, in_irq, enqueued_tx, enqueued_rx, drv_i >>

Client == Wait \/ Drain \/ ArmSet \/ ArmRecheck \/ Notify

Provide == /\ pc["VirtTx"] = "Provide"
           /\ IF ~Empty(ca_head, ca_tail)
                 THEN /\ /\ ca_head' = (ca_head + 1) % (2 * CAP)
                         /\ dtxa_tail' = (dtxa_tail + 1) % (2 * CAP)
                      /\ enqueued' = TRUE
                      /\ pc' = [pc EXCEPT !["VirtTx"] = "Provide"]
                 ELSE /\ pc' = [pc EXCEPT !["VirtTx"] = "ProvideArm"]
                      /\ UNCHANGED << ca_head, dtxa_tail, enqueued >>
           /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_tail, 
                           ca_flag, ca_notif, dtxf_head, dtxf_tail, dtxf_flag, 
                           dtxf_notif, dtxa_head, dtxa_flag, dtxa_notif, 
                           drxf_head, drxf_tail, drxf_flag, drxf_notif, 
                           drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                           hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                           hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                           irq_notif, to_send, notify_tx, want_notify_client, 
                           booted, in_irq, enqueued_tx, enqueued_rx, drv_i >>

ProvideArm == /\ pc["VirtTx"] = "ProvideArm"
              /\ dtxa_flag' = TRUE
              /\ pc' = [pc EXCEPT !["VirtTx"] = "ProvideRecheck"]
              /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                              ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                              dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                              dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                              drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                              drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                              hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                              hwrxu_tail, irq_notif, to_send, notify_tx, 
                              enqueued, want_notify_client, booted, in_irq, 
                              enqueued_tx, enqueued_rx, drv_i >>

ProvideRecheck == /\ pc["VirtTx"] = "ProvideRecheck"
                  /\ IF ~Empty(ca_head, ca_tail)
                        THEN /\ dtxa_flag' = FALSE
                             /\ pc' = [pc EXCEPT !["VirtTx"] = "Provide"]
                        ELSE /\ pc' = [pc EXCEPT !["VirtTx"] = "NotifyDrv"]
                             /\ UNCHANGED dtxa_flag
                  /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                  ca_tail, ca_flag, ca_notif, dtxf_head, 
                                  dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
                                  dtxa_tail, dtxa_notif, drxf_head, drxf_tail, 
                                  drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                                  drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                  hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                                  hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                  notify_tx, enqueued, want_notify_client, 
                                  booted, in_irq, enqueued_tx, enqueued_rx, 
                                  drv_i >>

NotifyDrv == /\ pc["VirtTx"] = "NotifyDrv"
             /\ IF enqueued /\ dtxa_flag /\ ~dtxa_notif
                   THEN /\ dtxa_flag' = FALSE
                        /\ dtxa_notif' = TRUE
                   ELSE /\ TRUE
                        /\ UNCHANGED << dtxa_flag, dtxa_notif >>
             /\ pc' = [pc EXCEPT !["VirtTx"] = "WaitTrigger"]
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                             dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                             drxf_head, drxf_tail, drxf_flag, drxf_notif, 
                             drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                             hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                             hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                             irq_notif, to_send, notify_tx, enqueued, 
                             want_notify_client, booted, in_irq, enqueued_tx, 
                             enqueued_rx, drv_i >>

WaitTrigger == /\ pc["VirtTx"] = "WaitTrigger"
               /\ dtxf_notif \/ ca_notif
               /\ /\ ca_notif' = FALSE
                  /\ dtxf_notif' = FALSE
               /\ pc' = [pc EXCEPT !["VirtTx"] = "Return"]
               /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                               ca_tail, ca_flag, dtxf_head, dtxf_tail, 
                               dtxf_flag, dtxa_head, dtxa_tail, dtxa_flag, 
                               dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                               drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                               drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                               hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                               hwrxu_tail, irq_notif, to_send, notify_tx, 
                               enqueued, want_notify_client, booted, in_irq, 
                               enqueued_tx, enqueued_rx, drv_i >>

Return == /\ pc["VirtTx"] = "Return"
          /\ IF ~Empty(dtxf_head, dtxf_tail) /\ (Len(ca_head, ca_tail) + Len(cf_head, cf_tail)) < CAP
                THEN /\ /\ cf_tail' = (cf_tail + 1) % (2 * CAP)
                        /\ dtxf_head' = (dtxf_head + 1) % (2 * CAP)
                     /\ want_notify_client' = TRUE
                     /\ pc' = [pc EXCEPT !["VirtTx"] = "Return"]
                ELSE /\ pc' = [pc EXCEPT !["VirtTx"] = "ReturnArm"]
                     /\ UNCHANGED << cf_tail, dtxf_head, want_notify_client >>
          /\ UNCHANGED << cf_head, cf_flag, cf_notif, ca_head, ca_tail, 
                          ca_flag, ca_notif, dtxf_tail, dtxf_flag, dtxf_notif, 
                          dtxa_head, dtxa_tail, dtxa_flag, dtxa_notif, 
                          drxf_head, drxf_tail, drxf_flag, drxf_notif, 
                          drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                          hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                          hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                          irq_notif, to_send, notify_tx, enqueued, booted, 
                          in_irq, enqueued_tx, enqueued_rx, drv_i >>

ReturnArm == /\ pc["VirtTx"] = "ReturnArm"
             /\ dtxf_flag' = TRUE
             /\ pc' = [pc EXCEPT !["VirtTx"] = "ReturnRecheck"]
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                             dtxf_notif, dtxa_head, dtxa_tail, dtxa_flag, 
                             dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                             drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                             drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                             hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                             hwrxu_tail, irq_notif, to_send, notify_tx, 
                             enqueued, want_notify_client, booted, in_irq, 
                             enqueued_tx, enqueued_rx, drv_i >>

ReturnRecheck == /\ pc["VirtTx"] = "ReturnRecheck"
                 /\ IF ~Empty(dtxf_head, dtxf_tail)
                       THEN /\ dtxf_flag' = FALSE
                            /\ pc' = [pc EXCEPT !["VirtTx"] = "Return"]
                       ELSE /\ pc' = [pc EXCEPT !["VirtTx"] = "NotifyCli"]
                            /\ UNCHANGED dtxf_flag
                 /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                 ca_tail, ca_flag, ca_notif, dtxf_head, 
                                 dtxf_tail, dtxf_notif, dtxa_head, dtxa_tail, 
                                 dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                                 drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                                 drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                 hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                                 hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                 notify_tx, enqueued, want_notify_client, 
                                 booted, in_irq, enqueued_tx, enqueued_rx, 
                                 drv_i >>

NotifyCli == /\ pc["VirtTx"] = "NotifyCli"
             /\ IF want_notify_client /\ cf_flag /\ ~cf_notif
                   THEN /\ cf_flag' = FALSE
                        /\ cf_notif' = TRUE
                   ELSE /\ TRUE
                        /\ UNCHANGED << cf_flag, cf_notif >>
             /\ /\ enqueued' = FALSE
                /\ want_notify_client' = FALSE
             /\ pc' = [pc EXCEPT !["VirtTx"] = "Provide"]
             /\ UNCHANGED << cf_head, cf_tail, ca_head, ca_tail, ca_flag, 
                             ca_notif, dtxf_head, dtxf_tail, dtxf_flag, 
                             dtxf_notif, dtxa_head, dtxa_tail, dtxa_flag, 
                             dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                             drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                             drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                             hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                             hwrxu_tail, irq_notif, to_send, notify_tx, booted, 
                             in_irq, enqueued_tx, enqueued_rx, drv_i >>

VirtTx == Provide \/ ProvideArm \/ ProvideRecheck \/ NotifyDrv
             \/ WaitTrigger \/ Return \/ ReturnArm \/ ReturnRecheck
             \/ NotifyCli

RxProvide == /\ pc["Driver"] = "RxProvide"
             /\ IF ~Empty(drxf_head, drxf_tail) /\ ~Full(hwrx_head, hwrx_tail)
                   THEN /\ /\ drxf_head' = (drxf_head + 1) % (2 * CAP)
                           /\ hwrx_tail' = (hwrx_tail + 1) % (2 * CAP)
                        /\ pc' = [pc EXCEPT !["Driver"] = "RxProvide"]
                   ELSE /\ pc' = [pc EXCEPT !["Driver"] = "RxProvideArm"]
                        /\ UNCHANGED << drxf_head, hwrx_tail >>
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                             dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                             dtxa_flag, dtxa_notif, drxf_tail, drxf_flag, 
                             drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                             drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                             hwtxu_tail, hwrx_head, hwrxu_head, hwrxu_tail, 
                             irq_notif, to_send, notify_tx, enqueued, 
                             want_notify_client, booted, in_irq, enqueued_tx, 
                             enqueued_rx, drv_i >>

RxProvideArm == /\ pc["Driver"] = "RxProvideArm"
                /\ drxf_flag' = TRUE
                /\ pc' = [pc EXCEPT !["Driver"] = "RxProvideRecheck"]
                /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                ca_tail, ca_flag, ca_notif, dtxf_head, 
                                dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
                                dtxa_tail, dtxa_flag, dtxa_notif, drxf_head, 
                                drxf_tail, drxf_notif, drxa_head, drxa_tail, 
                                drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                                hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                notify_tx, enqueued, want_notify_client, 
                                booted, in_irq, enqueued_tx, enqueued_rx, 
                                drv_i >>

RxProvideRecheck == /\ pc["Driver"] = "RxProvideRecheck"
                    /\ IF ~Empty(drxf_head, drxf_tail) /\ ~Full(hwrx_head, hwrx_tail)
                          THEN /\ drxf_flag' = FALSE
                               /\ pc' = [pc EXCEPT !["Driver"] = "RxProvide"]
                               /\ UNCHANGED booted
                          ELSE /\ IF booted
                                     THEN /\ pc' = [pc EXCEPT !["Driver"] = "Notified"]
                                          /\ UNCHANGED booted
                                     ELSE /\ booted' = TRUE
                                          /\ pc' = [pc EXCEPT !["Driver"] = "TxProvide"]
                               /\ UNCHANGED drxf_flag
                    /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, 
                                    ca_head, ca_tail, ca_flag, ca_notif, 
                                    dtxf_head, dtxf_tail, dtxf_flag, 
                                    dtxf_notif, dtxa_head, dtxa_tail, 
                                    dtxa_flag, dtxa_notif, drxf_head, 
                                    drxf_tail, drxf_notif, drxa_head, 
                                    drxa_tail, drxa_flag, drxa_notif, 
                                    hwtx_head, hwtx_tail, hwtxu_head, 
                                    hwtxu_tail, hwrx_head, hwrx_tail, 
                                    hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                    notify_tx, enqueued, want_notify_client, 
                                    in_irq, enqueued_tx, enqueued_rx, drv_i >>

TxProvide == /\ pc["Driver"] = "TxProvide"
             /\ IF ~Empty(dtxa_head, dtxa_tail) /\ ~Full(hwtx_head, hwtx_tail)
                   THEN /\ /\ dtxa_head' = (dtxa_head + 1) % (2 * CAP)
                           /\ hwtx_tail' = (hwtx_tail + 1) % (2 * CAP)
                        /\ pc' = [pc EXCEPT !["Driver"] = "TxProvide"]
                   ELSE /\ pc' = [pc EXCEPT !["Driver"] = "TxProvideArm"]
                        /\ UNCHANGED << dtxa_head, hwtx_tail >>
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                             dtxf_flag, dtxf_notif, dtxa_tail, dtxa_flag, 
                             dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                             drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                             drxa_notif, hwtx_head, hwtxu_head, hwtxu_tail, 
                             hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                             irq_notif, to_send, notify_tx, enqueued, 
                             want_notify_client, booted, in_irq, enqueued_tx, 
                             enqueued_rx, drv_i >>

TxProvideArm == /\ pc["Driver"] = "TxProvideArm"
                /\ dtxa_flag' = TRUE
                /\ pc' = [pc EXCEPT !["Driver"] = "TxProvideRecheck"]
                /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                ca_tail, ca_flag, ca_notif, dtxf_head, 
                                dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
                                dtxa_tail, dtxa_notif, drxf_head, drxf_tail, 
                                drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                                drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                                hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                notify_tx, enqueued, want_notify_client, 
                                booted, in_irq, enqueued_tx, enqueued_rx, 
                                drv_i >>

TxProvideRecheck == /\ pc["Driver"] = "TxProvideRecheck"
                    /\ IF ~Empty(dtxa_head, dtxa_tail) /\ ~Full(hwtx_head, hwtx_tail)
                          THEN /\ dtxa_flag' = FALSE
                               /\ pc' = [pc EXCEPT !["Driver"] = "TxProvide"]
                               /\ UNCHANGED << enqueued_rx, drv_i >>
                          ELSE /\ IF ~in_irq
                                     THEN /\ pc' = [pc EXCEPT !["Driver"] = "Notified"]
                                          /\ UNCHANGED << enqueued_rx, drv_i >>
                                     ELSE /\ enqueued_rx' = FALSE
                                          /\ drv_i' = 0
                                          /\ pc' = [pc EXCEPT !["Driver"] = "RxReturnDrain"]
                               /\ UNCHANGED dtxa_flag
                    /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, 
                                    ca_head, ca_tail, ca_flag, ca_notif, 
                                    dtxf_head, dtxf_tail, dtxf_flag, 
                                    dtxf_notif, dtxa_head, dtxa_tail, 
                                    dtxa_notif, drxf_head, drxf_tail, 
                                    drxf_flag, drxf_notif, drxa_head, 
                                    drxa_tail, drxa_flag, drxa_notif, 
                                    hwtx_head, hwtx_tail, hwtxu_head, 
                                    hwtxu_tail, hwrx_head, hwrx_tail, 
                                    hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                    notify_tx, enqueued, want_notify_client, 
                                    booted, in_irq, enqueued_tx >>

Notified == /\ pc["Driver"] = "Notified"
            /\ IF dtxa_notif
                  THEN /\ dtxa_notif' = FALSE
                       /\ pc' = [pc EXCEPT !["Driver"] = "TxProvide"]
                       /\ UNCHANGED << drxf_notif, irq_notif, in_irq, 
                                       enqueued_tx, drv_i >>
                  ELSE /\ IF drxf_notif
                             THEN /\ drxf_notif' = FALSE
                                  /\ pc' = [pc EXCEPT !["Driver"] = "RxProvide"]
                                  /\ UNCHANGED << irq_notif, in_irq, 
                                                  enqueued_tx, drv_i >>
                             ELSE /\ irq_notif
                                  /\ irq_notif' = FALSE
                                  /\ enqueued_tx' = FALSE
                                  /\ in_irq' = TRUE
                                  /\ drv_i' = 0
                                  /\ pc' = [pc EXCEPT !["Driver"] = "TxReturnDrain"]
                                  /\ UNCHANGED drxf_notif
                       /\ UNCHANGED dtxa_notif
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                            dtxa_flag, drxf_head, drxf_tail, drxf_flag, 
                            drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                            hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                            hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                            to_send, notify_tx, enqueued, want_notify_client, 
                            booted, enqueued_rx >>

TxReturnDrain == /\ pc["Driver"] = "TxReturnDrain"
                 /\ IF drv_i < CAP
                       THEN /\ IF ~Empty(hwtxu_head, hwtxu_tail)
                                  THEN /\ /\ dtxf_tail' = (dtxf_tail + 1) % (2 * CAP)
                                          /\ hwtxu_head' = (hwtxu_head + 1) % (2 * CAP)
                                       /\ enqueued_tx' = TRUE
                                  ELSE /\ TRUE
                                       /\ UNCHANGED << dtxf_tail, hwtxu_head, 
                                                       enqueued_tx >>
                            /\ drv_i' = drv_i + 1
                            /\ pc' = [pc EXCEPT !["Driver"] = "TxReturnDrain"]
                       ELSE /\ pc' = [pc EXCEPT !["Driver"] = "HwTxDone"]
                            /\ UNCHANGED << dtxf_tail, hwtxu_head, enqueued_tx, 
                                            drv_i >>
                 /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                 ca_tail, ca_flag, ca_notif, dtxf_head, 
                                 dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                                 dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                                 drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                                 drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                 hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                                 hwrxu_tail, irq_notif, to_send, notify_tx, 
                                 enqueued, want_notify_client, booted, in_irq, 
                                 enqueued_rx >>

HwTxDone == /\ pc["Driver"] = "HwTxDone"
            /\ IF enqueued_tx /\ dtxf_flag /\ ~dtxf_notif
                  THEN /\ dtxf_flag' = FALSE
                       /\ dtxf_notif' = TRUE
                  ELSE /\ TRUE
                       /\ UNCHANGED << dtxf_flag, dtxf_notif >>
            /\ pc' = [pc EXCEPT !["Driver"] = "TxProvide"]
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxa_head, dtxa_tail, dtxa_flag, dtxa_notif, 
                            drxf_head, drxf_tail, drxf_flag, drxf_notif, 
                            drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                            hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                            hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                            irq_notif, to_send, notify_tx, enqueued, 
                            want_notify_client, booted, in_irq, enqueued_tx, 
                            enqueued_rx, drv_i >>

RxReturnDrain == /\ pc["Driver"] = "RxReturnDrain"
                 /\ IF drv_i < CAP
                       THEN /\ IF ~Empty(hwrxu_head, hwrxu_tail)
                                  THEN /\ /\ drxa_tail' = (drxa_tail + 1) % (2 * CAP)
                                          /\ hwrxu_head' = (hwrxu_head + 1) % (2 * CAP)
                                       /\ enqueued_rx' = TRUE
                                  ELSE /\ TRUE
                                       /\ UNCHANGED << drxa_tail, hwrxu_head, 
                                                       enqueued_rx >>
                            /\ drv_i' = drv_i + 1
                            /\ pc' = [pc EXCEPT !["Driver"] = "RxReturnDrain"]
                       ELSE /\ pc' = [pc EXCEPT !["Driver"] = "HwRxDone"]
                            /\ UNCHANGED << drxa_tail, hwrxu_head, enqueued_rx, 
                                            drv_i >>
                 /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                 ca_tail, ca_flag, ca_notif, dtxf_head, 
                                 dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
                                 dtxa_tail, dtxa_flag, dtxa_notif, drxf_head, 
                                 drxf_tail, drxf_flag, drxf_notif, drxa_head, 
                                 drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                 hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                                 hwrxu_tail, irq_notif, to_send, notify_tx, 
                                 enqueued, want_notify_client, booted, in_irq, 
                                 enqueued_tx >>

HwRxDone == /\ pc["Driver"] = "HwRxDone"
            /\ IF enqueued_rx /\ drxa_flag /\ ~drxa_notif
                  THEN /\ drxa_flag' = FALSE
                       /\ drxa_notif' = TRUE
                  ELSE /\ TRUE
                       /\ UNCHANGED << drxa_flag, drxa_notif >>
            /\ in_irq' = FALSE
            /\ pc' = [pc EXCEPT !["Driver"] = "Notified"]
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                            dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                            drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                            hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                            hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                            irq_notif, to_send, notify_tx, enqueued, 
                            want_notify_client, booted, enqueued_tx, 
                            enqueued_rx, drv_i >>

Driver == RxProvide \/ RxProvideArm \/ RxProvideRecheck \/ TxProvide
             \/ TxProvideArm \/ TxProvideRecheck \/ Notified
             \/ TxReturnDrain \/ HwTxDone \/ RxReturnDrain \/ HwRxDone

Idle == /\ pc["Device"] = "Idle"
        /\ IF ~Empty(hwtx_head, hwtx_tail) /\ ~Full(hwtxu_head, hwtxu_tail)
              THEN /\ /\ hwtx_head' = (hwtx_head + 1) % (2 * CAP)
                      /\ hwtxu_tail' = (hwtxu_tail + 1) % (2 * CAP)
                   /\ pc' = [pc EXCEPT !["Device"] = "TxNotify"]
                   /\ UNCHANGED << hwrx_head, hwrxu_tail >>
              ELSE /\ IF ~Empty(hwrx_head, hwrx_tail) /\ ~Full(hwrxu_head, hwrxu_tail)
                         THEN /\ /\ hwrx_head' = (hwrx_head + 1) % (2 * CAP)
                                 /\ hwrxu_tail' = (hwrxu_tail + 1) % (2 * CAP)
                              /\ pc' = [pc EXCEPT !["Device"] = "RxNotify"]
                         ELSE /\ pc' = [pc EXCEPT !["Device"] = "TxNotify"]
                              /\ UNCHANGED << hwrx_head, hwrxu_tail >>
                   /\ UNCHANGED << hwtx_head, hwtxu_tail >>
        /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, ca_tail, 
                        ca_flag, ca_notif, dtxf_head, dtxf_tail, dtxf_flag, 
                        dtxf_notif, dtxa_head, dtxa_tail, dtxa_flag, 
                        dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                        drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                        drxa_notif, hwtx_tail, hwtxu_head, hwrx_tail, 
                        hwrxu_head, irq_notif, to_send, notify_tx, enqueued, 
                        want_notify_client, booted, in_irq, enqueued_tx, 
                        enqueued_rx, drv_i >>

TxNotify == /\ pc["Device"] = "TxNotify"
            /\ IF ~irq_notif
                  THEN /\ irq_notif' = TRUE
                  ELSE /\ TRUE
                       /\ UNCHANGED irq_notif
            /\ pc' = [pc EXCEPT !["Device"] = "Idle"]
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                            dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                            drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                            drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                            hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                            hwrxu_head, hwrxu_tail, to_send, notify_tx, 
                            enqueued, want_notify_client, booted, in_irq, 
                            enqueued_tx, enqueued_rx, drv_i >>

RxNotify == /\ pc["Device"] = "RxNotify"
            /\ IF ~irq_notif
                  THEN /\ irq_notif' = TRUE
                  ELSE /\ TRUE
                       /\ UNCHANGED irq_notif
            /\ pc' = [pc EXCEPT !["Device"] = "Idle"]
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                            dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                            drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                            drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                            hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                            hwrxu_head, hwrxu_tail, to_send, notify_tx, 
                            enqueued, want_notify_client, booted, in_irq, 
                            enqueued_tx, enqueued_rx, drv_i >>

Device == Idle \/ TxNotify \/ RxNotify

(* Allow infinite stuttering to prevent deadlock on termination. *)
Terminating == /\ \A self \in ProcSet: pc[self] = "Done"
               /\ UNCHANGED vars

Next == Client \/ VirtTx \/ Driver \/ Device
           \/ Terminating

Spec == Init /\ [][Next]_vars

Termination == <>(\A self \in ProcSet: pc[self] = "Done")

\* END TRANSLATION 
=============================================================================
