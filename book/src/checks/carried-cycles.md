# Ring Tests and Carried Cycles

[Well-formedness](well-formedness.md) keeps a protection domain's waits at
the head of `notified` and its channels free of cycles, and deadlock freedom
is proved of programs that meet it. Two things a system that passes buffers
through queues wants break those rules as they stood: to look at a ring
before taking from it, and to send buffers round a loop, full ones one way
and free ones back. `fic` accepts both in a restricted form. This page
states the forms, and argues that a system `fic` accepts without a finding
cannot deadlock.

> **An argument on paper.** The Lean model of CoreFi
> ([fidus](https://github.com/fiducia-lang/fidus)) proves deadlock freedom
> for guards that read no ring and for a channel graph with no cycle.
> Nothing on this page is mechanised there. What a machine has checked is
> listed [below](#what-a-machine-has-checked).

## The ring test

`c.ready` is a `bool`: buffered channel `c`'s ring holds a value. It does
not take the value, and only the ring's receiver may read it. Since only
the receiver takes from a ring, a value it has seen stays there until it
takes it itself. `fic` accepts a receive under such a test in two forms.

### The take

A receive off the head whose own ring's `ready` is a conjunct of its guard:

```text
proc Notified() { rx_active?f -> Have(f); }

proc Have(f: uint8) {
        [cli_free.ready] cli_free?c -> copy_frame.f.c -> cli_active!c -> rx_free!f -> Notified()
     [] [!cli_free.ready] drop.f -> rx_free!f -> Notified();
}
```

The receive cannot wait: when the guard holds, a value is there. It is a
step, like an event, and the PD still waits only at its head. Here `ready`
only looks. The PD does not sleep on `cli_free`, so it asks that ring's
sender for nothing.

A take is still a receive, so a `notified` with a take must be
receive-headed like any other that receives. One whose only receives were
takes would wait nowhere: nothing would ask for the notification that runs
it, and a value could sit in its ring for ever.

### The join

A branch of the head that waits for several rings and takes one value from
each:

```text
proc Notified() {
    [rx_active.ready && cli_free.ready]
        rx_active?f -> cli_free?c -> copy_frame.f.c -> cli_active!c -> rx_free!f -> Notified();
}
```

The guard is nothing but `ready`s joined by `&&`. It names exactly the
rings the branch then receives from, each once, in receives that follow one
another with nothing between them. The first receive is the wait, and the
rest are takes. While a ring is empty the branch is closed, and the PD
sleeps at its head holding nothing. No ring is in two branches of the head,
alone or in a join, since which branch took its value would be undecided.

### One test, one value

A test promises one value of each ring it names. A chain of receives spends
a ring when it takes from it, so a second receive on that ring is a wait
again, and needs a test of its own:

```text
[c.ready] c?x -> c?y -> Notified()      // warning: the second receive may wait
```

Anything else keeps the findings of
[well-formedness](well-formedness.md#the-notified-handler-is-receive-headed):
a guard on a head receive that is not a join, and a receive off the head
that no test promised. Two limits of the check as it is:

- A guarded call to a helper that receives (`[c.ready] Take()`) is not
  recognised as a take. Write the receive in the branch.
- A helper's parameter is not passed: it is the variable of that name. So
  the helper that goes on with a received value names its parameter as the
  receive named its binder, `rx_active?f -> Have(f)` with
  `proc Have(f: uint8)`.
- A `c.ready` in the guard of a send on a `Sync` channel is a finding: the
  C tests the ring and then waits in the call, and the ring may fill
  meanwhile, which the model does not show. Test in a step before the call.

### In the generated C

| Where `c.ready` stands | What it does |
|---|---|
| the guard of a branch of the head | looks, and on an empty ring asks its sender for a notification, as a receive on an empty ring does |
| the guards of a choice off the head | the ring is looked at once on reaching the choice, and every guard of the choice reads that look |
| anywhere else | looks |

A join's rings are tested left to right and the test stops at the first
empty one, so that is the ring asked on. The single look for a choice
matters: tested one after the other, `[c.ready]` and `[!c.ready]` could
both be false if the ring filled between the two tests, and the PD would
have no branch to take.

## Carried cycles

Draw an edge from each PD to each PD it waits on: from the receiver of a
channel to its sender. A ring whose receiver only takes from it, and tests
it in no join at its head, gives no edge, because its receiver never waits
on it. A cycle in this graph is a circular wait, and
[WF2](well-formedness.md#wf2-cycles-in-the-channel-dependency-graph) warns
of it, unless the cycle is *carried*:

1. **Rings only.** Every channel on the cycle is a one-way buffered
   channel.
2. **Every PD passes on.** Each PD on the cycle waits on its ring of the
   cycle at its head. Once it has received from that ring, it sends on its
   next ring of the cycle before it is back at its head or returns to the
   kernel, on every path of `notified`.
3. **Something starts it.** Some PD on the cycle sends on its next ring of
   the cycle on every path of its `init`, and no PD on the cycle receives
   from the cycle in `init`.

Two PDs joined by several rings make several cycles, one for each choice of
ring in each direction, and every one must be carried.

The conditions are read off each PD's graphs path by path, and guards are
not evaluated: a branch that sends only while a counter allows is a path
that does not send. So `init` sends its first buffer with no guard, and
whatever else it sends after:

```text
@bind(microkit.init)
proc Init() { rx_active!0 -> first -> Rest(); }

proc Rest() {
        [out < RX_BUFS] rx_active!out -> first -> Rest()
     [] [out >= RX_BUFS] Skip;
}
```

A cycle that is not carried is the WF2 warning, which ends with the
condition that failed:

```text
warning: WF2 violation: channel dependency graph contains a cycle:
virt → copy → virt (via channels: rx_free, rx_active) — a cycle of rings is
accepted when it is carried, and this one is not: `virt` does not pass on:
after `rx_free?` it can be back at its head without `rx_active!`
```

## Why an accepted system cannot deadlock

### The claim

Take a system that `fic` accepts with no finding. In every state it can
reach, either some PD can take a step, or some PD waits at its head for
something from outside: an interrupt, or a PD that never receives and so
acts only at boot.

A state in which no PD can step and none waits for the outside is a
deadlock, and the claim is that there is none. The steps are taken in any
order: nothing is assumed of priorities or of the scheduler.

### What is assumed

None of these is new with ring tests, and `fic` checks none of them:

- `init` runs to its end. It does not wait for a message, and its choices
  are decided.
- A foreign call returns.
- A ring's two ends make their loads and stores in this order: the
  receiver stores its request for a notification before its last look at
  the ring, and the sender looks for a request after its put. This is the
  request a receive on an empty ring already makes. For a ring worked by a
  Pancake file (`by "ring.pnk"`) the order is `fic`'s table of a ring's
  steps, and `pancake2viper` proves the file keeps to it. For fic's own
  ring it is by reading `filib/src/ring.rs`.
- A ring worked by a Pancake file is used from one core. Its ends read and
  write the request word with plain loads and stores, which two cores may
  each do without seeing the other's.
- Microkit keeps a notification pending until `notified` runs for it.

`fic` also accepts a `notified` that never receives, which the Lean model
does not; the claim counts such a PD as outside. And `fic` draws the edge
of a `Sync` channel from the callee to the caller, where the Lean model has
caller to callee. The argument uses those edges only to exclude a cycle of
`Sync` channels alone, for which the direction does not matter.

### Step 1: a PD waits only at its head

Off the head of `notified`, every choice is decided by its guards: one
branch is always open (the
[choice check](well-formedness.md#every-choice-is-decided-by-its-own-guards),
with one look at a ring for all the guards of a choice). The step on the
open branch is one of three kinds.

- An event, or a send on a ring or a signal. Neither waits: a send that
  finds its ring full is lost.
- A take. Its ring holds a value. For a receive under its own ring's
  `ready` the guard says so. For a later receive of a chain, the test at
  the head of the chain saw a value in that ring, the chain has not taken
  from the ring since, and no other PD takes from it.
- A call on a `Sync` channel, which waits for the callee.

A callee answers whenever it is at its head, and its `protected` then runs
to its end, waiting for nothing but a call of its own. So if a PD waits in
a call, its callee is in a call too, and so is that one's. `fic` warns of a
cycle of `Sync` channels, so the chain ends at a callee that is at its head
and answers, which is a step.

Hence, in a state where no PD can step, every PD is at the head of its
`notified`, every `init` is over, and every branch of every head is closed.

### Step 2: a carried cycle is never empty

Fix a carried cycle. Say that a PD on it *holds* when it is at a place in
`notified` that it can reach from a receive on its ring of the cycle
without sending on its next ring of the cycle. Count

> the values in the rings of the cycle, plus the PDs on it that hold.

Once the `init` send of condition 3 is made, the count is at least one, and
stays so:

- That send leaves a value in its ring, the one it put there or, if the
  ring was full, the ones already there.
- A receive from a ring of the cycle takes a value out, and its PD then
  holds. No receive from the cycle is in `init` (condition 3), and
  `protected` receives from no ring.
- A PD that holds goes on holding until it sends on its next ring of the
  cycle, and that send leaves a value in the ring.
- Nothing else changes the count downwards: a ring of the cycle is written
  by one PD and read by one, both on the cycle.

By condition 2 a PD that holds is not at its head. So when every PD on the
cycle is at its head, the count is the number of values in the rings, and
some ring of the cycle is not empty.

### Step 3: no circular wait

Suppose no PD can step and none waits for the outside. By step 1 every PD
is at its head with every branch closed. Take any PD and any branch of its
head. It is not an interrupt await. If it is a receive of a signal, no
signal is pending; if a receive on a ring, the ring is empty; if a join,
one of its rings is empty, and take that one. Go to the sender of that
channel. It receives, or the first PD would be waiting for the outside, so
it too is at its head with every branch closed; do the same there.

There are finitely many PDs, so one comes round again. That is a cycle of
the graph of the last section, since each channel followed is one its
receiver waits on at its head. Every channel on it is empty and every PD on
it is at its head. `fic` accepted the system, so the cycle is carried and
its channels are rings. Every `init` is over, so the send of condition 3
has been made, and by step 2 some ring of the cycle is not empty. That is a
contradiction, so there is no such state.

### Step 4: no wake-up is lost

Steps 1 to 3 let a PD at its head take any open branch. On Microkit a PD at
its head is asleep in the kernel and runs only when it is notified. So it
must also hold that a PD asleep with an open branch has a notification
pending.

A signal is its notification. For a ring, the sender, having put a value
in, claims the receiver's request if there is one, and then notifies. The
receiver goes to sleep only after the test of each branch of its head has
failed, and each test fails at an empty ring on which it asks: for a plain
receive its own ring, for a join the first empty ring in the order written.
The request is stored before a second look at the ring, and a sender looks
for a request only after its put. So a value put before the second look is
seen, and the PD does not sleep on that ring; a value put after it finds
the request, and its sender notifies. When the PD sleeps, then, every
branch has a ring that was empty at its last look and is asked on, and the
next value into that ring makes its sender notify.

A send is not one step, so there is a state between its put and its
notify: the PD is asleep, a branch of its head is open, and nothing is
pending yet. That is not a deadlock, because the sender is in the middle
of its send and can step; once it has, the notification is pending. So
what holds is this: a PD asleep with a branch open has a notification
pending, or the sender of the value that opened it has not finished
sending it. Either way some PD can step.

The other order gives a wake-up with nothing to take. The receiver, still
running, takes the value itself after the sender's put and asks again
before the sender has looked for a request; the sender then finds the new
request and notifies. The PD is woken, tests its head, finds no branch
open, and sleeps again, having asked as before.

For fic's own ring the model `fic` generates has neither of these: a send
there is one step. Its results hold of the code up to such extra wake-ups,
which change no ring and leave the PD where it was. For a ring worked by a
Pancake file the model has both: a send there is its loads and stores, and
the notify a step after them. `demo/copier-pancake` has a query that
reaches each.

A ring that held a value when it was tested is not asked on, and need not
be. The branch is waiting for another ring, and when that one fills the PD
is woken and tests them all again. A take asks for nothing, since no PD
sleeps where a take is.

## What a machine has checked

- **The rule.** Each condition and each finding has a test in `fic`.
- **The examples.** For `demo/minimal-queues-example/example-in-place` (a
  join) and `demo/minimal-queues-example/example-drop` (takes, and a
  join), `fire verify` checks on the UPPAAL model, over
  every order of steps: `A[] not deadlock`; for each PD, that it never
  sleeps with no notification pending while a branch of its head is open;
  and that the copier does wait in place, copy and drop. Both run under
  QEMU without stopping. In that model a send on fic's own ring is one
  step, and so is a receive: the loads and stores inside one are not
  interleaved with the other end's.
- **A ring worked by Pancake.** The steps of a ring are one table in
  `fic`: each load and store of a ring word, the end that makes it, the
  step it follows, what it needs. `fic` renders the table twice. As a Viper
  model: for `demo/copier-pancake`, `pancake2viper` proves that each of the
  ring file's four functions makes exactly one run through the steps and
  returns what that run gives. And as transitions of the model `fic`
  generates for the program: there a send or a receive on such a ring is
  its loads and stores, and the PDs interleave between any two of them.
  On that model `verifyta` checks the demo's queries: `A[] not deadlock`;
  for each PD, that it never sleeps with a branch open, nothing pending
  and no sender on its way to notify it; that the join's take never finds
  its ring empty; and that the copier waits in place. It also reaches the
  state between a put and its notify, and the wake-up with nothing to
  take. The model has nine million states where the same program on fic's
  own ring has under two thousand, so this is a check of one small system,
  on one core.
- **That the queries can fail.** With the request for a notification taken
  out of the model's park, the first example's deadlock and lost wake-up
  queries fail. With a `virt` that keeps the buffers that come home, `fic`
  reports the cycle as not carried and names `virt`, and the model stops.
  With a copier that takes twice from one ring after one test, `fic` warns
  of the second receive, and the model deadlocks with the copier asleep
  off its head. And for `demo/copier-pancake`, with the virtualiser's
  request never stored in the generated model, or stored after its last
  look at the ring, the deadlock and lost wake-up queries fail.

The four steps above are not checked by a machine. Mechanising them means
giving the Lean model guards that read a ring and a weaker condition on
cycles than having none, and redoing what rests on either.

## What the claim leaves out

- **Starvation.** No deadlock is not every PD getting its turn. Give the
  copier that drops a virtualiser that sends a new frame the moment a
  buffer comes home, and under Microkit's priorities the two keep each
  other busy for ever: the client never runs and every frame is dropped.
  `fic` accepts that system, and it does not deadlock. `example-drop` has a
  lowest-priority PD that paces the frames for this reason.
- **Loss.** A send that finds its ring full loses its value. The count of
  step 2 stays above zero, but it can fall. A system that wants every
  buffer back gives each ring a slot for every buffer that travels on it.
- **A PD left waiting.** The claim is about the system as a whole. One PD
  can wait for ever on another that is still running and never sends to it
  again, while the rest goes on.
- **Divergence.** `Div` is a PD that steps for ever and does nothing, so a
  system with a PD in `Div` is not deadlocked in the sense of the claim,
  though whatever waits for that PD waits for ever. A path that ends in
  `Div` is not a path back to the head or to the end of `init`, so
  conditions 2 and 3 say nothing about it.

## Where the idea comes from

The count of step 2 is the token count of a circuit in a marked graph,
which firing does not change, so that a circuit holding a token never
loses its last one (F. Commoner, A. W. Holt, S. Even and A. Pnueli, *Marked
directed graphs*, Journal of Computer and System Sciences 5(5), 1971). The
rule borrows the idea and not the theorem: a PD chooses, a ring is bounded
and may lose a value, and a PD may be on several cycles, so the argument
above is made directly.
