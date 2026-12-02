# Demo: Timer, ported from Microkit's `example/timer`

One protection domain sets a periodic one-second timeout and prints the time
at each interrupt. It is Microkit's
[`example/timer`](https://github.com/seL4/microkit/tree/main/example/timer)
on QEMU's `virt` machine, which has no Amlogic timer: the device here is the
Arm generic timer's EL1 physical timer, as in sDDF's driver for this board.

```
fire run demo/timer/
```

prints

```
timer: init
timer: timer up: true
timer: Setting a timeout of 1 second.
timer: Got timer interrupt! Current time is: 1024476000
timer: Got timer interrupt! Current time is: 2025516992
timer: Got timer interrupt! Current time is: 3026740000
...
```

## Files

| File | Role |
|---|---|
| `timer.fis` | System: the PD on IRQ 30 and `const PERIOD_MS` |
| `timer.fi` | Arms the timer at boot, re-arms it and acks the IRQ at each interrupt |
| `include/timer.h`, `src/timer.c` | The time arithmetic, under contracts, proved |
| `include/generic_timer.h`, `src/generic_timer.c` | The timer's system registers, one `mrs`/`msr` each, assumed |
| `spec/timer.q` | The queries `verifyta` checks |

## Contracts

`timer.c` converts between ticks and nanoseconds as sDDF does: the period is
split into whole seconds and a remainder, so nothing overflows until the
result would. Its contracts state the exact result, `(period * target) /
input` in mathematical integers, and `fire verify` proves them with WP and
the absence of runtime errors, so no conversion or deadline wraps whatever
the counter or the firmware's frequency reads: a count or a deadline past
64 bits saturates. The functions `timer.fi` calls carry what the model needs:
`timer_init`'s result is a choice (the timer may not come up, if the
frequency is 0 or above 1 GHz), and `timer_rearm`'s `requires period_ms > 0`
becomes an `assert` in the model.

The four functions in `generic_timer.c` are assumed (`fire.toml`'s
`assume`): each is one system-register access, which WP does not model.
`fire verify` lists them as `ASSUMED`.

Nanosecond times stay in the C. The model's integers are UPPAAL's, so
`timer.fi` passes only the period in milliseconds, and `timer_now_ns`, which
carries no contract, reads as 0 there.

## Queries

`fire verify demo/timer/` checks that the PD is never stuck, that both
outcomes of `timer_init` are explored, that every interrupt is handled (the
PD re-arms before it takes another) and that none is lost (back at its head,
the PD has acked every interrupt it took).

## Verification results

Measured as in the evaluation table of *Fiducia: The Program Is the Model*, on an Apple M4 Pro
(48 GB), fic 2.80.0, Frama-C 33.0 (WP, Z3 4.16.0), UPPAAL 5.0.0; times are
medians of five runs.

| | |
|---|---|
| Components / channels | 1 PD, no channel, 1 IRQ |
| SLOC | 31 CoreFi (`timer.fis`, `timer.fi`) + 100 C: `timer.c` and `.h` (69, proved) and the assumed register code, `generic_timer.c` and `.h` (31) |
| Goals proved | 47/47, with `-wp-rte`, over 6 contracted functions; 4 functions assumed |
| Proof time | 1.8 s (Frama-C on `timer.c` and `generic_timer.c` as `fire verify` runs it, WP cache off) |
| Queries | 5/5 satisfied |
| States explored | 13, by `A[] not deadlock`: it holds, so it visited the whole reachable state space (the leads-to query explores 17, its algorithm visiting some states more than once) |
| Model-checking time | 0.10 s, `verifyta -u` on all of `spec/timer.q` |

SLOC counts code lines (`scc` for the C, non-blank non-comment lines for the
CoreFi): all the foreign code the case study runs, drivers included, with
comments, contracts and the code fic generates left out, as the paper's
table counts every case study.

## Differences from upstream

- The device: the Arm generic timer, not the Amlogic one, which QEMU `virt`
  does not have.
- The time is printed in decimal nanoseconds, not hex.
- The timer re-arms itself at each interrupt; the Amlogic timer has a
  periodic mode, the generic timer does not.
