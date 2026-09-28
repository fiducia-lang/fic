/* User-authored UPPAAL queries for the data-diode demo — run with
   `fire verify demo/datadiode/` (this file is the conventional
   <src>/<name>.q that fire verify picks up).

   STATUS: not yet re-verified against the ported (data-diode#4)
   content — the diode topology is now one-way (-->, WF2-acyclic;
   demo/datadiode/fire.toml sets no allow_wf2_cycles), which changes
   what's provable and what the location names below refer to
   compared to when this file was last authored. The UPPAAL backend
   also doesn't yet translate buffered channels or opaque C guards
   (see #262), which blocks re-authoring this properly. Queries below
   are aspirational placeholders, not verified against the current
   model. */
A[] not deadlock

/* The diode can start a forward: dd reaches Drain — the location after
   receiving on o2d (outer side), where it drains the ring onto d2i (inner
   side). Location names follow the Ccfg: a helper's head carries its name. */
E<> dd.Drain
