# CoreFi Design Principles

## CoreFi vs C/Rust/Pancake

CoreFi models **communication flow**. The implementation language (C, Rust, Pancake) owns **data flow**.

### The criterion

A branch or operation belongs in CoreFi if and only if its outcome affects *which channel events occur, or in what order*. If an operation only affects what data is written to memory — but the channel topology is identical regardless — it belongs in the implementation language.

| Belongs in CoreFi | Belongs in C/Rust/Pancake |
|---|---|
| Conditional channel send (`[guard] c!pkt`) | Packet content construction |
| Choice between reply paths that use different channels | ARP vs ping dispatch (same channel fires either way) |
| Guard on whether a receive loop continues | Buffer index bookkeeping |
| IRQ re-arm sequencing | DMA descriptor management |

### Rationale

**Information-flow reasoning**: CoreFi's type system tracks High/Low labels across channel sends. A branch that doesn't touch a channel cannot leak across a security boundary through CoreFi — so it need not be modelled here. The implementation language owns the proof obligation for any implicit flows within that branch.

**C decomposition for verification**: The secondary purpose of exposing C internals in CoreFi is to decompose large C functions into smaller units that a theorem prover can handle. This goal is served even when a CoreFi event wraps multiple C steps, as long as the decomposition boundary is at a meaningful control point (not mid-expression).

**Complexity**: A CoreFi program that mirrors every C conditional becomes unreadable. Restricting CoreFi to communication-relevant branches keeps programs tractable.

### Guideline, not a hard rule

This is design guidance, not a parser constraint. Exposing a C-internal step in CoreFi is sometimes useful — for instance, `reset_buffer` is a pure buffer operation but is kept in CoreFi because it affects what the NIC sees in the packet buffer next, giving it indirect communication relevance. Use judgement.

### Datadiode example

In `eth_outer`:

- `[passthrough] o2d!pkt` — **CoreFi**: the branch determines whether `o2d` fires at all.
- `reply` event — **CoreFi event, C dispatch**: the ARP vs ping distinction is resolved inside `ethc.reply()`; CoreFi only sees "reply to this packet."
- `reset_buffer` — **CoreFi**: governs what the NIC exposes to the next receive cycle.
- Buffer index arithmetic inside `make_buffer_available` — **C**: no channel consequence.
