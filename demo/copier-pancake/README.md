# The copier, its rings worked by Pancake

The copier that waits in place
([`../minimal-queues-example/example-in-place`](../minimal-queues-example/example-in-place/)),
with one change: the code that moves each ring's indices is four Pancake
functions, proved with Viper, in place of fic's own runtime.

```
virt --rx_active--> copy --cli_active--> client
virt <--rx_free---- copy <--cli_free---- client
```

Two ways of writing the copier's queues were on the table. Keep them in C,
outside the language: then `fic` sees only the wake-up signals, the model
guesses whether a queue is empty, and the queue code is assumed. Or make
them Fiducia rings: then `fic` knows each queue's size and contents, WF2's
carried cycles apply and the model holds the queues, but the code under
them is fic's runtime, checked only for staying inside its region.

This demo keeps the second and proves the code. The queues stay Fiducia
rings, so nothing `fic` checks changes. What works them is a Pancake file,
and `pancake2viper` proves that it makes the loads and stores `fic`
prescribes.

## What changes in the program

One clause on each channel, in [`copier.fis`](copier.fis):

```
Chan rx_active = virt --> copy via q_rx_active<uint8, RX_BUFS> by "ring.pnk";
```

`virt.fi`, `copy.fi` and `client.fi` are those of `example-in-place`,
unchanged. So are the queries. The copier is still a join at its head:

```
@bind(microkit.notified)
proc Notified() {
    [rx_active.ready && cli_free.ready]
        rx_active?f -> cli_free?c -> copy_frame.f.c -> cli_active!c -> rx_free!f -> Notified();
}
```

## What still holds, and why

A `by` clause changes what code runs, not what the channel is.

| Check | Still applies because |
|---|---|
| Queue sizes: `RX_BUFS` and `CLI_BUFS` slots, a declared capacity that fits | the capacity is the channel's, in the `.fis`; `fic` passes it to every call |
| The join, takes, a PD waits only at its head | rules on the program, which is unchanged |
| WF2, with its carried cycles | a rule on the channel graph and the programs; both cycles are still cycles of rings |
| No deadlock, no lost wake-up, waiting in place (ten queries) | the model `fic` writes is the same, to the character, as for the same program on fic's rings (a test compares them) |

`fic --check` accepts the demo with no warning, and `fire.toml` does not set
`allow_wf2_cycles`.

## The ring file

[`ring.pnk`](ring.pnk) has four functions. `q` is the ring's address in the
calling PD and `cap` its slots; the layout is that of fic's own ring (tail,
head, a request word, then the slots).

| Function | End | What it does |
|---|---|---|
| `fic_ring_send(q, cap, v)` | sender | Loads the tail, then the head. Full: returns 0. Else stores the slot, stores the tail, loads the request word; a request there: claims it and returns 2; else returns 1 |
| `fic_ring_ready(q, cap)` | receiver | Loads the head and the tail; returns whether a value is there |
| `fic_ring_ask(q, cap)` | receiver | As `ready`; on an empty ring it stores a request, loads the tail again, and returns 0 if it is still empty; else it cancels the request and returns 1 |
| `fic_ring_take(q, cap)` | receiver | After a look that saw a value: loads the head, loads its slot, stores the head, returns the value |

The C that `fic` generates joins them as its runtime joins its own ring's:
a send notifies when it returns 2, and a receive is `ask` then `take`. So a
`take` always follows a look that saw a value, and a PD that finds its ring
empty has left a request before it sleeps.

## Who proves what

Three checks, each of a different thing.

