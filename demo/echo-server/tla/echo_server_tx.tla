------------------------- MODULE echo_server_tx -------------------------
(* Copyright 2025, UNSW *)
(* SPDX-License-Identifier: BSD-2-Clause *)
(*
Single-client tx path (CLIENT, VIRT_TX, an abstracted ETH device), ported
from the Uppaal model's Tx_virt/Client templates (../uppaal/echo_server.xml)
and cross-checked against ../spin/echo_server.pml's MODEL_VIRT_TX. Same
scope and pc-state naming as ../nusmv/echo_server_tx.smv, so the two are
easy to compare line-for-line -- see README.md for what carried over
directly and what PlusCal's semantics needed different from NuSMV's.

Naming: cf=CLT_TX_free, ca=CLT_TX_active, ef=ETH_TX_free, ea=ETH_TX_active
(head/tail pairs, mod 2*CAP). *_flag = consumer-armed bit. *_notif = a
non-blocking, idempotent sticky notification bit (not a message queue).
*)
EXTENDS Integers

CAP == 2

(* --algorithm echo_server_tx

variables
    cf_head = 0, cf_tail = 0, cf_flag = TRUE, cf_notif = FALSE,
    ca_head = 0, ca_tail = 0, ca_flag = TRUE, ca_notif = FALSE,
    ef_head = 0, ef_tail = 0, ef_flag = TRUE, ef_notif = FALSE,
    ea_head = 0, ea_tail = 0, ea_flag = TRUE, ea_notif = FALSE,
    dev_active = CAP, dev_free = 0;

define
    Len(h, t) == (t - h + 2 * CAP) % (2 * CAP)
    Empty(h, t) == Len(h, t) = 0

    \* Sanity check (not itself the property of interest): total buffers
    \* stay conserved at CAP across every reachable state, ruling out a
    \* vacuously deadlock-free model where buffers silently leak or
    \* duplicate instead of genuinely cycling through the pipeline.
    Conserved == dev_active + dev_free + Len(ca_head, ca_tail) + Len(cf_head, cf_tail)
                 + Len(ea_head, ea_tail) + Len(ef_head, ef_tail) = CAP
end define;

\* Mirrors Client's tx-only logic in the Uppaal model / Spin's
\* MODEL_VIRT_TX CLIENT (itself from the public au-ts/sddf CLIENT0):
\* Wait -> Drain (one buffer per step, matching Uppaal's lwip_eth_send
\* self-loop) -> ArmSet/ArmRecheck (Uppaal's maybe_arm_tx() +
\* Reprocess_tx's drain/arm/recheck race-avoidance idiom, split across two
\* labels so VirtTx genuinely can interleave in the gap) -> Notify -> Wait.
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

\* Mirrors Tx_virt: Provide -> NotifyDrv -> WaitTrigger -> Return ->
\* NotifyCli -> back to Provide. Provide direction drains CLIENT's
\* submissions to the (abstracted) driver; return direction drains the
\* driver's completions back to CLIENT.
process VirtTx = "VirtTx"
variables enqueued = FALSE, want_notify_client = FALSE;
begin
Provide:
    if ~Empty(ca_head, ca_tail) then
        ca_head := (ca_head + 1) % (2 * CAP) ||
        ea_tail := (ea_tail + 1) % (2 * CAP);
        enqueued := TRUE;
        goto Provide;
    end if;
ProvideArm:
    ca_flag := TRUE;
ProvideRecheck:
    if ~Empty(ca_head, ca_tail) then
        ca_flag := FALSE;
        goto Provide;
    end if;
NotifyDrv:
    if enqueued /\ ea_flag /\ ~ea_notif then
        ea_flag := FALSE;
        ea_notif := TRUE;
    end if;
WaitTrigger:
    await ef_notif \/ ca_notif;
    ef_notif := FALSE ||
    ca_notif := FALSE;
Return:
    if ~Empty(ef_head, ef_tail) then
        ef_head := (ef_head + 1) % (2 * CAP) ||
        cf_tail := (cf_tail + 1) % (2 * CAP);
        want_notify_client := TRUE;
        goto Return;
    end if;
ReturnArm:
    ef_flag := TRUE;
ReturnRecheck:
    if ~Empty(ef_head, ef_tail) then
        ef_flag := FALSE;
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

\* Mirrors Spin/Uppaal's abstracted ETH TX-only body: three alternatives
\* each turn -- advance one unit from "submitted" to "completed"
\* (dev_active -> dev_free), drain a completion notification from VirtTx
\* (ea) into dev_active, or hand a completed buffer (dev_free) back to the
\* driver-side free pool (ef).
process Eth = "Eth"
variables want_notify_eth = FALSE;
begin
Idle:
    if dev_active > 0 then
        dev_active := dev_active - 1 ||
        dev_free := dev_free + 1;
        goto Idle;
    elsif ea_notif then
        ea_notif := FALSE;
        goto DrainActive;
    elsif dev_free > 0 then
        goto DrainFree;
    else
        goto Idle;
    end if;
DrainActive:
    if ~Empty(ea_head, ea_tail) then
        ea_head := (ea_head + 1) % (2 * CAP) ||
        dev_active := dev_active + 1;
        goto DrainActive;
    end if;
DrainActiveArm:
    ea_flag := TRUE;
DrainActiveRecheck:
    if ~Empty(ea_head, ea_tail) then
        ea_flag := FALSE;
        goto DrainActive;
    else
        goto Idle;
    end if;
DrainFree:
    if dev_free > 0 then
        ef_tail := (ef_tail + 1) % (2 * CAP) ||
        dev_free := dev_free - 1;
        want_notify_eth := TRUE;
        goto DrainFree;
    end if;
DrainFreeNotify:
    if want_notify_eth /\ ef_flag /\ ~ef_notif then
        ef_flag := FALSE;
        ef_notif := TRUE;
        want_notify_eth := FALSE;
    end if;
    goto Idle;
end process;

end algorithm; *)
\* BEGIN TRANSLATION (chksum(pcal) = "789dbdab" /\ chksum(tla) = "e788bcb3")
VARIABLES cf_head, cf_tail, cf_flag, cf_notif, ca_head, ca_tail, ca_flag, 
          ca_notif, ef_head, ef_tail, ef_flag, ef_notif, ea_head, ea_tail, 
          ea_flag, ea_notif, dev_active, dev_free, pc

