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
| `echo-server/` | hand-written UPPAAL reference | the seed sDDF translation that `--emit=xta` mechanises; kept for comparison |
| [`minimal-queues-example/example-copier-fails-checks/`](minimal-queues-example/example-copier-fails-checks/) | the receive rule, by contrast | sDDF's copier cut down and written as CSP would write the conjunction, taking a frame and then waiting for a free buffer in its handler: `fic` warns, and the model checker finds it asleep with a value queued and no signal pending; `run.sh` shows it beside `example-internal-buffer` |
