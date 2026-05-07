# Demo: Dining Philosophers (CSP, Hoare 1985 §2.5)

The canonical CSP example for *concurrent* process composition. Six
philosophers sit around a round table with six forks between them; each
needs both adjacent forks to eat. A footman serialises seating to break
the deadlock cycle.

This demo exercises Fiducia's process algebra end-to-end:

- **Prefix** `e -> P` — every philosopher's body is a chain of channel
  events.
- **External choice** `P [] Q` — every fork branches between its two
  adjacent philosophers.
- **Guarded choice** `[var] P [] Q` — the footman admits new sitters
  only while seats remain.
- **Sub-process recursion** — each `Phil()`, `Fork()`, `Foot()` recurses
  by name.
- **Parallel composition** `|||` — at the system level, all 13 PDs
  interleave.

Source: Hoare, *Communicating Sequential Processes*, Prentice Hall
International, 1985, §2.5 ("Example: The dining philosophers").

## Topology

```
                phil5 ---- p5_left ---- fork5
                 |                       |
              p5_right                p4_left
                 |                       |
       fork0    phil4   ----p4_right---- fork4
        |        |                       |
      p0_left  ...                     p3_left
        |        |                       |
      phil0    fork3                    phil3
       ...
```

Each philosopher has a left fork (its own index) and a right fork
(`(i+1) mod 6`). Each philosopher also talks to the footman over a
dedicated `pi_seat` channel.

## CSP processes (mapping to Fiducia)

| CSP process              | Fiducia file       | Notes                                                    |
|--------------------------|--------------------|----------------------------------------------------------|
| `PHIL(0..5)`             | `phil0.fi`–`phil5.fi` | One PD per philosopher; each runs `Phil()`.            |
| `FORK(0..5)`             | `fork0.fi`–`fork5.fi` | One PD per fork; each runs `Fork()`.                   |
| `FOOT` (admission)       | `footman.fi`       | Bounded-admission guard; admits at most `N-1 = 5`.       |
| `||| FORK ||| PHIL ||| FOOT` | `philosophers.fis` | `System =` interleaves all 13 PDs.                  |

## Deadlock argument (Hoare §2.5.3)

The naive five-philosophers system deadlocks if every philosopher picks
their left fork simultaneously: every fork is held, every philosopher is
waiting for their right fork, and no progress is possible. Hoare's
footman fixes this by admitting at most `N-1` philosophers at once. With
one philosopher always denied a seat, at least one fork is always
unclaimed, and the cycle can't close.

In `footman.fi`, the bound is captured by the `[seats_available]` guard.
The `admit` and `excuse` events flip the bool through the imported
`footman.c`; once `5` philosophers are seated, `seats_available` becomes
`false` and the sixth waits in the unguarded `?leave` arm of the choice
until somebody finishes eating.

## What the demo proves

| Property                                 | Where it shows up                      |
|------------------------------------------|----------------------------------------|
| `Process:` sections parse end-to-end     | Every `.fi` has a Process section.     |
| Channel events synchronise pairs         | Each `Chan` connects exactly two PDs.  |
| External choice with discriminators      | Every fork's `Fork()` body, footman.   |
| Guarded choice for safe shared state     | `[seats_available]` in `footman.fi`.   |
| Parallel composition at the system level | `System = ... ||| ...` in the `.fis`.  |
| Deadlock-freedom by construction         | Footman's `N-1` admission bound.       |

## Out of scope

- **Liveness / starvation.** The footman prevents deadlock but not
  starvation. A philosopher who always loses a seating race will never
  eat. See Hoare §2.5.4 for the fairness discussion.
- **Real activities.** `phil.c`'s `think` and `eat` are placeholder
  `microkit_dbg_puts` calls. Replace them with whatever you want the
  philosophers to do.
- **`[seated < 5]` as a guard.** The CSP source uses an integer counter
  and a comparison guard; Fiducia's `[var]` / `[!var]` only accepts a
  bool today, so we route the bound through a `bool seats_available`
  global maintained by `footman.c`. Once issue [#105] lands the
  comparison-expression grammar, the guard becomes `[seated < 5]`
  directly and `seats_available` goes away.

[#105]: https://github.com/fiducia-lang/fic/issues/105

## Reference

Hoare, C. A. R. *Communicating Sequential Processes*. Prentice Hall
International, 1985, §2.5. Electronic edition (2004):
<http://www.usingcsp.com/cspbook.pdf>.

Cited as `hoare85csp` in `devdoc/reference.bib`.
