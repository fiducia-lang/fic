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
| [`minimal-queues-example/example-in-place/`](minimal-queues-example/example-in-place/) | a join on two rings, waiting in place | sDDF's copier cut down and written as Courtney Darville proposed: its head tests both rings with `c.ready` and takes a frame and a free buffer together or neither, so it holds nothing between invocations; `fic` accepts it, the queue cycles being carried, and the model checker shows no deadlock, no lost wake-up and the copier waiting in place |
| [`minimal-queues-example/example-drop/`](minimal-queues-example/example-drop/) | a take off the head, dropping | the same copier as sDDF has it: it waits for frames only, looks for a free buffer with `c.ready` and drops the frame if there is none; `fic` accepts it, and the model checker shows no deadlock, no frame left queued while the copier sleeps, and both a copy and a drop |
| [`copier-pancake/`](copier-pancake/) | rings worked by Pancake, proved with Viper | the copier that waits in place with `by "ring.pnk"` on each channel: four Pancake functions move the rings' indices in place of fic's runtime; `fic` writes their contracts and holds the file to them, `pancake2viper` proves each function makes the loads and stores `fic` prescribes, and the model `fic` generates makes those loads and stores one transition each, so `verifyta` checks the queries over every order of them; the program and every WF rule are unchanged |
| [`ring/`](ring/) | buffered channel | one PD sends five values through a ring, the other drains them all from one wake-up; `fire run` prints them in order |
| [`echo-server/`](echo-server/) | under construction | hand-written models of sDDF's echo server signalling protocol (UPPAAL, Spin, NuSMV, TLA+); not yet a Fiducia project |
