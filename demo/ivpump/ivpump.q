/* User-authored UPPAAL queries for the IV-pump demo — run with
   `fire verify demo/ivpump/` (the conventional <src>/<name>.q).

   What these rest on. The keypad's key press and the pump's read of the
   shared word are non-deterministic in the model (a UPPAAL `select` over
   {CMD_DEGAS, CMD_INFUSE}, from the Pancake contracts), so every order of
   button presses is explored. `fire verify` first proves those contracts
   with pancake2viper — the store into the word against its guarantee, the
   load against its reliance (ivpump.vpr) — and only then runs these.

   Location names: fic numbers the intermediate locations of each template
   L0, L1, … in walk order. Keypad: Init -read_key-> L0 -publish-> L1
   -ready!-> L2 -> Notified -done?-> L3 -read_key-> L4 -publish-> L5
   -ready!-> L6 -> Notified. Pump: Notified -ready?-> L0 -take-> L1 -act->
   L2 -done!-> L3 -> Notified.

   ready/done form a 2-cycle in the channel graph, so WF2 is bypassed via
   [run.target] allow_wf2_cycles in fire.toml — these queries are the
   deadlock authority that justifies that bypass. */

/* The counting form of the original's safety property: the pump never
   gets ahead of the keypad — it cannot handle a command that was never
   issued. (The value-level prefix — that it handles *the* command issued —
   needs the shared word in the model: #328.) */
A[] pump.handled <= keypad.issued

/* The handshake keeps exactly one command in flight: the keypad never
   publishes a second command before the first is consumed. */
A[] keypad.issued - pump.handled <= 1

/* Ownership of the command word alternates. The keypad owns it from `done?`
   (or boot) until it fires `ready!`: Init, L0, L1, L3, L4, L5. The pump owns
   it from `ready?` until it fires `done!`: L0, L1, L2. Never both — so the
   keypad's `!stw` and the pump's `!ldw` never race on the word. */
A[] not ((keypad.Init || keypad.L0 || keypad.L1 || keypad.L3 || keypad.L4 || keypad.L5) && (pump.L0 || pump.L1 || pump.L2))

/* Deadlock-freedom modulo intended completion: the only quiescent state is
   the finished run, every issued command handled. */
A[] (deadlock imply (keypad.issued == MAX_CMDS && pump.handled == MAX_CMDS))

/* Liveness — which the original's proof deliberately did not attempt:
   once the keypad has issued its last command, the pump eventually handles
   it. */
keypad.issued == MAX_CMDS --> pump.handled == MAX_CMDS

/* The select bound: the pump only ever holds a valid command (0 before the
   first one). */
A[] (pump.cmd == 0 || pump.cmd == CMD_DEGAS || pump.cmd == CMD_INFUSE)
