---------------------- MODULE echo_server_tx_2client ----------------------
(* Copyright 2026, Fiducia/ANU *)
(* SPDX-License-Identifier: BSD-2-Clause *)
(*
Two-client tx path, translated directly from ../uppaal/echo_server.xml at
N=2 (NOT extended from echo_server_tx.tla by hand-duplication, and NOT
derived from any Spin/NuSMV file -- see echo_server_tx.tla's header for why
that matters). Client is a genuine PlusCal `process ... \in {0,1}` template
(mirrors Uppaal's `Clients(const int[0,N-1] i) = Client(i)` instantiation),
not two hand-copied bodies. Tx_virt's provide direction does a real `cid`
sweep (matches Uppaal's `Tx_provide`/`Reprocess_tx_provide` cid loop, id18-
22); its return direction nondeterministically picks any client with spare
capacity (matches Uppaal's `select c : int[0,N-1]` self-loop, id10, guarded
by `Len(active[c])+Len(free[c]) < CAP`); its notify-clients step sweeps
both clients via `notify_idx` (matches `Maybe_notify_clients`, id14-16).
`Notified` nondeterministically consumes exactly one of the three possible
triggers (drv2tx, or either client's cli2tx[i]) when more than one is
pending, matching Uppaal's separate id8/id9 transitions -- not "clear
everything pending at once", which the single-client file's inherited
Client/Tx_virt design got away with only because at N=1 there's nothing
distinguishable to get wrong.

Driver and Device are IDENTICAL to echo_server_tx.tla's, unchanged --
they only ever see the shared driver-side pool and modelled hardware,
never a specific client, so nothing about them is N-dependent except the
shared pool's capacity (DCAP = N*CAP below, matching Uppaal's
active[drv_tx]/free[drv_tx].capacity = N*CAP). See that file's header for
the full design rationale (why the rx side is kept, why granularity
matches NuSMV/Spin turn-for-turn, etc.) -- not repeated here.

Naming: cf/ca are now functions from {0,1} to head/tail/flag/notif (Uppaal
free[tx_cli]/active[tx_cli] per client c); dtxf/dtxa/drxf/drxa/hw* are
still scalars (shared across clients, same as Driver/Device's own view).
*)
EXTENDS Integers

CAP == 2
N == 2
DCAP == N * CAP

(* --algorithm echo_server_tx_2client

variables
    cf_head = [i \in 0..N-1 |-> 0],
    cf_tail = [i \in 0..N-1 |-> CAP],
    cf_flag = [i \in 0..N-1 |-> TRUE],
    cf_notif = [i \in 0..N-1 |-> FALSE],
    ca_head = [i \in 0..N-1 |-> 0],
    ca_tail = [i \in 0..N-1 |-> 0],
    ca_flag = [i \in 0..N-1 |-> TRUE],
    ca_notif = [i \in 0..N-1 |-> FALSE],

    dtxf_head = 0, dtxf_tail = 0, dtxf_flag = TRUE, dtxf_notif = FALSE,
    dtxa_head = 0, dtxa_tail = 0, dtxa_flag = TRUE, dtxa_notif = FALSE,

    \* Never populated (no Rx_virt/Copy modelled) -- present for structural
    \* fidelity to the full Driver template, same reasoning as the
    \* single-client file.
    drxf_head = 0, drxf_tail = 0, drxf_flag = TRUE, drxf_notif = FALSE,
    drxa_head = 0, drxa_tail = 0, drxa_flag = TRUE, drxa_notif = FALSE,

    hwtx_head = 0, hwtx_tail = 0,
    hwtxu_head = 0, hwtxu_tail = 0,
    hwrx_head = 0, hwrx_tail = 0,
    hwrxu_head = 0, hwrxu_tail = 0,

    irq_notif = FALSE;

\* Client's own genesis seed (matches Uppaal's init_client() ->
\* initQ(free[tx_cli])): every client instance seeds its OWN free queue to
\* CAP at boot, independently -- Uppaal's init_client() runs once per
\* Client instance, unconditionally. Total genesis supply is therefore
\* N*CAP (one CAP-share per client, all seeded), not a single CAP shared
\* across the whole system -- confirmed against `Conserved` (an earlier
\* draft seeded only client 0, i.e. a genesis of CAP not N*CAP, and TLC's
\* very first computed state immediately violated `Conserved` as a result).

define
    Len(h, t, cap) == (t - h + 2 * cap) % (2 * cap)
    Empty(h, t, cap) == Len(h, t, cap) = 0
    Full(h, t, cap) == Len(h, t, cap) = cap

    \* Sanity check: total tx-path buffers stay conserved at N*CAP across
    \* every reachable state. Includes hw_tx/hw_tx_used, same reasoning as
    \* echo_server_tx.tla. TLA+ has no built-in sum-over-a-set operator, and
    \* N=2 is fixed in this file (not a generic N), so the per-client sum is
    \* just written out for both clients rather than via a recursive fold.
    ClientTotal(i) == Len(ca_head[i], ca_tail[i], CAP) + Len(cf_head[i], cf_tail[i], CAP)
    Conserved == ClientTotal(0) + ClientTotal(1)
                 + Len(dtxa_head, dtxa_tail, DCAP) + Len(dtxf_head, dtxf_tail, DCAP)
                 + Len(hwtx_head, hwtx_tail, CAP) + Len(hwtxu_head, hwtxu_tail, CAP)
                 = N * CAP
end define;

\* Mirrors Uppaal's Client(c) template, one process per client -- not two
\* hand-duplicated bodies.
\* Note: `\in {0, 1}` (an explicit set), not `\in 0..N-1` (an integer
\* interval) -- TLC's optimized interval-membership check errors out when
\* asked to test a non-integer (e.g. "VirtTx") against an `a..b` range,
\* which happens here because ProcSet mixes this process's integer
\* identities with the other processes' string identities. An explicit
\* finite set doesn't hit that fast path and just returns FALSE for a
\* type-mismatched element, as expected.
process Client \in {0, 1}
variables to_send = 0, notify_tx = FALSE;
begin
Wait:
    await ~Empty(cf_head[self], cf_tail[self], CAP) \/ cf_notif[self];
    cf_notif[self] := FALSE;
    either
        to_send := 1;
    or
        to_send := 2;
    end either;
Drain:
    if ~Empty(cf_head[self], cf_tail[self], CAP) /\ to_send > 0 then
        cf_head[self] := (cf_head[self] + 1) % (2 * CAP) ||
        ca_tail[self] := (ca_tail[self] + 1) % (2 * CAP);
        to_send := to_send - 1;
        notify_tx := TRUE;
        goto Drain;
    end if;
ArmSet:
    cf_flag[self] := Empty(cf_head[self], cf_tail[self], CAP) /\ to_send > 0;
ArmRecheck:
    if ~Empty(cf_head[self], cf_tail[self], CAP) /\ to_send > 0 then
        cf_flag[self] := FALSE;
        goto Drain;
    end if;
Notify:
    if notify_tx /\ ca_flag[self] /\ ~ca_notif[self] then
        notify_tx := FALSE;
        ca_flag[self] := FALSE;
        ca_notif[self] := TRUE;
    end if;
    goto Wait;
end process;

\* VirtTx (Uppaal Tx_virt), genuinely N-parametric: TxProvide's cid sweep,
\* TxReturn's capacity-guarded client pick, MaybeNotifyClients' notify_idx
\* sweep.
\*
\* Process identity is the integer 2 (not the string "VirtTx" the
\* single-client file uses) -- TLC cannot fingerprint a ProcSet that mixes
\* integers (Client's {0,1}) and strings in the same run, erroring on both
\* "x \in a..b" checks and later on plain equality checks against a
\* heterogeneous set. Since VirtTx/Driver/Device never use `self` as data
\* (only Client does, for array indexing), giving them distinct integers
\* instead is a purely cosmetic change to trace-output labels (pc[2] where
\* pc["VirtTx"] would read better), not a semantic one.
process VirtTx = 2
variables cid = 0, enqueued = FALSE,
          notify_clients = [i \in 0..N-1 |-> FALSE], notify_idx = 0;
begin
TxProvide:
    if ~Empty(ca_head[cid], ca_tail[cid], CAP) then
        ca_head[cid] := (ca_head[cid] + 1) % (2 * CAP) ||
        dtxa_tail := (dtxa_tail + 1) % (2 * DCAP);
        enqueued := TRUE;
        goto TxProvide;
    end if;
TxProvideArm:
    ca_flag[cid] := TRUE;
TxProvideRecheck:
    if ~Empty(ca_head[cid], ca_tail[cid], CAP) then
        ca_flag[cid] := FALSE;
        goto TxProvide;
    elsif cid < N - 1 then
        cid := cid + 1;
        goto TxProvide;
    else
        goto MaybeNotifyDrv;
    end if;
MaybeNotifyDrv:
    if enqueued /\ dtxa_flag /\ ~dtxa_notif then
        dtxa_flag := FALSE;
        dtxa_notif := TRUE;
    end if;
Notified:
    await dtxf_notif \/ (\E i \in 0..N-1 : ca_notif[i]);
    either
        await dtxf_notif;
        dtxf_notif := FALSE;
    or
        with i \in {j \in 0..N-1 : ca_notif[j]} do
            ca_notif[i] := FALSE;
        end with;
    end either;
    notify_clients := [i \in 0..N-1 |-> FALSE];
    notify_idx := 0;
TxReturn:
    \* Uppaal id10: select c with spare capacity, guard
    \* !isEmpty(free[drv_tx]) && Len(active[c])+Len(free[c]) < CAP.
    if ~Empty(dtxf_head, dtxf_tail, DCAP)
       /\ (\E c \in 0..N-1 : (Len(ca_head[c], ca_tail[c], CAP) + Len(cf_head[c], cf_tail[c], CAP)) < CAP) then
        with c \in {cc \in 0..N-1 : (Len(ca_head[cc], ca_tail[cc], CAP) + Len(cf_head[cc], cf_tail[cc], CAP)) < CAP} do
            dtxf_head := (dtxf_head + 1) % (2 * DCAP) ||
            cf_tail[c] := (cf_tail[c] + 1) % (2 * CAP);
            notify_clients[c] := TRUE;
        end with;
        goto TxReturn;
    end if;
TxReturnArm:
    dtxf_flag := TRUE;
TxReturnRecheck:
    if ~Empty(dtxf_head, dtxf_tail, DCAP) then
        dtxf_flag := FALSE;
        goto TxReturn;
    end if;
MaybeNotifyClients:
    if notify_idx < N then
        if notify_clients[notify_idx] /\ cf_flag[notify_idx] /\ ~cf_notif[notify_idx] then
            cf_flag[notify_idx] := FALSE;
            cf_notif[notify_idx] := TRUE;
        end if;
        notify_idx := notify_idx + 1;
        goto MaybeNotifyClients;
    else
        cid := 0;
        enqueued := FALSE;
        goto TxProvide;
    end if;
end process;

\* Driver (Uppaal Driver) -- identical design to echo_server_tx.tla, just
\* against the N*CAP-capacity shared pool (DCAP). See that file's header
\* for the full rationale (why the rx side is kept, tx_return()/rx_return()
\* bounded-batch translation, etc.).
process Driver = 3
variables booted = FALSE, in_irq = FALSE, enqueued_tx = FALSE, enqueued_rx = FALSE,
          drv_i = 0;
begin
RxProvide:
    if ~Empty(drxf_head, drxf_tail, CAP) /\ ~Full(hwrx_head, hwrx_tail, CAP) then
        drxf_head := (drxf_head + 1) % (2 * CAP) ||
        hwrx_tail := (hwrx_tail + 1) % (2 * CAP);
        goto RxProvide;
    end if;
RxProvideArm:
    drxf_flag := TRUE;
RxProvideRecheck:
    if ~Empty(drxf_head, drxf_tail, CAP) /\ ~Full(hwrx_head, hwrx_tail, CAP) then
        drxf_flag := FALSE;
        goto RxProvide;
    elsif booted then
        goto Notified;
    else
        booted := TRUE;
        goto TxProvide;
    end if;
TxProvide:
    if ~Empty(dtxa_head, dtxa_tail, DCAP) /\ ~Full(hwtx_head, hwtx_tail, CAP) then
        dtxa_head := (dtxa_head + 1) % (2 * DCAP) ||
        hwtx_tail := (hwtx_tail + 1) % (2 * CAP);
        goto TxProvide;
    end if;
TxProvideArm:
    dtxa_flag := TRUE;
TxProvideRecheck:
    if ~Empty(dtxa_head, dtxa_tail, DCAP) /\ ~Full(hwtx_head, hwtx_tail, CAP) then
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
TxReturnDrain:
    if drv_i < CAP then
        if ~Empty(hwtxu_head, hwtxu_tail, CAP) then
            hwtxu_head := (hwtxu_head + 1) % (2 * CAP) ||
            dtxf_tail := (dtxf_tail + 1) % (2 * DCAP);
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
RxReturnDrain:
    if drv_i < CAP then
        if ~Empty(hwrxu_head, hwrxu_tail, CAP) then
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

\* Device (Uppaal Device) -- identical to echo_server_tx.tla.
process Device = 4
begin
Idle:
    if ~Empty(hwtx_head, hwtx_tail, CAP) /\ ~Full(hwtxu_head, hwtxu_tail, CAP) then
        hwtx_head := (hwtx_head + 1) % (2 * CAP) ||
        hwtxu_tail := (hwtxu_tail + 1) % (2 * CAP);
        goto TxNotify;
    elsif ~Empty(hwrx_head, hwrx_tail, CAP) /\ ~Full(hwrxu_head, hwrxu_tail, CAP) then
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
\* BEGIN TRANSLATION (chksum(pcal) = "768d87f4" /\ chksum(tla) = "d5a86d6d")
\* Label TxProvide of process VirtTx at line 156 col 5 changed to TxProvide_
\* Label TxProvideArm of process VirtTx at line 163 col 5 changed to TxProvideArm_
\* Label TxProvideRecheck of process VirtTx at line 165 col 5 changed to TxProvideRecheck_
\* Label Notified of process VirtTx at line 180 col 5 changed to Notified_
VARIABLES cf_head, cf_tail, cf_flag, cf_notif, ca_head, ca_tail, ca_flag, 
          ca_notif, dtxf_head, dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
          dtxa_tail, dtxa_flag, dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
          drxf_notif, drxa_head, drxa_tail, drxa_flag, drxa_notif, hwtx_head, 
          hwtx_tail, hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
          hwrxu_tail, irq_notif, pc

(* define statement *)
Len(h, t, cap) == (t - h + 2 * cap) % (2 * cap)
Empty(h, t, cap) == Len(h, t, cap) = 0
Full(h, t, cap) == Len(h, t, cap) = cap






ClientTotal(i) == Len(ca_head[i], ca_tail[i], CAP) + Len(cf_head[i], cf_tail[i], CAP)
Conserved == ClientTotal(0) + ClientTotal(1)
             + Len(dtxa_head, dtxa_tail, DCAP) + Len(dtxf_head, dtxf_tail, DCAP)
             + Len(hwtx_head, hwtx_tail, CAP) + Len(hwtxu_head, hwtxu_tail, CAP)
             = N * CAP

VARIABLES to_send, notify_tx, cid, enqueued, notify_clients, notify_idx, 
          booted, in_irq, enqueued_tx, enqueued_rx, drv_i

vars == << cf_head, cf_tail, cf_flag, cf_notif, ca_head, ca_tail, ca_flag, 
           ca_notif, dtxf_head, dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
           dtxa_tail, dtxa_flag, dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
           drxf_notif, drxa_head, drxa_tail, drxa_flag, drxa_notif, hwtx_head, 
           hwtx_tail, hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
           hwrxu_head, hwrxu_tail, irq_notif, pc, to_send, notify_tx, cid, 
           enqueued, notify_clients, notify_idx, booted, in_irq, enqueued_tx, 
           enqueued_rx, drv_i >>

ProcSet == ({0, 1}) \cup {2} \cup {3} \cup {4}

Init == (* Global variables *)
        /\ cf_head = [i \in 0..N-1 |-> 0]
        /\ cf_tail = [i \in 0..N-1 |-> CAP]
        /\ cf_flag = [i \in 0..N-1 |-> TRUE]
        /\ cf_notif = [i \in 0..N-1 |-> FALSE]
        /\ ca_head = [i \in 0..N-1 |-> 0]
        /\ ca_tail = [i \in 0..N-1 |-> 0]
        /\ ca_flag = [i \in 0..N-1 |-> TRUE]
        /\ ca_notif = [i \in 0..N-1 |-> FALSE]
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
        /\ to_send = [self \in {0, 1} |-> 0]
        /\ notify_tx = [self \in {0, 1} |-> FALSE]
        (* Process VirtTx *)
        /\ cid = 0
        /\ enqueued = FALSE
        /\ notify_clients = [i \in 0..N-1 |-> FALSE]
        /\ notify_idx = 0
        (* Process Driver *)
        /\ booted = FALSE
        /\ in_irq = FALSE
        /\ enqueued_tx = FALSE
        /\ enqueued_rx = FALSE
        /\ drv_i = 0
        /\ pc = [self \in ProcSet |-> CASE self \in {0, 1} -> "Wait"
                                        [] self = 2 -> "TxProvide_"
                                        [] self = 3 -> "RxProvide"
                                        [] self = 4 -> "Idle"]

Wait(self) == /\ pc[self] = "Wait"
              /\ ~Empty(cf_head[self], cf_tail[self], CAP) \/ cf_notif[self]
              /\ cf_notif' = [cf_notif EXCEPT ![self] = FALSE]
              /\ \/ /\ to_send' = [to_send EXCEPT ![self] = 1]
                 \/ /\ to_send' = [to_send EXCEPT ![self] = 2]
              /\ pc' = [pc EXCEPT ![self] = "Drain"]
              /\ UNCHANGED << cf_head, cf_tail, cf_flag, ca_head, ca_tail, 
                              ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                              dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                              dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                              drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                              drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                              hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                              hwrxu_head, hwrxu_tail, irq_notif, notify_tx, 
                              cid, enqueued, notify_clients, notify_idx, 
                              booted, in_irq, enqueued_tx, enqueued_rx, drv_i >>

Drain(self) == /\ pc[self] = "Drain"
               /\ IF ~Empty(cf_head[self], cf_tail[self], CAP) /\ to_send[self] > 0
                     THEN /\ /\ ca_tail' = [ca_tail EXCEPT ![self] = (ca_tail[self] + 1) % (2 * CAP)]
                             /\ cf_head' = [cf_head EXCEPT ![self] = (cf_head[self] + 1) % (2 * CAP)]
                          /\ to_send' = [to_send EXCEPT ![self] = to_send[self] - 1]
                          /\ notify_tx' = [notify_tx EXCEPT ![self] = TRUE]
                          /\ pc' = [pc EXCEPT ![self] = "Drain"]
                     ELSE /\ pc' = [pc EXCEPT ![self] = "ArmSet"]
                          /\ UNCHANGED << cf_head, ca_tail, to_send, notify_tx >>
               /\ UNCHANGED << cf_tail, cf_flag, cf_notif, ca_head, ca_flag, 
                               ca_notif, dtxf_head, dtxf_tail, dtxf_flag, 
                               dtxf_notif, dtxa_head, dtxa_tail, dtxa_flag, 
                               dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                               drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                               drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                               hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                               hwrxu_tail, irq_notif, cid, enqueued, 
                               notify_clients, notify_idx, booted, in_irq, 
                               enqueued_tx, enqueued_rx, drv_i >>

ArmSet(self) == /\ pc[self] = "ArmSet"
                /\ cf_flag' = [cf_flag EXCEPT ![self] = Empty(cf_head[self], cf_tail[self], CAP) /\ to_send[self] > 0]
                /\ pc' = [pc EXCEPT ![self] = "ArmRecheck"]
                /\ UNCHANGED << cf_head, cf_tail, cf_notif, ca_head, ca_tail, 
                                ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                                dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                                dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                                drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                                drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                                hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                notify_tx, cid, enqueued, notify_clients, 
                                notify_idx, booted, in_irq, enqueued_tx, 
                                enqueued_rx, drv_i >>

ArmRecheck(self) == /\ pc[self] = "ArmRecheck"
                    /\ IF ~Empty(cf_head[self], cf_tail[self], CAP) /\ to_send[self] > 0
                          THEN /\ cf_flag' = [cf_flag EXCEPT ![self] = FALSE]
                               /\ pc' = [pc EXCEPT ![self] = "Drain"]
                          ELSE /\ pc' = [pc EXCEPT ![self] = "Notify"]
                               /\ UNCHANGED cf_flag
                    /\ UNCHANGED << cf_head, cf_tail, cf_notif, ca_head, 
                                    ca_tail, ca_flag, ca_notif, dtxf_head, 
                                    dtxf_tail, dtxf_flag, dtxf_notif, 
                                    dtxa_head, dtxa_tail, dtxa_flag, 
                                    dtxa_notif, drxf_head, drxf_tail, 
                                    drxf_flag, drxf_notif, drxa_head, 
                                    drxa_tail, drxa_flag, drxa_notif, 
                                    hwtx_head, hwtx_tail, hwtxu_head, 
                                    hwtxu_tail, hwrx_head, hwrx_tail, 
                                    hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                    notify_tx, cid, enqueued, notify_clients, 
                                    notify_idx, booted, in_irq, enqueued_tx, 
                                    enqueued_rx, drv_i >>

Notify(self) == /\ pc[self] = "Notify"
                /\ IF notify_tx[self] /\ ca_flag[self] /\ ~ca_notif[self]
                      THEN /\ notify_tx' = [notify_tx EXCEPT ![self] = FALSE]
                           /\ ca_flag' = [ca_flag EXCEPT ![self] = FALSE]
                           /\ ca_notif' = [ca_notif EXCEPT ![self] = TRUE]
                      ELSE /\ TRUE
                           /\ UNCHANGED << ca_flag, ca_notif, notify_tx >>
                /\ pc' = [pc EXCEPT ![self] = "Wait"]
                /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                ca_tail, dtxf_head, dtxf_tail, dtxf_flag, 
                                dtxf_notif, dtxa_head, dtxa_tail, dtxa_flag, 
                                dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                                drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                                drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                                hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                                hwrxu_tail, irq_notif, to_send, cid, enqueued, 
                                notify_clients, notify_idx, booted, in_irq, 
                                enqueued_tx, enqueued_rx, drv_i >>

Client(self) == Wait(self) \/ Drain(self) \/ ArmSet(self)
                   \/ ArmRecheck(self) \/ Notify(self)

TxProvide_ == /\ pc[2] = "TxProvide_"
              /\ IF ~Empty(ca_head[cid], ca_tail[cid], CAP)
                    THEN /\ /\ ca_head' = [ca_head EXCEPT ![cid] = (ca_head[cid] + 1) % (2 * CAP)]
                            /\ dtxa_tail' = (dtxa_tail + 1) % (2 * DCAP)
                         /\ enqueued' = TRUE
                         /\ pc' = [pc EXCEPT ![2] = "TxProvide_"]
                    ELSE /\ pc' = [pc EXCEPT ![2] = "TxProvideArm_"]
                         /\ UNCHANGED << ca_head, dtxa_tail, enqueued >>
              /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_tail, 
                              ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                              dtxf_flag, dtxf_notif, dtxa_head, dtxa_flag, 
                              dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                              drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                              drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                              hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                              hwrxu_tail, irq_notif, to_send, notify_tx, cid, 
                              notify_clients, notify_idx, booted, in_irq, 
                              enqueued_tx, enqueued_rx, drv_i >>

TxProvideArm_ == /\ pc[2] = "TxProvideArm_"
                 /\ ca_flag' = [ca_flag EXCEPT ![cid] = TRUE]
                 /\ pc' = [pc EXCEPT ![2] = "TxProvideRecheck_"]
                 /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                 ca_tail, ca_notif, dtxf_head, dtxf_tail, 
                                 dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                                 dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                                 drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                                 drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                 hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                                 hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                 notify_tx, cid, enqueued, notify_clients, 
                                 notify_idx, booted, in_irq, enqueued_tx, 
                                 enqueued_rx, drv_i >>

TxProvideRecheck_ == /\ pc[2] = "TxProvideRecheck_"
                     /\ IF ~Empty(ca_head[cid], ca_tail[cid], CAP)
                           THEN /\ ca_flag' = [ca_flag EXCEPT ![cid] = FALSE]
                                /\ pc' = [pc EXCEPT ![2] = "TxProvide_"]
                                /\ cid' = cid
                           ELSE /\ IF cid < N - 1
                                      THEN /\ cid' = cid + 1
                                           /\ pc' = [pc EXCEPT ![2] = "TxProvide_"]
                                      ELSE /\ pc' = [pc EXCEPT ![2] = "MaybeNotifyDrv"]
                                           /\ cid' = cid
                                /\ UNCHANGED ca_flag
                     /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, 
                                     ca_head, ca_tail, ca_notif, dtxf_head, 
                                     dtxf_tail, dtxf_flag, dtxf_notif, 
                                     dtxa_head, dtxa_tail, dtxa_flag, 
                                     dtxa_notif, drxf_head, drxf_tail, 
                                     drxf_flag, drxf_notif, drxa_head, 
                                     drxa_tail, drxa_flag, drxa_notif, 
                                     hwtx_head, hwtx_tail, hwtxu_head, 
                                     hwtxu_tail, hwrx_head, hwrx_tail, 
                                     hwrxu_head, hwrxu_tail, irq_notif, 
                                     to_send, notify_tx, enqueued, 
                                     notify_clients, notify_idx, booted, 
                                     in_irq, enqueued_tx, enqueued_rx, drv_i >>

MaybeNotifyDrv == /\ pc[2] = "MaybeNotifyDrv"
                  /\ IF enqueued /\ dtxa_flag /\ ~dtxa_notif
                        THEN /\ dtxa_flag' = FALSE
                             /\ dtxa_notif' = TRUE
                        ELSE /\ TRUE
                             /\ UNCHANGED << dtxa_flag, dtxa_notif >>
                  /\ pc' = [pc EXCEPT ![2] = "Notified_"]
                  /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                  ca_tail, ca_flag, ca_notif, dtxf_head, 
                                  dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
                                  dtxa_tail, drxf_head, drxf_tail, drxf_flag, 
                                  drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                                  drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                                  hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                                  hwrxu_tail, irq_notif, to_send, notify_tx, 
                                  cid, enqueued, notify_clients, notify_idx, 
                                  booted, in_irq, enqueued_tx, enqueued_rx, 
                                  drv_i >>

Notified_ == /\ pc[2] = "Notified_"
             /\ dtxf_notif \/ (\E i \in 0..N-1 : ca_notif[i])
             /\ \/ /\ dtxf_notif
                   /\ dtxf_notif' = FALSE
                   /\ UNCHANGED ca_notif
                \/ /\ \E i \in {j \in 0..N-1 : ca_notif[j]}:
                        ca_notif' = [ca_notif EXCEPT ![i] = FALSE]
                   /\ UNCHANGED dtxf_notif
             /\ notify_clients' = [i \in 0..N-1 |-> FALSE]
             /\ notify_idx' = 0
             /\ pc' = [pc EXCEPT ![2] = "TxReturn"]
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, dtxf_head, dtxf_tail, dtxf_flag, 
                             dtxa_head, dtxa_tail, dtxa_flag, dtxa_notif, 
                             drxf_head, drxf_tail, drxf_flag, drxf_notif, 
                             drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                             hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                             hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                             irq_notif, to_send, notify_tx, cid, enqueued, 
                             booted, in_irq, enqueued_tx, enqueued_rx, drv_i >>

TxReturn == /\ pc[2] = "TxReturn"
            /\ IF ~Empty(dtxf_head, dtxf_tail, DCAP)
                  /\ (\E c \in 0..N-1 : (Len(ca_head[c], ca_tail[c], CAP) + Len(cf_head[c], cf_tail[c], CAP)) < CAP)
                  THEN /\ \E c \in {cc \in 0..N-1 : (Len(ca_head[cc], ca_tail[cc], CAP) + Len(cf_head[cc], cf_tail[cc], CAP)) < CAP}:
                            /\ /\ cf_tail' = [cf_tail EXCEPT ![c] = (cf_tail[c] + 1) % (2 * CAP)]
                               /\ dtxf_head' = (dtxf_head + 1) % (2 * DCAP)
                            /\ notify_clients' = [notify_clients EXCEPT ![c] = TRUE]
                       /\ pc' = [pc EXCEPT ![2] = "TxReturn"]
                  ELSE /\ pc' = [pc EXCEPT ![2] = "TxReturnArm"]
                       /\ UNCHANGED << cf_tail, dtxf_head, notify_clients >>
            /\ UNCHANGED << cf_head, cf_flag, cf_notif, ca_head, ca_tail, 
                            ca_flag, ca_notif, dtxf_tail, dtxf_flag, 
                            dtxf_notif, dtxa_head, dtxa_tail, dtxa_flag, 
                            dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                            drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                            drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                            hwtxu_tail, hwrx_head, hwrx_tail, hwrxu_head, 
                            hwrxu_tail, irq_notif, to_send, notify_tx, cid, 
                            enqueued, notify_idx, booted, in_irq, enqueued_tx, 
                            enqueued_rx, drv_i >>

TxReturnArm == /\ pc[2] = "TxReturnArm"
               /\ dtxf_flag' = TRUE
               /\ pc' = [pc EXCEPT ![2] = "TxReturnRecheck"]
               /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                               ca_tail, ca_flag, ca_notif, dtxf_head, 
                               dtxf_tail, dtxf_notif, dtxa_head, dtxa_tail, 
                               dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                               drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                               drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                               hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                               hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                               notify_tx, cid, enqueued, notify_clients, 
                               notify_idx, booted, in_irq, enqueued_tx, 
                               enqueued_rx, drv_i >>

TxReturnRecheck == /\ pc[2] = "TxReturnRecheck"
                   /\ IF ~Empty(dtxf_head, dtxf_tail, DCAP)
                         THEN /\ dtxf_flag' = FALSE
                              /\ pc' = [pc EXCEPT ![2] = "TxReturn"]
                         ELSE /\ pc' = [pc EXCEPT ![2] = "MaybeNotifyClients"]
                              /\ UNCHANGED dtxf_flag
                   /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, 
                                   ca_head, ca_tail, ca_flag, ca_notif, 
                                   dtxf_head, dtxf_tail, dtxf_notif, dtxa_head, 
                                   dtxa_tail, dtxa_flag, dtxa_notif, drxf_head, 
                                   drxf_tail, drxf_flag, drxf_notif, drxa_head, 
                                   drxa_tail, drxa_flag, drxa_notif, hwtx_head, 
                                   hwtx_tail, hwtxu_head, hwtxu_tail, 
                                   hwrx_head, hwrx_tail, hwrxu_head, 
                                   hwrxu_tail, irq_notif, to_send, notify_tx, 
                                   cid, enqueued, notify_clients, notify_idx, 
                                   booted, in_irq, enqueued_tx, enqueued_rx, 
                                   drv_i >>

MaybeNotifyClients == /\ pc[2] = "MaybeNotifyClients"
                      /\ IF notify_idx < N
                            THEN /\ IF notify_clients[notify_idx] /\ cf_flag[notify_idx] /\ ~cf_notif[notify_idx]
                                       THEN /\ cf_flag' = [cf_flag EXCEPT ![notify_idx] = FALSE]
                                            /\ cf_notif' = [cf_notif EXCEPT ![notify_idx] = TRUE]
                                       ELSE /\ TRUE
                                            /\ UNCHANGED << cf_flag, cf_notif >>
                                 /\ notify_idx' = notify_idx + 1
                                 /\ pc' = [pc EXCEPT ![2] = "MaybeNotifyClients"]
                                 /\ UNCHANGED << cid, enqueued >>
                            ELSE /\ cid' = 0
                                 /\ enqueued' = FALSE
                                 /\ pc' = [pc EXCEPT ![2] = "TxProvide_"]
                                 /\ UNCHANGED << cf_flag, cf_notif, notify_idx >>
                      /\ UNCHANGED << cf_head, cf_tail, ca_head, ca_tail, 
                                      ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                                      dtxf_flag, dtxf_notif, dtxa_head, 
                                      dtxa_tail, dtxa_flag, dtxa_notif, 
                                      drxf_head, drxf_tail, drxf_flag, 
                                      drxf_notif, drxa_head, drxa_tail, 
                                      drxa_flag, drxa_notif, hwtx_head, 
                                      hwtx_tail, hwtxu_head, hwtxu_tail, 
                                      hwrx_head, hwrx_tail, hwrxu_head, 
                                      hwrxu_tail, irq_notif, to_send, 
                                      notify_tx, notify_clients, booted, 
                                      in_irq, enqueued_tx, enqueued_rx, drv_i >>

VirtTx == TxProvide_ \/ TxProvideArm_ \/ TxProvideRecheck_
             \/ MaybeNotifyDrv \/ Notified_ \/ TxReturn \/ TxReturnArm
             \/ TxReturnRecheck \/ MaybeNotifyClients

RxProvide == /\ pc[3] = "RxProvide"
             /\ IF ~Empty(drxf_head, drxf_tail, CAP) /\ ~Full(hwrx_head, hwrx_tail, CAP)
                   THEN /\ /\ drxf_head' = (drxf_head + 1) % (2 * CAP)
                           /\ hwrx_tail' = (hwrx_tail + 1) % (2 * CAP)
                        /\ pc' = [pc EXCEPT ![3] = "RxProvide"]
                   ELSE /\ pc' = [pc EXCEPT ![3] = "RxProvideArm"]
                        /\ UNCHANGED << drxf_head, hwrx_tail >>
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                             dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                             dtxa_flag, dtxa_notif, drxf_tail, drxf_flag, 
                             drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                             drxa_notif, hwtx_head, hwtx_tail, hwtxu_head, 
                             hwtxu_tail, hwrx_head, hwrxu_head, hwrxu_tail, 
                             irq_notif, to_send, notify_tx, cid, enqueued, 
                             notify_clients, notify_idx, booted, in_irq, 
                             enqueued_tx, enqueued_rx, drv_i >>

RxProvideArm == /\ pc[3] = "RxProvideArm"
                /\ drxf_flag' = TRUE
                /\ pc' = [pc EXCEPT ![3] = "RxProvideRecheck"]
                /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                ca_tail, ca_flag, ca_notif, dtxf_head, 
                                dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
                                dtxa_tail, dtxa_flag, dtxa_notif, drxf_head, 
                                drxf_tail, drxf_notif, drxa_head, drxa_tail, 
                                drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                                hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                notify_tx, cid, enqueued, notify_clients, 
                                notify_idx, booted, in_irq, enqueued_tx, 
                                enqueued_rx, drv_i >>

RxProvideRecheck == /\ pc[3] = "RxProvideRecheck"
                    /\ IF ~Empty(drxf_head, drxf_tail, CAP) /\ ~Full(hwrx_head, hwrx_tail, CAP)
                          THEN /\ drxf_flag' = FALSE
                               /\ pc' = [pc EXCEPT ![3] = "RxProvide"]
                               /\ UNCHANGED booted
                          ELSE /\ IF booted
                                     THEN /\ pc' = [pc EXCEPT ![3] = "Notified"]
                                          /\ UNCHANGED booted
                                     ELSE /\ booted' = TRUE
                                          /\ pc' = [pc EXCEPT ![3] = "TxProvide"]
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
                                    notify_tx, cid, enqueued, notify_clients, 
                                    notify_idx, in_irq, enqueued_tx, 
                                    enqueued_rx, drv_i >>

TxProvide == /\ pc[3] = "TxProvide"
             /\ IF ~Empty(dtxa_head, dtxa_tail, DCAP) /\ ~Full(hwtx_head, hwtx_tail, CAP)
                   THEN /\ /\ dtxa_head' = (dtxa_head + 1) % (2 * DCAP)
                           /\ hwtx_tail' = (hwtx_tail + 1) % (2 * CAP)
                        /\ pc' = [pc EXCEPT ![3] = "TxProvide"]
                   ELSE /\ pc' = [pc EXCEPT ![3] = "TxProvideArm"]
                        /\ UNCHANGED << dtxa_head, hwtx_tail >>
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                             dtxf_flag, dtxf_notif, dtxa_tail, dtxa_flag, 
                             dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                             drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                             drxa_notif, hwtx_head, hwtxu_head, hwtxu_tail, 
                             hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                             irq_notif, to_send, notify_tx, cid, enqueued, 
                             notify_clients, notify_idx, booted, in_irq, 
                             enqueued_tx, enqueued_rx, drv_i >>

TxProvideArm == /\ pc[3] = "TxProvideArm"
                /\ dtxa_flag' = TRUE
                /\ pc' = [pc EXCEPT ![3] = "TxProvideRecheck"]
                /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                ca_tail, ca_flag, ca_notif, dtxf_head, 
                                dtxf_tail, dtxf_flag, dtxf_notif, dtxa_head, 
                                dtxa_tail, dtxa_notif, drxf_head, drxf_tail, 
                                drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                                drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                                hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                                hwrxu_head, hwrxu_tail, irq_notif, to_send, 
                                notify_tx, cid, enqueued, notify_clients, 
                                notify_idx, booted, in_irq, enqueued_tx, 
                                enqueued_rx, drv_i >>

TxProvideRecheck == /\ pc[3] = "TxProvideRecheck"
                    /\ IF ~Empty(dtxa_head, dtxa_tail, DCAP) /\ ~Full(hwtx_head, hwtx_tail, CAP)
                          THEN /\ dtxa_flag' = FALSE
                               /\ pc' = [pc EXCEPT ![3] = "TxProvide"]
                               /\ UNCHANGED << enqueued_rx, drv_i >>
                          ELSE /\ IF ~in_irq
                                     THEN /\ pc' = [pc EXCEPT ![3] = "Notified"]
                                          /\ UNCHANGED << enqueued_rx, drv_i >>
                                     ELSE /\ enqueued_rx' = FALSE
                                          /\ drv_i' = 0
                                          /\ pc' = [pc EXCEPT ![3] = "RxReturnDrain"]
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
                                    notify_tx, cid, enqueued, notify_clients, 
                                    notify_idx, booted, in_irq, enqueued_tx >>

Notified == /\ pc[3] = "Notified"
            /\ IF dtxa_notif
                  THEN /\ dtxa_notif' = FALSE
                       /\ pc' = [pc EXCEPT ![3] = "TxProvide"]
                       /\ UNCHANGED << drxf_notif, irq_notif, in_irq, 
                                       enqueued_tx, drv_i >>
                  ELSE /\ IF drxf_notif
                             THEN /\ drxf_notif' = FALSE
                                  /\ pc' = [pc EXCEPT ![3] = "RxProvide"]
                                  /\ UNCHANGED << irq_notif, in_irq, 
                                                  enqueued_tx, drv_i >>
                             ELSE /\ irq_notif
                                  /\ irq_notif' = FALSE
                                  /\ enqueued_tx' = FALSE
                                  /\ in_irq' = TRUE
                                  /\ drv_i' = 0
                                  /\ pc' = [pc EXCEPT ![3] = "TxReturnDrain"]
                                  /\ UNCHANGED drxf_notif
                       /\ UNCHANGED dtxa_notif
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                            dtxa_flag, drxf_head, drxf_tail, drxf_flag, 
                            drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                            hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                            hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                            to_send, notify_tx, cid, enqueued, notify_clients, 
                            notify_idx, booted, enqueued_rx >>

TxReturnDrain == /\ pc[3] = "TxReturnDrain"
                 /\ IF drv_i < CAP
                       THEN /\ IF ~Empty(hwtxu_head, hwtxu_tail, CAP)
                                  THEN /\ /\ dtxf_tail' = (dtxf_tail + 1) % (2 * DCAP)
                                          /\ hwtxu_head' = (hwtxu_head + 1) % (2 * CAP)
                                       /\ enqueued_tx' = TRUE
                                  ELSE /\ TRUE
                                       /\ UNCHANGED << dtxf_tail, hwtxu_head, 
                                                       enqueued_tx >>
                            /\ drv_i' = drv_i + 1
                            /\ pc' = [pc EXCEPT ![3] = "TxReturnDrain"]
                       ELSE /\ pc' = [pc EXCEPT ![3] = "HwTxDone"]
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
                                 cid, enqueued, notify_clients, notify_idx, 
                                 booted, in_irq, enqueued_rx >>

HwTxDone == /\ pc[3] = "HwTxDone"
            /\ IF enqueued_tx /\ dtxf_flag /\ ~dtxf_notif
                  THEN /\ dtxf_flag' = FALSE
                       /\ dtxf_notif' = TRUE
                  ELSE /\ TRUE
                       /\ UNCHANGED << dtxf_flag, dtxf_notif >>
            /\ pc' = [pc EXCEPT ![3] = "TxProvide"]
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxa_head, dtxa_tail, dtxa_flag, dtxa_notif, 
                            drxf_head, drxf_tail, drxf_flag, drxf_notif, 
                            drxa_head, drxa_tail, drxa_flag, drxa_notif, 
                            hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                            hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                            irq_notif, to_send, notify_tx, cid, enqueued, 
                            notify_clients, notify_idx, booted, in_irq, 
                            enqueued_tx, enqueued_rx, drv_i >>

RxReturnDrain == /\ pc[3] = "RxReturnDrain"
                 /\ IF drv_i < CAP
                       THEN /\ IF ~Empty(hwrxu_head, hwrxu_tail, CAP)
                                  THEN /\ /\ drxa_tail' = (drxa_tail + 1) % (2 * CAP)
                                          /\ hwrxu_head' = (hwrxu_head + 1) % (2 * CAP)
                                       /\ enqueued_rx' = TRUE
                                  ELSE /\ TRUE
                                       /\ UNCHANGED << drxa_tail, hwrxu_head, 
                                                       enqueued_rx >>
                            /\ drv_i' = drv_i + 1
                            /\ pc' = [pc EXCEPT ![3] = "RxReturnDrain"]
                       ELSE /\ pc' = [pc EXCEPT ![3] = "HwRxDone"]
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
                                 cid, enqueued, notify_clients, notify_idx, 
                                 booted, in_irq, enqueued_tx >>

HwRxDone == /\ pc[3] = "HwRxDone"
            /\ IF enqueued_rx /\ drxa_flag /\ ~drxa_notif
                  THEN /\ drxa_flag' = FALSE
                       /\ drxa_notif' = TRUE
                  ELSE /\ TRUE
                       /\ UNCHANGED << drxa_flag, drxa_notif >>
            /\ in_irq' = FALSE
            /\ pc' = [pc EXCEPT ![3] = "Notified"]
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                            dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                            drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                            hwtx_head, hwtx_tail, hwtxu_head, hwtxu_tail, 
                            hwrx_head, hwrx_tail, hwrxu_head, hwrxu_tail, 
                            irq_notif, to_send, notify_tx, cid, enqueued, 
                            notify_clients, notify_idx, booted, enqueued_tx, 
                            enqueued_rx, drv_i >>

Driver == RxProvide \/ RxProvideArm \/ RxProvideRecheck \/ TxProvide
             \/ TxProvideArm \/ TxProvideRecheck \/ Notified
             \/ TxReturnDrain \/ HwTxDone \/ RxReturnDrain \/ HwRxDone

Idle == /\ pc[4] = "Idle"
        /\ IF ~Empty(hwtx_head, hwtx_tail, CAP) /\ ~Full(hwtxu_head, hwtxu_tail, CAP)
              THEN /\ /\ hwtx_head' = (hwtx_head + 1) % (2 * CAP)
                      /\ hwtxu_tail' = (hwtxu_tail + 1) % (2 * CAP)
                   /\ pc' = [pc EXCEPT ![4] = "TxNotify"]
                   /\ UNCHANGED << hwrx_head, hwrxu_tail >>
              ELSE /\ IF ~Empty(hwrx_head, hwrx_tail, CAP) /\ ~Full(hwrxu_head, hwrxu_tail, CAP)
                         THEN /\ /\ hwrx_head' = (hwrx_head + 1) % (2 * CAP)
                                 /\ hwrxu_tail' = (hwrxu_tail + 1) % (2 * CAP)
                              /\ pc' = [pc EXCEPT ![4] = "RxNotify"]
                         ELSE /\ pc' = [pc EXCEPT ![4] = "TxNotify"]
                              /\ UNCHANGED << hwrx_head, hwrxu_tail >>
                   /\ UNCHANGED << hwtx_head, hwtxu_tail >>
        /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, ca_tail, 
                        ca_flag, ca_notif, dtxf_head, dtxf_tail, dtxf_flag, 
                        dtxf_notif, dtxa_head, dtxa_tail, dtxa_flag, 
                        dtxa_notif, drxf_head, drxf_tail, drxf_flag, 
                        drxf_notif, drxa_head, drxa_tail, drxa_flag, 
                        drxa_notif, hwtx_tail, hwtxu_head, hwrx_tail, 
                        hwrxu_head, irq_notif, to_send, notify_tx, cid, 
                        enqueued, notify_clients, notify_idx, booted, in_irq, 
                        enqueued_tx, enqueued_rx, drv_i >>

TxNotify == /\ pc[4] = "TxNotify"
            /\ IF ~irq_notif
                  THEN /\ irq_notif' = TRUE
                  ELSE /\ TRUE
                       /\ UNCHANGED irq_notif
            /\ pc' = [pc EXCEPT ![4] = "Idle"]
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                            dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                            drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                            drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                            hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                            hwrxu_head, hwrxu_tail, to_send, notify_tx, cid, 
                            enqueued, notify_clients, notify_idx, booted, 
                            in_irq, enqueued_tx, enqueued_rx, drv_i >>

RxNotify == /\ pc[4] = "RxNotify"
            /\ IF ~irq_notif
                  THEN /\ irq_notif' = TRUE
                  ELSE /\ TRUE
                       /\ UNCHANGED irq_notif
            /\ pc' = [pc EXCEPT ![4] = "Idle"]
            /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                            ca_tail, ca_flag, ca_notif, dtxf_head, dtxf_tail, 
                            dtxf_flag, dtxf_notif, dtxa_head, dtxa_tail, 
                            dtxa_flag, dtxa_notif, drxf_head, drxf_tail, 
                            drxf_flag, drxf_notif, drxa_head, drxa_tail, 
                            drxa_flag, drxa_notif, hwtx_head, hwtx_tail, 
                            hwtxu_head, hwtxu_tail, hwrx_head, hwrx_tail, 
                            hwrxu_head, hwrxu_tail, to_send, notify_tx, cid, 
                            enqueued, notify_clients, notify_idx, booted, 
                            in_irq, enqueued_tx, enqueued_rx, drv_i >>

Device == Idle \/ TxNotify \/ RxNotify

(* Allow infinite stuttering to prevent deadlock on termination. *)
Terminating == /\ \A self \in ProcSet: pc[self] = "Done"
               /\ UNCHANGED vars

Next == VirtTx \/ Driver \/ Device
           \/ (\E self \in {0, 1}: Client(self))
           \/ Terminating

Spec == Init /\ [][Next]_vars

Termination == <>(\A self \in ProcSet: pc[self] = "Done")

\* END TRANSLATION 
=============================================================================
