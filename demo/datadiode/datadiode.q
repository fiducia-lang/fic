/* User-authored UPPAAL queries for the data-diode demo — run with
   `fire verify demo/datadiode/` (this file is the conventional
   <src>/<name>.q that fire verify picks up).

   STATUS: both queries currently FAIL — the demo's process models are
   still guard-stubbed (TODO #105/#135), so the modelled system gets
   stuck where a guard should branch. They state the target properties
   and will light up as the models are completed.

   Deadlock-freedom — required: the diode topology is cyclic
   (dd <-> eth_inner), so WF2 is bypassed via [run.target]
   allow_wf2_cycles and this query is the deadlock authority. */
A[] not deadlock

/* The diode can complete a forward: dd reaches L1 — the state after
   receiving on o2d (outer side) and re-sending on d2i (inner side). */
E<> dd.L1