(* define statement *)
Len(h, t) == (t - h + 2 * CAP) % (2 * CAP)
Empty(h, t) == Len(h, t) = 0





Conserved == dev_active + dev_free + Len(ca_head, ca_tail) + Len(cf_head, cf_tail)
             + Len(ea_head, ea_tail) + Len(ef_head, ef_tail) = CAP

VARIABLES to_send, notify_tx, enqueued, want_notify_client, want_notify_eth

vars == << cf_head, cf_tail, cf_flag, cf_notif, ca_head, ca_tail, ca_flag, 
           ca_notif, ef_head, ef_tail, ef_flag, ef_notif, ea_head, ea_tail, 
           ea_flag, ea_notif, dev_active, dev_free, pc, to_send, notify_tx, 
           enqueued, want_notify_client, want_notify_eth >>

ProcSet == {"Client"} \cup {"VirtTx"} \cup {"Eth"}

Init == (* Global variables *)
        /\ cf_head = 0
        /\ cf_tail = 0
        /\ cf_flag = TRUE
        /\ cf_notif = FALSE
        /\ ca_head = 0
        /\ ca_tail = 0
        /\ ca_flag = TRUE
        /\ ca_notif = FALSE
        /\ ef_head = 0
        /\ ef_tail = 0
        /\ ef_flag = TRUE
        /\ ef_notif = FALSE
        /\ ea_head = 0
        /\ ea_tail = 0
        /\ ea_flag = TRUE
        /\ ea_notif = FALSE
        /\ dev_active = CAP
        /\ dev_free = 0
        (* Process Client *)
        /\ to_send = 0
        /\ notify_tx = FALSE
        (* Process VirtTx *)
        /\ enqueued = FALSE
        /\ want_notify_client = FALSE
        (* Process Eth *)
        /\ want_notify_eth = FALSE
        /\ pc = [self \in ProcSet |-> CASE self = "Client" -> "Wait"
                                        [] self = "VirtTx" -> "Provide"
                                        [] self = "Eth" -> "Idle"]

