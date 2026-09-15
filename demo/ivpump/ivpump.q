/* User-authored UPPAAL queries for the IV-pump demo — run with
   `fire verify demo/ivpump/` (the conventional <src>/<name>.q).

   What these rest on. The keypad's key press is non-deterministic in the
   model (a UPPAAL `select` over {CMD_DEGAS, CMD_INFUSE}, from `next_key`'s
   contract), so every order of button presses is explored. The shared
   command word appears in the model as the global `cmd_val`: the ghost
   field of ivpump.vpr that `write_command`'s contract sets and
   `read_command`'s contract returns. `fire verify` first proves those
   contracts with pancake2viper — the store against the word's guarantee,
   both against the ghost value — and only then runs these.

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
   issued. */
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

/* The pump only ever holds a valid command (0 before the first one). This
   now follows from the value flow: cmd is read from cmd_val, which only the
   keypad's publish writes, with a key from {CMD_DEGAS, CMD_INFUSE}. */
A[] (pump.cmd == 0 || pump.cmd == CMD_DEGAS || pump.cmd == CMD_INFUSE)

/* The value-level prefix — the original's `Prefix pump.handled_cmds
   keypad.issued_cmds`. Every command the pump takes (L1, just after `take`)
   is the command the keypad last published, and the keypad cannot publish
   another until the pump signals `done` (queries 2 and 3), so by induction
   over the run the pump's handled sequence is a prefix of the keypad's
   issued sequence: nothing invented, skipped or reordered. */
A[] (pump.L1 imply pump.cmd == keypad.key)

/* The same at the actuator. `act`'s contract records the value it hands to
   the FFI in the ghost field `acted` (set by the FFI declaration's
   postcondition in ivpump.pnk, carried through `act` by pancake2viper), so
   this checks what the pump *did*, not only what it read: at L2, just
   after `act`, the last actuation is the command the keypad published. An
   `act` that ignored its argument would fail Viper; an `act` event that
   changed `cmd` first would fail here. */
A[] (pump.L2 imply acted == keypad.key)

/* The whole-run prefix, stated directly rather than by induction.
   `issued_seq` and `acted_seq` are the two command sequences as base-3
   numerals (digits 1 and 2, most recent last; no digit is 0, so equal
   numerals are equal sequences). At most one command is in flight (query
   2), so the pump's sequence is either the keypad's or the keypad's
   without its last command — the original's `Prefix pump.handled_cmds
   keypad.issued_cmds`, checked over every run of MAX_CMDS commands. */
A[] (keypad.issued == pump.handled imply keypad.issued_seq == pump.acted_seq)
A[] (keypad.issued == pump.handled + 1 imply keypad.issued_seq / 3 == pump.acted_seq)
