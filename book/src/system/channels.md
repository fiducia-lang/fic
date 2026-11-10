# Channel Declarations

```text
ChannelDecl       ::= SyncChannelDecl | AsyncChannelDecl

SyncChannelDecl   ::= 'Sync' 'Chan' ident '=' ident '-->' ident ';'?

AsyncChannelDecl  ::= 'Async'? 'Chan' ident '=' ident '-->' ident ViaClause? ';'?
                    | 'Async'? 'Chan' ident '=' ident '<->' ident ';'?

ViaClause         ::= 'via' ident '<' Type '>'
```

A *channel declaration* introduces one named communication endpoint between
two protection domains. Channels carry the events that show up inside a
process expression — `c?x` (receive) and `c!e` (send) on a buffered
channel, `c?` and `c!` on an unbuffered one. They live in `.fis` system
files; the `.fi` files reference channels by name only.

## Channel kinds

| Kind        | Direction          | Notation       | Notes                                                |
|-------------|--------------------|----------------|------------------------------------------------------|
| `SyncUni`   | Unidirectional     | `pd_a --> pd_b`| Synchronous call/reply; only the unidirectional shape is allowed, from the lower-priority PD to the higher. |
| `AsyncUni`  | Unidirectional     | `pd_a --> pd_b`| A notification, or with `via` a [buffered channel](#buffered-channels) carrying values. |
| `AsyncBi`   | Bidirectional      | `pd_a <-> pd_b`| Each side can send and receive on the same channel. Parses, but see [WF2](#wf2-and-bidirectional-channels). |

The `Async` keyword may be omitted — a `Chan` without a leading `Sync` is
asynchronous by default. The arrow is always written: `Sync` channels and
buffered channels take `-->` only.

## Fields

- **Name** — `snake_case` identifier. The same name appears in process
  expressions on the LHS of `?` / `!`.
- **Endpoints** — two *distinct* protection-domain names. Both must be
  declared in the same `.fis` file. A `Sync` channel's sender must have a
  strictly lower priority than its receiver (seL4 protected procedure
  calls run low to high); a `Sync` channel takes no `via` clause.
- **Buffer** (optional, after `via`) — the `MemoryRegion` that backs the
  channel's payload buffer and its slot type, which every buffer names:
  `via packet_buffer_outer<int>` or a declared
  [data-layer struct](data-layer.md) (`via eth_outer_output<Slot>`); a
  raw byte buffer is `via ring<byte>`. The slot type is a struct or a
  scalar, never an array, and has at least one byte; it is the value the
  channel carries, `Σ(c)`. Without `via`, the channel is a Microkit
  notification: a pure synchronisation point that carries no value. A
  buffered channel is one-way and async: `via` requires `Chan … -->`; `<->`
  and `Sync` channels have no buffer, and `via` on them is a parse error. A
  struct payload is the channel's
  **communication type**, a [data-layer struct](data-layer.md), and the C
  backend types receive binders from it (`o2d?pkt` declares
  `static struct Slot pkt;`).

  A buffer region is **implicitly mapped into both endpoint PDs** (`rw`,
  cached) at compiler-allocated vaddrs — it must not also appear in an
  explicit `Mapping`, and it may back only one channel. Each endpoint's
  generated unit declares the loader-patched symbols
  `<region>_vaddr` / `<region>_size` (and driver code may declare
  `<region>_paddr` on demand), named after the *region*, not a mapping.

  The region holds the channel's ring; see
  [Buffered channels](#buffered-channels).

The optional trailing semicolon is accepted but not required.

## Examples

```text
// Synchronous unidirectional — outer PD calls into the diode.
Sync Chan o2d = eth_outer --> dd;

// Asynchronous bidirectional — `Async` is the default, can be omitted.
Chan d2i = dd <-> eth_inner;
Async Chan s2o = simulate <-> eth_outer;

// Buffer-backed channel, typed slot.
Chan packet = eth_outer --> eth_inner via packet_buffer_outer<int>;

// Buffer-backed, raw bytes.
Chan ring = eth_outer --> eth_inner via ring_buffer_outer<byte>;
```

## Buffered channels

A channel declared `Chan c = a --> b via region<T>;` is a FIFO queue of
`T` values from `a` to `b`, held in `region` as a *ring*: Lamport's
single-producer single-consumer queue, which needs no lock because each
index has one writer (the sender moves the tail, the receiver the head).

- **Layout.** An 8-byte header holding the two indices, then
  N = ⌊(size − 8) / sizeof(T)⌋ slots of `T`, packed. N is the channel's
  capacity. A region too small for one slot after the header is an error
  at the channel.
- **Order.** Values are received in the order they were sent, each once.
- **Send, `c!e`.** Copies the value of `e` into the next slot and notifies
  the receiver. A send to a full ring is lost: the sender goes on and no
  notification is sent.
- **Receive, `c?x`.** Copies the oldest value into `x`. A receive waits
  while the ring is empty, and is enabled whenever the ring holds a value,
  whatever notification woke the PD, so a receiver drains everything that
  is queued.
- **By copy.** Values cross by copy, in both directions; neither PD holds a
  reference into the region.

A buffered channel carries data one way, but the indices carry
back-pressure the other: the sender reads the receiver's head to find a
free slot. The [Information Flow](../checks/information-flow.md) check
does not model this today.

## Channel events in process bodies

Inside a process, channel events are written `chan_name '?' ident` (receive)
and `chan_name '!' expr` (send) on a buffered channel, and `chan_name '?'`
and `chan_name '!'` on an unbuffered one, which carries no value. The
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

`fic` requires the channel dependency graph to be acyclic (WF2): a PD that
receives from another waits for it, and a cycle is a circular wait. A
bidirectional channel adds the edge in both directions, so every `<->`
channel fails the check unless `--allow-wf2-cycles` is given (or
`allow_wf2_cycles = true` in `fire.toml`), which defers deadlock-freedom to
an external authority such as `fire verify`. The demos `pingpong` and
`pingpongpan` use `<->` this way. See [Well-Formedness](../checks/well-formedness.md#wf2-the-channel-dependency-graph-is-acyclic)
for the check and its error.

## Limitations

- The `Sync` modifier rejects bidirectional `<->` syntactically; sync
  bidirectional channels would require a richer call/reply protocol than
  the current implementation supports.