Wait == /\ pc["Client"] = "Wait"
        /\ ~Empty(cf_head, cf_tail) \/ cf_notif
        /\ cf_notif' = FALSE
        /\ \/ /\ to_send' = 1
           \/ /\ to_send' = 2
        /\ pc' = [pc EXCEPT !["Client"] = "Drain"]
        /\ UNCHANGED << cf_head, cf_tail, cf_flag, ca_head, ca_tail, ca_flag, 
                        ca_notif, ef_head, ef_tail, ef_flag, ef_notif, ea_head, 
                        ea_tail, ea_flag, ea_notif, dev_active, dev_free, 
                        notify_tx, enqueued, want_notify_client, 
                        want_notify_eth >>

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
                         ca_notif, ef_head, ef_tail, ef_flag, ef_notif, 
                         ea_head, ea_tail, ea_flag, ea_notif, dev_active, 
                         dev_free, enqueued, want_notify_client, 
                         want_notify_eth >>

ArmSet == /\ pc["Client"] = "ArmSet"
          /\ cf_flag' = (Empty(cf_head, cf_tail) /\ to_send > 0)
          /\ pc' = [pc EXCEPT !["Client"] = "ArmRecheck"]
          /\ UNCHANGED << cf_head, cf_tail, cf_notif, ca_head, ca_tail, 
                          ca_flag, ca_notif, ef_head, ef_tail, ef_flag, 
                          ef_notif, ea_head, ea_tail, ea_flag, ea_notif, 
                          dev_active, dev_free, to_send, notify_tx, enqueued, 
                          want_notify_client, want_notify_eth >>

ArmRecheck == /\ pc["Client"] = "ArmRecheck"
              /\ IF ~Empty(cf_head, cf_tail) /\ to_send > 0
                    THEN /\ cf_flag' = FALSE
                         /\ pc' = [pc EXCEPT !["Client"] = "Drain"]
                    ELSE /\ pc' = [pc EXCEPT !["Client"] = "Notify"]
                         /\ UNCHANGED cf_flag
              /\ UNCHANGED << cf_head, cf_tail, cf_notif, ca_head, ca_tail, 
                              ca_flag, ca_notif, ef_head, ef_tail, ef_flag, 
                              ef_notif, ea_head, ea_tail, ea_flag, ea_notif, 
                              dev_active, dev_free, to_send, notify_tx, 
                              enqueued, want_notify_client, want_notify_eth >>

Notify == /\ pc["Client"] = "Notify"
          /\ IF notify_tx /\ ca_flag /\ ~ca_notif
                THEN /\ notify_tx' = FALSE
                     /\ ca_flag' = FALSE
                     /\ ca_notif' = TRUE
                ELSE /\ TRUE
                     /\ UNCHANGED << ca_flag, ca_notif, notify_tx >>
          /\ pc' = [pc EXCEPT !["Client"] = "Wait"]
          /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                          ca_tail, ef_head, ef_tail, ef_flag, ef_notif, 
                          ea_head, ea_tail, ea_flag, ea_notif, dev_active, 
                          dev_free, to_send, enqueued, want_notify_client, 
                          want_notify_eth >>

Client == Wait \/ Drain \/ ArmSet \/ ArmRecheck \/ Notify

