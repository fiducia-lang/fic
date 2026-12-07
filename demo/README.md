# Demos

This directory hosts CoreFi case studies. Each subdirectory has its own
README with the full walkthrough.

| Demo | Focus | Highlight |
|---|---|---|
| [`datadiode/`](datadiode/) | information-flow types | one-way data flow proven by Fiducia's type-checker |
| [`pingpong/`](pingpong/) | process algebra → UPPAAL verification, C contracts | two PDs bounce a bounded notification; the C computation carries ACSL contracts that `fic` reads through Frama-C and declares in the model, and `fire verify` proves with Frama-C before `verifyta` deadlock-checks the model against a hand-written `pingpong.q` |
| [`pingpongpan/`](pingpongpan/) | Pancake import, Viper contracts | the pingpong rally with the computation in Pancake; `fire verify` proves the contracts with `pancake2viper`, then checks the same five queries |
| [`timer/`](timer/) | device driver, C contracts | Microkit's `example/timer` on QEMU's Arm generic timer: one PD re-arms a one-second timeout at each interrupt; the tick/ns conversions are proved free of overflow by Frama-C, the register accesses assumed |
| [`ethernet/`](ethernet/) | synchronous + buffered channels, C contracts | Microkit's `example/ethernet` on QEMU: two NICs joined through `pass`, which forwards frames both ways and sets a timeout on a timer PD by protected call; deadlock freedom verified on the model as emitted, ring cap 3 (see its README) |
| [`copier/`](copier/) | signals in Fiducia, queues in C | the receive path of sDDF's echo server cut down: the copier's policy (drop, or wait, by one constant) is written in Fiducia, its four queues are worked by C in shared memory, and the channels only signal, so every receive is at the head; `fire verify` checks the signalling for every answer the queues could give |
| [`ring/`](ring/) | buffered channel | one PD sends five values through a ring, the other drains them all from one wake-up; `fire run` prints them in order |
| [`echo-server/`](echo-server/) | under construction | hand-written models of sDDF's echo server signalling protocol (UPPAAL, Spin, NuSMV, TLA+); not yet a Fiducia project |