| What | By | It says |
|---|---|---|
| Each function of `ring.pnk` | `pancake2viper` (`fire verify`) | its loads and stores of ring words are exactly one run through the steps `fic` prescribes, in their order, at the right addresses and widths, and it returns what that run gives: the value put is `v`, the value returned is the one loaded |
| Two ends making those steps | `verifyta`, on `filib/pnk/steps.xta` (fic's tests) | at every interleaving of single loads and stores: neither end breaks what the other relies on; values come out in order; a send is lost only if the ring was full when the sender looked; a receiver asleep after an `ask` that found the ring empty is notified of the next value once its sender has finished |
| The system | `fic`'s rules, and `verifyta` on the model `fic` writes (`fire verify`) | every WF rule; no deadlock; the ten queries of [`spec/copier.q`](spec/copier.q) |

Viper sees one function at a time and one end of a ring. It cannot say that
no wake-up is lost, and nothing here claims it does. It says each function
keeps to the steps. That the steps are the right ones for two ends is the
second check, made once for all ring files.

`fire verify demo/copier-pancake`:

```
  Pancake ring: ring.pnk, against fic's steps              PASS
  Viper: include/gen/ring.vpr, the steps of a ring end     ASSUMED
  Q1  A[] not deadlock                                     PASS
  …
  Q10 E<> virt.refilled                                    PASS
```

The `ASSUMED` row is the specification itself: that a load or store of a
ring word does what its step says.

## The specification is fic's

A proof is worth what it states, so the file gives the code and `fic` the
statement. `fic` writes two files to `include/gen/` on every build:

- `ring.vpr`, the steps, as a Viper model. Each load and store of a ring
  word is a method that requires the step before it and the right end, and
  records what it did. Reading the other end's index may find it moved on,
  never back. Storing an index requires that it moves by one, after its
  slot was written (sender) or read (receiver).
- `ring.pnk`, a `requires` and an `ensures` for each function over that
  model, as macros.

`ring.pnk` here includes the second and names its two contracts in each
function. `fic` rejects a ring file that does anything else:

- it holds the four functions and `#include "gen/ring.pnk"`, and nothing
  else: no other directive (a `#define` could rewrite a contract), no other
  function, no global;
- each function opens with fic's two contracts, as `fic` writes them;
  beside them it may only `assert`. So no `assume`, `inhale` or `trusted`,
  which are believed and not proved, and no `use`, which leaves an
  access's width unchecked;
- a body is `var`, assignment, `if`, `return` and the four shared accesses
  `!ld32`, `!st32`, `!ldw`, `!stw`: no loop and no call. Viper proves what
  holds if a function returns; that it returns follows from this shape.

No program may import the file: its functions are fic's to call. `fire
verify` holds both generated files to the text `fic` writes, proves the
ring file in a run of its own, and passes that run none of the project's
`pancake2viper` arguments.

## Wrong rings

Each was tried once.

| The mistake | Refused by |
|---|---|
| The request word read before the value is put | `pancake2viper`: the load requires the tail stored |
| The request stored after the last look at the ring | `pancake2viper`: the second load of the tail requires the request stored; `steps.xta` with that order fails its wake-up query, which is why the steps have the order they have |
| A 64-bit store on the tail word | `pancake2viper`: a 64-bit access is read as a slot access, and none is due there |
| The tail moved with no slot written | `pancake2viper` |
| A value stored in the wrong slot | `pancake2viper` |
| A loss reported when the ring was not full | `pancake2viper`: the result is not what the run gives |
| `take` returning something other than what it loaded | `pancake2viper` |
| `take` with its "a value was seen" precondition dropped | `fic`: the contract is not fic's (and `pancake2viper`, were it let through) |
| A contract weakened, an `assume false`, a `#define` | `fic` |

## What is not shown

- **One core.** Pancake has plain loads and stores. On two cores each end
  can miss the other's store to the request word, and a wake-up can be
  lost. `fic` does not check how many cores the system runs on.
- **A send is two things.** It puts the value, then looks at the request
  word. The receiver can run between the two, take the value itself and
  ask again, and is then notified with nothing to take: it wakes, finds no
  branch open and sleeps again. And between a put and its notify a PD is
  asleep with a value waiting and nothing pending, until the sender, which
  is running, finishes. The model `fic` writes has a send as a single
  transition, so it has neither. Its results hold of this code up to such
  extra wake-ups. The same is true of fic's own ring, and the book says so
  now ([Ring Tests and Carried Cycles](../../book/src/checks/carried-cycles.md)).
- **A hostile peer.** The proof is of each end with the other keeping to
  the steps. That no access leaves the region whatever the other end writes
  is not shown here; fic's own ring has that, from Kani.
- **The steps are written twice**, once in Viper and once in UPPAAL, a
  dozen transitions each. That they are the same is by reading.
- **Its callers.** `take`'s precondition is met by the C `fic` generates
  and by nothing else. The four functions are global symbols of the PD, so
  foreign C in the same PD could call them; fic's own ring calls are hidden
  from foreign code, and these are not yet.
- **Where the rings are.** The contracts are proved for the addresses
  `fic` mapped the rings at, which it writes into `include/gen/ring.pnk`.
  `fire verify` trusts that line, as it trusts the constants of
  `gen/types.pnk`: both are from the last build.
- **Trusted**, besides the above: the translation from Pancake to Viper,
  the CakeML compiler, the C `fic` generates around the calls, and that
  Microkit keeps a notification pending.

## Limits

A ring worked by Pancake carries one word: its payload is a scalar. It has
at most 510 slots, which is one page. Every `by` of a system names the same
file.

## Run

In the dev shell (`nix develop`), which has CakeML, `pancake2viper` and the
cross compiler; `fic` and `fire` are built on the host first (`cargo build
--release -p fic -p fire`).

```
fic --check demo/copier-pancake/          # every WF rule, the ring file's rules
fire build demo/copier-pancake/           # the image, ring.pnk compiled by CakeML
fire verify demo/copier-pancake/          # the ring's proof, then the queries
fire run demo/copier-pancake/             # QEMU
```

`fire run` prints without end, every frame copied, every ring operation in
Pancake:

```
virt: a frame in rx buffer 0
virt: a frame in rx buffer 1
copy: rx buffer 0 into client buffer 0
virt: a frame in rx buffer 0
client: a frame in client buffer 0
copy: rx buffer 1 into client buffer 0
virt: a frame in rx buffer 1
client: a frame in client buffer 0
```