Provide == /\ pc["VirtTx"] = "Provide"
           /\ IF ~Empty(ca_head, ca_tail)
                 THEN /\ /\ ca_head' = (ca_head + 1) % (2 * CAP)
                         /\ ea_tail' = (ea_tail + 1) % (2 * CAP)
                      /\ enqueued' = TRUE
                      /\ pc' = [pc EXCEPT !["VirtTx"] = "Provide"]
                 ELSE /\ pc' = [pc EXCEPT !["VirtTx"] = "ProvideArm"]
                      /\ UNCHANGED << ca_head, ea_tail, enqueued >>
           /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_tail, 
                           ca_flag, ca_notif, ef_head, ef_tail, ef_flag, 
                           ef_notif, ea_head, ea_flag, ea_notif, dev_active, 
                           dev_free, to_send, notify_tx, want_notify_client, 
                           want_notify_eth >>

ProvideArm == /\ pc["VirtTx"] = "ProvideArm"
              /\ ca_flag' = TRUE
              /\ pc' = [pc EXCEPT !["VirtTx"] = "ProvideRecheck"]
              /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                              ca_tail, ca_notif, ef_head, ef_tail, ef_flag, 
                              ef_notif, ea_head, ea_tail, ea_flag, ea_notif, 
                              dev_active, dev_free, to_send, notify_tx, 
                              enqueued, want_notify_client, want_notify_eth >>

ProvideRecheck == /\ pc["VirtTx"] = "ProvideRecheck"
                  /\ IF ~Empty(ca_head, ca_tail)
                        THEN /\ ca_flag' = FALSE
                             /\ pc' = [pc EXCEPT !["VirtTx"] = "Provide"]
                        ELSE /\ pc' = [pc EXCEPT !["VirtTx"] = "NotifyDrv"]
                             /\ UNCHANGED ca_flag
                  /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                  ca_tail, ca_notif, ef_head, ef_tail, ef_flag, 
                                  ef_notif, ea_head, ea_tail, ea_flag, 
                                  ea_notif, dev_active, dev_free, to_send, 
                                  notify_tx, enqueued, want_notify_client, 
                                  want_notify_eth >>

NotifyDrv == /\ pc["VirtTx"] = "NotifyDrv"
             /\ IF enqueued /\ ea_flag /\ ~ea_notif
                   THEN /\ ea_flag' = FALSE
                        /\ ea_notif' = TRUE
                   ELSE /\ TRUE
                        /\ UNCHANGED << ea_flag, ea_notif >>
             /\ pc' = [pc EXCEPT !["VirtTx"] = "WaitTrigger"]
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, ca_notif, ef_head, ef_tail, 
                             ef_flag, ef_notif, ea_head, ea_tail, dev_active, 
                             dev_free, to_send, notify_tx, enqueued, 
                             want_notify_client, want_notify_eth >>

WaitTrigger == /\ pc["VirtTx"] = "WaitTrigger"
               /\ ef_notif \/ ca_notif
               /\ /\ ca_notif' = FALSE
                  /\ ef_notif' = FALSE
               /\ pc' = [pc EXCEPT !["VirtTx"] = "Return"]
               /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                               ca_tail, ca_flag, ef_head, ef_tail, ef_flag, 
                               ea_head, ea_tail, ea_flag, ea_notif, dev_active, 
                               dev_free, to_send, notify_tx, enqueued, 
                               want_notify_client, want_notify_eth >>

