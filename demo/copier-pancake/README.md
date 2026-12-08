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
rings, so every rule `fic` checks still applies. What works them is a
Pancake file, and `pancake2viper` proves that it makes the loads and stores
`fic` prescribes. The model `fic` generates from the program makes those
same loads and stores, one transition each, and `verifyta` checks the
queries over every order of them. No model is written by hand.

## What changes in the program

One clause on each channel, in [`copier.fis`](copier.fis):

```
Chan rx_active = virt --> copy via q_rx_active<uint8, RX_BUFS> by "ring.pnk";
```

`virt.fi`, `copy.fi` and `client.fi` are those of `example-in-place`,
unchanged. The copier is still a join at its head:

```
@bind(microkit.notified)
proc Notified() {
    [rx_active.ready && cli_free.ready]
        rx_active?f -> cli_free?c -> copy_frame.f.c -> cli_active!c -> rx_free!f -> Notified();
}
```

The queries are written again, because the model they are checked on is
finer ([below](#the-model)).

## What still holds, and why

A `by` clause changes what code runs, not what the channel is.

| Check | Still applies because |
|---|---|
| Queue sizes: `RX_BUFS` and `CLI_BUFS` slots, a declared capacity that fits | the capacity is the channel's, in the `.fis`; `fic` passes it to every call |
| The join, takes, a PD waits only at its head | rules on the program, which is unchanged |
| WF2, with its carried cycles | a rule on the channel graph and the programs; both cycles are still cycles of rings |
| No deadlock, no lost wake-up, waiting in place | checked again, on a model in which every send and receive is the loads and stores the ring file makes (fifteen queries) |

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

The steps a ring end may make are one table in `fic`
(`src/ccfg/steps.rs`): thirteen loads and stores, and for each the end that
makes it, the step it follows, what the end must have seen, and what it
stores. `fic` renders the table twice, and a different tool checks each
rendering.

| What | By | It says |
|---|---|---|
| Each function of `ring.pnk` | `pancake2viper`, against the table as a Viper model | its loads and stores of ring words are exactly one run through the table's steps, in their order, at the right addresses and widths, and it returns what that run gives: the value put is `v`, the value returned is the one loaded |
| The three PDs making those steps | `verifyta`, on the model `fic` generates from the program, where the table's steps are transitions | over every order of single loads and stores: the fifteen queries of [`spec/copier.q`](spec/copier.q); and that no load finds more values in a ring than it has slots, which is all the Viper model assumes of the other end |
| The program | `fic`'s rules | every WF rule |

Viper sees one function at a time and one end of a ring. It cannot say that
no wake-up is lost, and nothing here claims it does. It says each function
keeps to the steps. What the steps do when three PDs make them at once is
the second check, and it is of this program.

`fire verify demo/copier-pancake`, with the longer queries cut short here:

```
  Pancake ring: ring.pnk, against fic's steps              PASS
  Viper: include/gen/ring.vpr, the steps of a ring end     ASSUMED
      fic's specification: what each load and store of a ring word does
      two ends making these steps: each is a transition of the model the queries are checked on
      on one core; that a function returns follows from its shape, not from Viper

  Q1  A[] not deadlock                                     PASS
  Q2  A[] not (!copy.awake && !pend_rx_active && …)        PASS
  Q3  A[] not (!virt.awake && !pend_rx_free && …)          PASS
  Q4  A[] not (!client.awake && !pend_cli_active && …)     PASS
  Q5  A[] (copy.L2 imply q_cli_free.length > 0)            PASS
  Q6  A[] not copy.L2_cli_free_empty                       PASS
  Q7  A[] (q_rx_active.length == 2 imply …)                PASS
  Q8  E<> (!copy.awake && !pend_rx_active && …)            PASS
  Q9  E<> (!copy.awake && !pend_cli_free && …)             PASS
  Q10  E<> copy.copied                                     PASS
  Q11  E<> client.got                                      PASS
  Q12  E<> virt.refilled                                   PASS
  Q13  E<> (!copy.awake && !pend_rx_active && …)           PASS
  Q14  E<> (!copy.awake && pend_rx_active && …)            PASS
  Q15  E<> copy.owed == 2                                  PASS
```

The `ASSUMED` row is the specification itself: that a load or store of a
ring word does what its step says.

## The model

`fic --emit=xta demo/copier-pancake/` writes it. For a ring worked by
Pancake the model holds the ring's words: the two indices `q_c.tail` and
`q_c.head`, the request word `q_c.signalled`, and the slots `q_c_val`.
Each construct of the program is the steps the generated C makes for it:

| In the program | In the model |
|---|---|
| `c!v` | the send's loads and stores, up to six; then the notify, a step of its own, if the send claimed a request |
| `c?x` where a PD waits | an ask, up to five steps, then a take, three |
| the join `[a.ready && b.ready] a?x` | an ask on each ring in the order written, then the receive |
| every ask of the head failed | the invocation ends; the PD sleeps once no notification is owed |
| a take off the head (`cli_free?c`) | an ask and a take; on an empty ring, a location nothing leaves, where the C hangs |
| woken | one wake-up collects every pending notification, and `notified` runs once for each |

A step's location is named for it: the copier is in
`Notified_rx_active_r_ask` when it has stored its request on `rx_active`
and has yet to look again. Between any two steps of one PD the other two
may run.

So the queries differ from `example-in-place`'s:

- **No lost wake-up** has one more clause for each ring, `!q_c.sending`.
  A value is in the ring for a few steps before its sender has looked at
  the request word and notified. In that window a PD is asleep with a
  value waiting and nothing pending, and that is no lost wake-up: the
  sender is running and goes on to notify. `q_c.sending` holds from the put
  until the send returns. Q13 is a witness that the window is reached.
- **A take that would hang** has its own query, Q6. The C hangs in a take
  that finds its ring empty; in the model that PD stops and the others go
  on, so `A[] not deadlock` alone would not see it.
- **A wake-up for nothing** is reachable (Q14): the copier took the frame
  itself before its sender notified. It wakes, finds no branch open and
  sleeps again. Q15 is one wake-up that takes two notifications.

The model has 9,335,780 states; the same program on fic's own ring, where
a send is one step, has 1,789. The fifteen queries take `verifyta` about
three minutes and 1.4 GB.

## The specification is fic's

A proof is worth what it states, so the file gives the code and `fic` the
statement. `fic` writes two files to `include/gen/` on every build, both
rendered from the table:

- `ring.vpr`, the steps, as a Viper model. Each load and store of a ring
  word is a method that requires the step before it and the right end, and
  records what it did. A load of the other end's index may find any value
  that leaves the ring with no more values than slots; that is all one end
  assumes of the other, and the generated model asserts it at the same
  step. Storing an index requires that it moves by one, after its slot was
  written (sender) or read (receiver).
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
| The request stored after the last look at the ring | `pancake2viper`: the second load of the tail requires the request stored |
| "Empty" returned with no request stored | `pancake2viper`: an ask does not end at an empty ring before its request is stored |
| A request claimed that was not read | `pancake2viper`: the store requires a request loaded |
| A 64-bit store on the tail word | `pancake2viper`: a 64-bit access is read as a slot access, and none is due there |
| The tail moved with no slot written | `pancake2viper` |
| A value stored in the wrong slot | `pancake2viper` |
| A loss reported when the ring was not full | `pancake2viper`: the result is not what the run gives |
| `take` returning something other than what it loaded | `pancake2viper` |
| `take` with its "a value was seen" precondition dropped | `fic`: the contract is not fic's (and `pancake2viper`, were it let through) |
| A contract weakened, an `assume false`, a `#define` | `fic` |

Why the steps have the order they have is seen in the model. Two of these
mistakes were made in the generated model's text, to see the queries fail:

| In the model | The queries |
|---|---|
| The virtualiser's ask never stores its request | `A[] not deadlock` and the virtualiser's lost wake-up query fail (a test in `tests/pancake_ring.rs`) |
| The virtualiser's ask stores its request after its last look | the same two fail (run once) |

## What is not shown

- **This system, at these sizes.** `verifyta` checks one program with its
  capacities, not every program. Three PDs and four rings of at most two
  slots are nine million states, and that grows fast. A ring of more than
  three slots is modelled with three, as in every model `fic` writes.
- **One core.** The model makes one load or store at a time. Pancake has
  plain loads and stores: on two cores each end can miss the other's store
  to the request word, and a wake-up can be lost. `fic` does not check how
  many cores the system runs on.
- **Boot.** In the model every `init` runs to its end before any
  `notified`, as in every model `fic` writes. On Microkit a PD of higher
  priority can be in `notified` while one below it is still in `init`, and
  this demo boots that way. Those runs are not in the model.
- **The C around the calls.** The model follows the C `fic` generates: a
  send notifies on 2, a receive is `ask` then `take`, the branches are
  tested in order. Two generators in `fic` are written to agree. Each has
  its tests; that they agree is not proved. Nor is it proved that the C
  passes each function the ring's own address, its capacity and the right
  end, which the contracts require.
- **What the proof assumes of the ring.** That nobody but an end stores
  that end's index, and that the ring's page starts as zeros.
- **The order of values.** No query says values come out in the order they
  went in. Q7 says less: a full rx ring holds two different buffers.
- **Checks that bind only some queries.** The model asserts what a step
  needs, and that a ring holds no more than its slots. `verifyta` stops at
  a failed assertion only on a query that explores every state (`A[]`); a
  witness query may be satisfied first.
- **Notifications with no branch.** In the model a wake-up counts the
  rings a PD receives on. A notification the PD has no branch for where it
  waits is not an invocation there.
- **A hostile peer.** The proof is of each end with the other keeping to
  the steps. That no access leaves the region whatever the other end writes
  is not shown here; fic's own ring has that, from Kani.
- **Its callers.** `take`'s precondition is met by the C `fic` generates
  and by nothing else. The four functions are global symbols of the PD, so
  foreign C in the same PD could call them; fic's own ring calls are hidden
  from foreign code, and these are not yet.
- **Where the rings are.** The contracts are proved for the addresses
  `fic` mapped the rings at, which it writes into `include/gen/ring.pnk`.
  `fire verify` trusts that line, as it trusts the constants of
  `gen/types.pnk`: both are from the last build.
- **Trusted**, besides the above: the two renderings of the table, the
  translation from Pancake to Viper, the CakeML compiler, and that
  Microkit keeps a notification pending.

## Limits

A ring worked by Pancake carries one word: its payload is a scalar. It has
at most 510 slots, which is one page. Every `by` of a system names the same
file.

## Run

In the dev shell (`nix develop`), which has CakeML, `pancake2viper` and the
cross compiler; `fic` and `fire` are built on the host first (`cargo build
--release -p fic -p fire`). `fire verify` needs `verifyta`, and `fire run`
needs `qemu-system-aarch64` on the `PATH`: the dev shell provides neither.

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
