# Well-Formedness

After typing, `fic` checks five structural conditions that no typing rule
expresses. Each one is a property the later stages rely on, and each is
reported with the declaration it concerns. They are the checks of the
CoreFi paper's well-formedness, restricted to what a program text can
violate: **WF2** over the whole system, and three conditions on process
bodies. The fifth, where a `Sync` channel is received, is the platform's:
Microkit's protected procedure call. (WF1 and the rest of WF3 are not
checked here.)

> **A placeholder.** Well-formedness checking is still under research. The
> checks below are what `fic` enforces today; which conditions the language
> needs, and how they are checked, may change.

## WF2: the channel dependency graph is acyclic

A protection domain that receives from another waits for it. Draw an edge
from each receiver to the sender it waits for: a cycle is a circular wait,
a deadlock by construction. A unidirectional channel contributes one edge,
receiver to sender; a bidirectional channel (`<->`) contributes both, so
**every bidirectional channel fails WF2**. Parallel channels between one
ordered pair of PDs are one edge.

```text
error: WF2 violation: channel dependency graph contains a cycle:
ping → pong → ping (via channels: ball, ball)
 --> pingpong.fis:9:1
  | Chan ball = ping <-> pong;
```

The chain of the data-diode demo, `eth_outer --> dd --> eth_inner`, has no
cycle and passes.

WF2 is a structural over-approximation: it also rejects programs that are
deadlock-free under a fair scheduler. When deadlock-freedom is established
another way, typically by model-checking the UPPAAL model `fire build`
writes with `fire verify`, skip the check with `--allow-wf2-cycles` (or
`allow_wf2_cycles = true` under `[run.target]` in `fire.toml`). The
`pingpong` and `pingpongpan` demos do exactly this, and their
`spec/*.q` files state the deadlock property instead.

## Tail recursion

A process may refer to itself or to another process only as the last thing
it does. The reference then compiles to a jump back to a process's head
and the control graph stays finite; a reference followed by more work
would need a return stack.

```text
proc Notified() { ball? -> Notified(); ball! -> Skip; }   // rejected
proc Notified() { ball? -> ball! -> Notified(); }         // accepted
```

```text
error: process `Notified` is referenced in non-tail position inside
`Notified` — its continuation would need a return stack
```

## A `default` branch and receives

The `default` arm of a choice runs when no branch's guard holds. Beside a
`default`, a branch that begins with a receive on a **buffered** channel
fires when its ring holds a value, and the `default` only when the ring is
empty: fic guards the receive with the ring's state. That is a receive
that gives up, as sDDF's copier drops a frame when its client has no free
buffer.

A signal receive or an IRQ await has no such state, so beside a `default`
it is a branch with no guard, and a warning.

```text
// d buffered, c a signal channel
proc Copy() { d?v -> Use(v) default drop -> Skip; }     // the default on an empty ring
proc Pick() { c? -> Skip default Skip; }                // warning: a branch with no guard
```

## The `notified` handler is receive-headed

Microkit invokes `notified` with a message to handle. A process bound to
`microkit.notified` that receives at all must therefore begin, on every
path, with a receive (`c?x`) or an interrupt await (`irq?N`), through `[]`,
the left of `;` and a helper process's body, and with no guard and no
`default` at the top. Otherwise the handler could run without consuming the
message that woke it and never return to the kernel. A `notified` that never
receives (a PD that only sends) needs no head.

A receive on a buffered channel may be guarded at the head: its ring is
tested on every pass, guard first, so while the guard is false its values
stay queued. A driver holds back this way while its device's queue is full:
`[eth.rx_room()] free?b -> …`.

```text
@bind(microkit.notified)
proc Notified() { ball! -> ball? -> Skip; }   // rejected: starts with a send
@bind(microkit.notified)
proc Notified() { Skip; }                     // accepted: never receives
@bind(microkit.notified)
proc Notified() { ball? -> ball! -> Notified(); }   // accepted
```

```text
error: process `Notified` bound to `microkit.notified` is not receive-headed:
each path at its head must begin with a receive (`c?x`) or an IRQ await
(`irq?N`) — the kernel invokes it for a message
```

A signal receive (`c?` on an unbuffered channel) or an IRQ await anywhere
but the head is a warning: no notification arrives inside the invocation,
so the handler would wait there for the next one, and any other
notification meanwhile is dropped. A receive on a buffered channel may sit
anywhere: it tests its ring, which the generated `notified` does on every
pass, whichever channel notified. The echo server's copier takes a frame at
the head and then waits for a free client buffer this way.

## A `Sync` channel is received in `protected`

A send on a `Sync` channel is a protected procedure call, which the kernel
answers by invoking the receiver's `protected` and makes the caller wait on
until it returns. So these are errors, not warnings: the C has no lowering
for the first three, and the model none for the last.

- The process bound to `microkit.protected` begins, on every path, with an
  unguarded receive on a `Sync` channel (`c?`), one branch per channel.
- Nothing after its head receives or awaits an interrupt: it runs to its
  end without waiting.
- `init` and `notified` never receive a `Sync` channel, since its call
  does not notify.
- `init` never sends on a `Sync` channel: it runs before anything else,
  and the UPPAAL model runs it without interruption, so the callee could
  not answer.

```text
@bind(microkit.protected)
proc Serve() { req? -> serve -> Serve(); }    // accepted
@bind(microkit.protected)
proc Serve() { req? -> done? -> Skip; }       // rejected: waits after the head
@bind(microkit.notified)
proc Notified() { req? -> Notified(); }       // rejected: `req` is Sync
@bind(microkit.init)
proc Init() { req! -> Skip; }                 // rejected: a call from init
```

## Where the checks run

`fic --check` runs all five after typing, and every backend assumes them.
The process-body checks run first, then the entry-point binding, the
contract read and [information flow](information-flow.md); WF2 runs last
among them. The `Sync` receive check reads the graphs, so it runs once they
are built, beside the receive and choice checks.