Return == /\ pc["VirtTx"] = "Return"
          /\ IF ~Empty(ef_head, ef_tail)
                THEN /\ /\ cf_tail' = (cf_tail + 1) % (2 * CAP)
                        /\ ef_head' = (ef_head + 1) % (2 * CAP)
                     /\ want_notify_client' = TRUE
                     /\ pc' = [pc EXCEPT !["VirtTx"] = "Return"]
                ELSE /\ pc' = [pc EXCEPT !["VirtTx"] = "ReturnArm"]
                     /\ UNCHANGED << cf_tail, ef_head, want_notify_client >>
          /\ UNCHANGED << cf_head, cf_flag, cf_notif, ca_head, ca_tail, 
                          ca_flag, ca_notif, ef_tail, ef_flag, ef_notif, 
                          ea_head, ea_tail, ea_flag, ea_notif, dev_active, 
                          dev_free, to_send, notify_tx, enqueued, 
                          want_notify_eth >>

ReturnArm == /\ pc["VirtTx"] = "ReturnArm"
             /\ ef_flag' = TRUE
             /\ pc' = [pc EXCEPT !["VirtTx"] = "ReturnRecheck"]
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, ca_notif, ef_head, ef_tail, 
                             ef_notif, ea_head, ea_tail, ea_flag, ea_notif, 
                             dev_active, dev_free, to_send, notify_tx, 
                             enqueued, want_notify_client, want_notify_eth >>

ReturnRecheck == /\ pc["VirtTx"] = "ReturnRecheck"
                 /\ IF ~Empty(ef_head, ef_tail)
                       THEN /\ ef_flag' = FALSE
                            /\ pc' = [pc EXCEPT !["VirtTx"] = "Return"]
                       ELSE /\ pc' = [pc EXCEPT !["VirtTx"] = "NotifyCli"]
                            /\ UNCHANGED ef_flag
                 /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                 ca_tail, ca_flag, ca_notif, ef_head, ef_tail, 
                                 ef_notif, ea_head, ea_tail, ea_flag, ea_notif, 
                                 dev_active, dev_free, to_send, notify_tx, 
                                 enqueued, want_notify_client, want_notify_eth >>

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
                             ca_notif, ef_head, ef_tail, ef_flag, ef_notif, 
                             ea_head, ea_tail, ea_flag, ea_notif, dev_active, 
                             dev_free, to_send, notify_tx, want_notify_eth >>

VirtTx == Provide \/ ProvideArm \/ ProvideRecheck \/ NotifyDrv
             \/ WaitTrigger \/ Return \/ ReturnArm \/ ReturnRecheck
             \/ NotifyCli

Idle == /\ pc["Eth"] = "Idle"
        /\ IF dev_active > 0
              THEN /\ /\ dev_active' = dev_active - 1
                      /\ dev_free' = dev_free + 1
                   /\ pc' = [pc EXCEPT !["Eth"] = "Idle"]
                   /\ UNCHANGED ea_notif
              ELSE /\ IF ea_notif
                         THEN /\ ea_notif' = FALSE
                              /\ pc' = [pc EXCEPT !["Eth"] = "DrainActive"]
                         ELSE /\ IF dev_free > 0
                                    THEN /\ pc' = [pc EXCEPT !["Eth"] = "DrainFree"]
                                    ELSE /\ pc' = [pc EXCEPT !["Eth"] = "Idle"]
                              /\ UNCHANGED ea_notif
                   /\ UNCHANGED << dev_active, dev_free >>
        /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, ca_tail, 
                        ca_flag, ca_notif, ef_head, ef_tail, ef_flag, ef_notif, 
                        ea_head, ea_tail, ea_flag, to_send, notify_tx, 
                        enqueued, want_notify_client, want_notify_eth >>

DrainActive == /\ pc["Eth"] = "DrainActive"
               /\ IF ~Empty(ea_head, ea_tail)
                     THEN /\ /\ dev_active' = dev_active + 1
                             /\ ea_head' = (ea_head + 1) % (2 * CAP)
                          /\ pc' = [pc EXCEPT !["Eth"] = "DrainActive"]
                     ELSE /\ pc' = [pc EXCEPT !["Eth"] = "DrainActiveArm"]
                          /\ UNCHANGED << ea_head, dev_active >>
               /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                               ca_tail, ca_flag, ca_notif, ef_head, ef_tail, 
                               ef_flag, ef_notif, ea_tail, ea_flag, ea_notif, 
                               dev_free, to_send, notify_tx, enqueued, 
                               want_notify_client, want_notify_eth >>

