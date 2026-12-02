# Demos

This directory hosts CoreFi case studies. Each subdirectory has its own
README with the full walkthrough.

| Demo | Focus | Highlight |
|---|---|---|
| [`datadiode/`](datadiode/) | information-flow types | one-way data flow proven by Fiducia's type-checker |
| [`pingpong/`](pingpong/) | process algebra → UPPAAL verification, C contracts | two PDs bounce a bounded notification; the C computation carries ACSL contracts that `fic` reads through Frama-C and declares in the model, and `fire verify` proves with Frama-C before `verifyta` deadlock-checks the model against a hand-written `pingpong.q` |
| [`timer/`](timer/) | device driver, C contracts | Microkit's `example/timer` on QEMU's Arm generic timer: one PD re-arms a one-second timeout at each interrupt; the tick/ns conversions are proved free of overflow by Frama-C, the register accesses assumed |
| [`ethernet/`](ethernet/) | synchronous + buffered channels, C contracts | Microkit's `example/ethernet` on QEMU: two NICs joined through `pass`, which forwards frames both ways and sets a timeout on a timer PD by protected call; deadlock freedom verified on the model as emitted, ring cap 3 (see its README) |
| [`ring/`](ring/) | buffered channel | one PD sends five values through a ring, the other drains them all from one wake-up; `fire run` prints them in order |
| [`minimal-queues-example/example-internal-buffer/`](minimal-queues-example/example-internal-buffer/) | two dependent queues, buffers by reference | sDDF's copier cut down: it needs a frame from one queue and a free buffer from another, takes both at its head and holds them in its own state, so no receive is conditional; `fire verify` proves it never stuck and no buffer lost |
| `echo-server/` | hand-written UPPAAL reference | the seed sDDF translation that `--emit=xta` mechanises; kept for comparison |
