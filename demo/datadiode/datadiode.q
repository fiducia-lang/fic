/* User-authored UPPAAL queries for the data-diode demo — run with
   `fire verify demo/datadiode/` (this file is the conventional
   <src>/<name>.q that fire verify picks up).

   STATUS: both queries currently FAIL — a model-side gap, not an
   implementation one (the generated C runs the full flow on QEMU).
   The XTA backend abstracts driver calls (#149), so `eir` is never
   set and the rx branch is unreachable in the model; and the XTA
   walk does not yet chain `proc init` into the bound handler, so
   templates park at the init tail. Both close when the backends move
   behind the shared EFSM IR (#190). The queries state the target
   properties and will light up then.

   Deadlock-freedom — required: the diode topology is cyclic
   (dd <-> eth_inner), so WF2 is bypassed via [run.target]
   allow_wf2_cycles and this query is the deadlock authority. */
A[] not deadlock

/* The diode can complete a forward: dd reaches L1 — the state after
   receiving on o2d (outer side) and re-sending on d2i (inner side). */
E<> dd.L1