DrainActiveArm == /\ pc["Eth"] = "DrainActiveArm"
                  /\ ea_flag' = TRUE
                  /\ pc' = [pc EXCEPT !["Eth"] = "DrainActiveRecheck"]
                  /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                                  ca_tail, ca_flag, ca_notif, ef_head, ef_tail, 
                                  ef_flag, ef_notif, ea_head, ea_tail, 
                                  ea_notif, dev_active, dev_free, to_send, 
                                  notify_tx, enqueued, want_notify_client, 
                                  want_notify_eth >>

DrainActiveRecheck == /\ pc["Eth"] = "DrainActiveRecheck"
                      /\ IF ~Empty(ea_head, ea_tail)
                            THEN /\ ea_flag' = FALSE
                                 /\ pc' = [pc EXCEPT !["Eth"] = "DrainActive"]
                            ELSE /\ pc' = [pc EXCEPT !["Eth"] = "Idle"]
                                 /\ UNCHANGED ea_flag
                      /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, 
                                      ca_head, ca_tail, ca_flag, ca_notif, 
                                      ef_head, ef_tail, ef_flag, ef_notif, 
                                      ea_head, ea_tail, ea_notif, dev_active, 
                                      dev_free, to_send, notify_tx, enqueued, 
                                      want_notify_client, want_notify_eth >>

DrainFree == /\ pc["Eth"] = "DrainFree"
             /\ IF dev_free > 0
                   THEN /\ /\ dev_free' = dev_free - 1
                           /\ ef_tail' = (ef_tail + 1) % (2 * CAP)
                        /\ want_notify_eth' = TRUE
                        /\ pc' = [pc EXCEPT !["Eth"] = "DrainFree"]
                   ELSE /\ pc' = [pc EXCEPT !["Eth"] = "DrainFreeNotify"]
                        /\ UNCHANGED << ef_tail, dev_free, want_notify_eth >>
             /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, ca_head, 
                             ca_tail, ca_flag, ca_notif, ef_head, ef_flag, 
                             ef_notif, ea_head, ea_tail, ea_flag, ea_notif, 
                             dev_active, to_send, notify_tx, enqueued, 
                             want_notify_client >>

DrainFreeNotify == /\ pc["Eth"] = "DrainFreeNotify"
                   /\ IF want_notify_eth /\ ef_flag /\ ~ef_notif
                         THEN /\ ef_flag' = FALSE
                              /\ ef_notif' = TRUE
                              /\ want_notify_eth' = FALSE
                         ELSE /\ TRUE
                              /\ UNCHANGED << ef_flag, ef_notif, 
                                              want_notify_eth >>
                   /\ pc' = [pc EXCEPT !["Eth"] = "Idle"]
                   /\ UNCHANGED << cf_head, cf_tail, cf_flag, cf_notif, 
                                   ca_head, ca_tail, ca_flag, ca_notif, 
                                   ef_head, ef_tail, ea_head, ea_tail, ea_flag, 
                                   ea_notif, dev_active, dev_free, to_send, 
                                   notify_tx, enqueued, want_notify_client >>

Eth == Idle \/ DrainActive \/ DrainActiveArm \/ DrainActiveRecheck
          \/ DrainFree \/ DrainFreeNotify

(* Allow infinite stuttering to prevent deadlock on termination. *)
Terminating == /\ \A self \in ProcSet: pc[self] = "Done"
               /\ UNCHANGED vars

Next == Client \/ VirtTx \/ Eth
           \/ Terminating

Spec == Init /\ [][Next]_vars

Termination == <>(\A self \in ProcSet: pc[self] = "Done")

\* END TRANSLATION 
=============================================================================
