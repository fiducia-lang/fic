# Channel Declarations

```text
ChannelDecl       ::= SyncChannelDecl | AsyncChannelDecl

SyncChannelDecl   ::= 'Sync' 'Chan' ('<' Type '>')? ident '=' ident '-->' ident ';'?

AsyncChannelDecl  ::= 'Async'? 'Chan' ident '=' ident '-->' ident ViaClause? ';'?
                    | 'Async'? 'Chan' ident '=' ident '<->' ident ';'?

ViaClause         ::= 'via' ident '<' Type (',' Capacity)? '>' ByClause?
Capacity          ::= int | ident          -- a literal or a const
ByClause          ::= 'by' '"' path '"'    -- a Pancake file, `.pnk`
```

A *channel declaration* introduces one named communication endpoint between
two protection domains. Channels live in `.fis` system files; the `.fi`
files reference them by name only, in the channel events of a process.

A channel is one of two kinds:

- a **signalling channel** carries no value: a send `c!` wakes the other
  side, and a receive `c?` waits for it;
- a **message-passing channel** carries values of a type: a send `c!e`
  passes the value of `e`, and a receive `c?x` binds it to `x`: the
  [buffered channel](#buffered-channels), and the
  [synchronised channel](#synchronised-channels) `Sync Chan<T>`.

| Declaration                          | Kind            | Direction   |
|--------------------------------------|-----------------|-------------|
| `Chan c = a --> b;`                  | signalling      | `a` to `b`  |
| `Chan c = a <-> b;`                  | signalling      | both ways; see [WF2](#wf2-and-bidirectional-channels) |
| `Sync Chan c = a --> b;`             | signalling      | `a` to `b`, `a` of lower priority |
| `Sync Chan<T> c = a --> b;`          | message passing | `a` to `b`, `a` of lower priority, a `T` per call |
| `Chan c = a --> b via region<T>;`    | message passing | `a` to `b`, values of `T` |

The `Async` keyword may be omitted — a `Chan` without a leading `Sync` is
asynchronous. The arrow is always written: `Sync` channels and buffered
channels take `-->` only. Only a `Sync` channel names a type after `Chan`:
`Chan<T>` on an async channel is an error, since its values go in a
buffer, `via region<T>`. The trailing semicolon is optional.

## Fields

- **Name** — `snake_case` identifier. The same name appears in process
  expressions on the LHS of `?` / `!`.
- **Endpoints** — two *distinct* protection-domain names. Both must be
  declared in the same `.fis` file. A `Sync` channel's sender must have a
  strictly lower priority than its receiver (seL4 protected procedure
  calls run low to high).
- **Buffer** (optional, after `via`; `-->` channels only) — the
  `MemoryRegion` that holds the channel's values and the type of a value:
  `via packet_buffer_outer<int>`, a declared
  [data-layer struct](data-layer.md) (`via eth_outer_output<Slot>`), or raw
  bytes, `via ring<byte>`. The type is a struct or a scalar, never an
  array, and has at least one byte; it is the value the channel carries,
  `Σ(c)`. A struct is the channel's **communication type**, and the C
  backend types receive binders from it (`o2d?pkt` declares
  `static struct Slot pkt;`). `via` on a `<->` or `Sync` channel is a
  parse error.

## Signalling channels

A signalling channel is a Microkit notification: a pure synchronisation
point. `c!` notifies the other end; `c?` is enabled when the PD was
notified on `c`. Notifications do not queue: several sends before the
receiver runs wake it once.

A `Sync` channel is a protected procedure call from the lower-priority
PD to the higher: `c!` is `microkit_ppcall`, and the sender waits while
the receiver's `@bind(microkit.protected)` process handles `c?` and runs
to its end (see [Entry Points](../semantics/entry-points.md)). The
sender's end is marked `pp` in the SDF. A `Sync Chan<T>` carries a value
with the call (see [Synchronised channels](#synchronised-channels)); the
reply is empty. `init` makes no such call. In the UPPAAL model a call is
two handshakes: the receiver enters `protected` from where its `notified`
waits, the sender waits until `protected` ends and answers, and the
receiver goes back to where it was.

## Examples

```text
// Signalling, one way.
Chan tick = timer --> worker;

// Signalling, both ways — `Async` is the default, can be omitted.
Chan d2i = dd <-> eth_inner;
Async Chan s2o = simulate <-> eth_outer;

// Signalling, synchronous: the lower-priority eth_outer calls dd.
Sync Chan call = eth_outer --> dd;

// Message passing: buffered, a value of a declared struct.
Chan o2d = eth_outer --> dd via eth_outer_output<Slot>;

// Message passing: buffered, raw bytes.
Chan ring = eth_outer --> eth_inner via ring_buffer_outer<byte>;
```

## Buffered channels

A channel declared `Chan c = a --> b via region<T>;` is a FIFO queue of
`T` values from `a` to `b`, held in `region` as a *ring*: Lamport's
single-producer single-consumer queue, which needs no lock because each
index has one writer (the sender moves the tail, the receiver the head).

- **Layout.** A 16-byte header holding the two indices and a signal
  word, then N slots of `T`, packed. N is the channel's capacity:
  `via r<T, N>` declares it (a literal or a const), and it must be at
  least 1 and fit in the region after the header, else an error at the
  channel; without it, N is as many as fit, ⌊(size − 16) / sizeof(T)⌋, or
  2³¹ − 1 if that is smaller (the indices' bound), with a warning that the
  rest of the region is unused.
- **Order.** Values are received in the order they were sent, each once.
- **Send, `c!e`.** Copies the value of `e` into the next slot, and
  notifies the receiver if the receiver asked. A send to a full ring is
  lost: the sender goes on and no notification is sent.
- **Receive, `c?x`.** Copies the oldest value into `x`. A receive waits
  while the ring is empty, and is enabled whenever the ring holds a value,
  whatever notification woke the PD, so a receiver drains everything that
  is queued. A receive that finds the ring empty asks to be notified
  (sDDF's signalling protocol), so a receiver that is still draining costs
  the sender no system call.
- **By copy.** Values cross by copy, in both directions; neither PD holds a
  reference into the region.
- **The region.** It is **mapped into both endpoint PDs** by `fic` (`rw`,
  cached, at addresses `fic` chooses): it must not also appear in a
  `Mapping`, and it backs one channel only. Only fic's runtime reaches it:
  the generated unit exports no symbol for the region.

### A ring worked by a Pancake file

`Chan c = a --> b via region<T, N> by "ring.pnk";` is the same channel: the
same queue to a program, and the same rules. The code that moves the
indices is different: in place of fic's runtime, the four functions of
`ring.pnk` work the ring, and `fire verify` proves them with
`pancake2viper`. The model is finer too: a send or a receive on such a ring
is its loads and stores, a transition each, where on fic's own ring it is
one step. `demo/copier-pancake` is the example.

- **The file gives the code and fic the specification.** The steps a
  ring end may make are one table in `fic`. From it `fic` writes
  `include/gen/ring.vpr`, the steps as a Viper model, and
  `include/gen/ring.pnk`, a `requires` and an `ensures` for each function
  over those steps. The file includes the second and gives each function
  its two contracts.
- **The model makes the same steps.** In the model `fic` generates
  (`--emit=xta`), ring `c` is its words: `q_c.tail`, `q_c.head`, the request
  word `q_c.signalled` and the slots `q_c_val`. Each step of the table is a
  transition into a location named `<location>_<channel>_<step>`, and the
  notify a send owes is a step after its last. Two more fields are for
  queries: `q_c.length`, the count, and `q_c.sending`, true from a send's
  put until it returns. Between a put and its notify a value is in the ring
  and nothing is pending, so a query for a lost wake-up excludes
  `q_c.sending`. A take that finds its ring empty, where the C hangs, ends
  in `<location>_<channel>_empty`: ask `A[] not P.<location>_<channel>_empty`
  of it, since the other PDs go on and `A[] not deadlock` need not see it.
  The model is much larger than with fic's own ring, and is checked for one
  core.
- **The four functions**, each taking the ring's address and its capacity:
  `fic_ring_send(q, cap, v)` returns 0 if the ring was full, 1 if `v` went
  in, 2 if it went in and the receiver's request was claimed, so that the
  generated C notifies; `fic_ring_ready(q, cap)` says whether a value is
  there; `fic_ring_ask(q, cap)` does too, and on an empty ring leaves a
  request to be notified; `fic_ring_take(q, cap)` returns the oldest value,
  after a look that saw one.
- **What the file may hold.** Those four functions and
  `#include "gen/ring.pnk"`, and nothing else. Each function opens with
  fic's two contracts as fic writes them; beside them it may only `assert`.
  Its body is `var`, assignment, `if`, `return` and the four shared
  accesses `!ld32`, `!st32`, `!ldw` and `!stw`: no loop, no call, no other
  directive. `fic` rejects any other file, since a proof is worth what it
  states and the file may not change the statement. No program may import
  the file: its functions are fic's to call.
- **One word a slot.** `T` is a scalar, carried as a 64-bit word, and the
  ring stays in the first page of its region: N is at most 510.
- **One file.** Every `by` of a system names the same file.
- **One core.** The functions read and write the request word with plain
  loads and stores.

What is proved, by what, and what is assumed is in
[Ring Tests and Carried Cycles](../checks/carried-cycles.md#what-a-machine-has-checked).

## Synchronised channels

A `Sync Chan<T>` passes a `T` in the protected procedure call itself: `c!e`
copies the value of `e` into the message registers and calls, and the
receiver's `protected` process binds it with `c?x`. There is no shared
memory and no queue: one value per call, by copy, and the sender waits until
the receiver's process has run.

```text
struct Req { a: int32; b: int64; }
Sync Chan<Req> ask = client --> server;

// client.fi
evt fill: r = mk.req_make();
@bind(microkit.notified)
proc Notified() { fill -> ask!r -> Skip; }

// server.fi
@bind(microkit.protected)
proc Serve() { ask?q -> show.q -> Serve(); }
```

- **It fits in one seL4 message.** The value goes in the message registers,
  up to seL4's `seL4_MsgMaxLength`, 120 words of 8 bytes; the kernel passes
  the first 4 in hardware registers on AArch64 and the rest through the IPC
  buffer. A `T` of more than 960 bytes is an error at the channel, naming its
  size.
- **A value both ways.** `c!e` and `c?x` are required on a `Sync Chan<T>`,
  and rejected on a `Sync Chan` with no type, as on any channel that carries
  no value.

## Channel events in process bodies

Inside a process, channel events are written `chan_name '?' ident` (receive)
and `chan_name '!' expr` (send) on a message-passing channel, and
`chan_name '?'` and `chan_name '!'` on a signalling one. The
names must match exactly; typing resolves each event back to the declared
`ChannelDecl` and checks that the PD is one of its endpoints, that it may
send or receive there (either end may do both on a `<->` channel), and
that the value matches the payload type.

Channel events are the only way to a channel. Imported C or Pancake cannot
call the ring behind a buffered channel: in a `.c` import the ring is not
yet declared, and a separate driver or Pancake object that calls it fails
to link.

See [Event Declarations → Channel events](../items/event-blocks.md#channel-events)
for the inline event grammar and [Process Definitions](../items/process-blocks.md)
for how channel events sit in a process expression.

## WF2 and bidirectional channels

`fic` checks the channel dependency graph for cycles (WF2): a PD that
receives from another waits for it, and a cycle is a circular wait. A
bidirectional channel adds the edge in both directions, so every `<->`
channel is a cycle. (A cycle of buffered channels is accepted when it is
[carried](../checks/carried-cycles.md#carried-cycles); a `<->` channel is
not buffered.) `fic --check` and the image build warn on one and still
build; `--allow-wf2-cycles` (or `allow_wf2_cycles = true` in `fire.toml`)
silences the warning, deferring deadlock-freedom to an external authority
such as `fire verify`. The other `--emit` modes do not run WF2. The demos
`pingpong` and `pingpongpan` use `<->` this way. See [Well-Formedness](../checks/well-formedness.md#wf2-cycles-in-the-channel-dependency-graph)
for the check and its warning.

## Limitations

- The `Sync` modifier rejects bidirectional `<->` syntactically; sync
  bidirectional channels would require a richer call/reply protocol than
  the current implementation supports.
