# Event Declarations

```text
EventDecl   ::= 'evt' ident Carriers? ':' Body
Body        ::= Statement | '{' Statement* '}'
Carriers    ::= ('.' '|' Param (',' Param)* '|')+
Param       ::= ident ':' Type
```

An *event declaration* introduces one named atom of computation at the
top level of a `.fi` file using the `evt` keyword. Processes reference
it by name on the left of a prefix (`my_event -> ...`).

`evt` declarations and `proc` definitions may appear in any order in a
`.fi` file: a process can use an event declared below it.

Computation events are one of three event kinds in CoreFi (paper §4.2);
the other two — *channel events* (`c?x` / `c!e`, or `c?` / `c!`) and *hardware-interrupt
events* (`irq?N` / `irq!N`) — are inline atoms that appear in process
bodies and have no top-level declaration.

## Computation events

A computation event is a named, atomic block of [statements](variable-declarations.md):
assignments and external calls, plus optional carrier parameters. The
block executes as a single transition in the labelled-transition system —
processes can prefix on it (`my_event -> ...`) but cannot observe it
mid-flight.

Names follow `snake_case` and start with a lowercase letter. This both
signals intent and lets the parser disambiguate between a computation
event reference and a sub-process reference (which uses `UpperCamelCase`).

### Body

After the `:`, the body is either one [statement](variable-declarations.md)
(a local variable declaration, an assignment, an external function call or
[debug output](#debug-output)),
ending at its `;`, or any number of statements in braces. Either way the
body ends where it says, so what follows it is never read as part of it: a
global declared below an event stays a global.

```text
// One statement: no braces, ends at its ;
evt setup_eth: eth.eth_setup();

// Several statements: braces.
evt handle_packet.|size: int|: {
    local_buf: int;
    local_buf = eth.alloc(size);
    counter = counter + 1;
}
```

### Debug output

```text
Dbg    ::= 'dbg' '(' (DbgArg (',' DbgArg)*)? ')' ';'
DbgArg ::= text_literal | Expr
```

`dbg` prints its arguments in order, then a newline. A text literal is
printable ASCII between double quotes, with the escapes `\\`, `\"`, `\n`
and `\t`. Any other argument is an expression of an integer type, or a
`bool`, which prints as `true` or `false`.

```text
evt tally: {
    dbg("round ", rounds);
    rounds = io.tally(rounds);
}
```

`dbg` is for debugging only. The model leaves it out, so no argument may
call a function: removing the `dbg` must not change what the event does.
Put a `dbg` in an event that does other work, as above. An event that only
prints does nothing in the model, and `fic` warns about it.

Each line starts with the name of the protection domain that printed it,
then `: `, so `dbg("round ", rounds);` in `ping` prints `ping: round 3`.
An integer prints in decimal at its full width, a signed one with its
sign: `-1` prints `-1`, and every `uint64` prints in full; a `bool`
prints `true` or `false`. fic's runtime, `filib`, which every protection
domain links, writes each byte as it comes, so lines from protection
domains running at once can interleave on the shared console.

All output is the `.fi`'s. By convention, imported C and Pancake use
neither Microkit nor seL4 directly: no `microkit.h` or `sel4/…` include,
no `microkit_…` or `seL4_…` call, no `@microkit_…` FFI, in the import or
in the C linked beside it (a header's source, a Pancake file's FFI shims).
A channel operation or a print there would be invisible to the model, so
what `fire verify` proves would not be about the system that runs. `fic`
does not check this yet.

### Carriers

```text
evt handle_packet.|size: int|:                  // single carrier
evt ack.|chan: int, slot: int|:                 // grouped carriers
evt ack.|chan: int|.|slot: int|:                // chained carriers (equivalent)
```

*Carriers* are parameters supplied by the invoking process. The
syntax uses pipes (`.|...|`) — chosen over parentheses so the visual
boundary is distinct from sub-process parameter lists. Multiple carriers
may be **grouped** in a single `.|x: int, y: int|` clause or **chained**
across multiple `.|x: int|.|y: int|` clauses; both forms behave
identically.

Inside the body, carriers are read like any other variable: passed to
external calls (`eth.handle_rx(idx)`) or read in expressions
(`local_buf = eth.alloc(size)`). They are **read-only**; assigning one is
an error. Three kinds of variable names can appear in an event body:

| Kind    | Declared in                           | Writable |
|---------|---------------------------------------|----------|
| Global  | Top-level of the `.fi` file           | yes      |
| Carrier | The event's `.|name: type|` clause    | no       |
| Local   | Inside the body via `name: Type;`     | yes      |

An event sees its own locals and carriers, then the program's globals and
the system's constants, never a process variable; lookup and shadowing
are in [Scopes](variable-declarations.md#scopes). To carry
mutable state across event invocations, use a [global](variable-declarations.md);
to carry mutable scratch within one invocation, declare a local variable.

### Referencing an event

```text
EventRef ::= ident ('.' ident)*
```

A process runs an event by naming it, followed by one `.ident` per
carrier, written without whitespace around the dots. The identifiers are
the process's own variables (a parameter, a receive binder, a declaration
or a global), supplied in the order the event declares its carriers:

```text
evt forward.|pkt: Slot|: { ... }
evt ack.|chan: int, slot: int|: eth.ack_slot(chan, slot);

proc Relay(pkt: Slot, c: int, s: int) {
    forward.pkt -> ack.c.s -> Skip;
}
```

### Examples

```text
// No carriers — the event is a fixed call.
evt setup_eth: eth.eth_setup();

// Single carrier, single-statement body — idx is the carrier.
evt read_frame.|idx: int|: eth.handle_rx(idx);

// Several statements, in braces — size carrier passed to alloc.
evt handle_packet.|size: int|: {
    local_buf: int;
    local_buf = eth.alloc(size);
    counter = counter + 1;
}

// Multiple carriers, grouped form.
evt ack.|chan: int, slot: int|: eth.ack_slot(chan, slot);

// Same event, chained carrier form (equivalent).
evt ack.|chan: int|.|slot: int|: eth.ack_slot(chan, slot);
```

### Empty-body events

`evt noop: {}` is an event with no statements. Useful as a placeholder
while a process expression is being prototyped.

## Channel events

```text
ChannelEvent ::= ident '?' ident?            // c?x / c? — receive
              |  ident '!' Expr?             // c!e / c! — send
```

A *channel event* is an atomic communication action between two protection
domains. The channel name on the LHS is resolved against the [`Chan`
declarations](../system/channels.md) in the surrounding `.fis`.

Channel events appear inline inside [process expressions](process-blocks.md)
— they have no top-level declaration.

A channel carries a value if and only if it has a buffer (`via r<T>`),
whose type `T` is the value's. On a buffered channel the receive form
`c?x` binds the incoming value to `x` for the rest of that prefix only
(`c?x -> P`): the binder is gone at the next `;`, and a referenced
process does not see it unless it is passed as an argument
(`c?x -> Drain(x)`). The send form `c!e` transmits the expression `e`,
of type `T`. An unbuffered channel is a Microkit notification, which
carries no value: its events are `c?` and `c!`, and a value or binder on
it is an error (`channel 'ball' has no buffer, so it carries no value`),
as is leaving one off a buffered channel.

### No selective receive

The RHS of `?` is always a single identifier (a binder), never a value
pattern. Traditional CSP / CSP# accepts `c?ACK` as "wait only for the
message `ACK`", but Fiducia rejects this: it can deadlock when no sender
ever produces the matching value, conflicting with CoreFi's deadlock-
freedom story (paper §4.1 Wf1). The same expressiveness is recovered by
binding then guarding:

```text
// Recommended.
c?msg -> [msg == ACK] handle_ack -> Skip [] [msg == NACK] handle_nack -> Skip
```

### Send-payload style

The RHS of `!` accepts any `Expr` — the parser does not reject a call
expression there today. The **recommended** style is still to keep
channel events as pure-communication atoms: bind a call's result in a
[computation event](#computation-events) first, then send the bound
variable, rather than calling directly in send position. This keeps
side-effecting work legible as its own step in the process algebra,
even though the grammar itself doesn't enforce it:

```text
// Discouraged (parses, but buries a side-effecting call in a
// communication event):
// c!eth.get_packet()

// Recommended: bind, then send (pkt is a global variable).
evt get_pkt: pkt = eth.get_packet();
proc P() { get_pkt -> c!pkt -> ... }
```

## Hardware-interrupt events

```text
IRQEvent ::= 'irq' '?' integer_literal       // irq?N — await
          |  'irq' '!' integer_literal       // irq!N — acknowledge
```

A *hardware-interrupt event* is a special-cased channel event on the
reserved channel name `irq`. The integer is the IRQ number declared on
the [protection domain](../system/protection-domains.md). `irq?N` blocks
until the IRQ fires; `irq!N` acknowledges the IRQ back to the kernel. The
literal is not checked against the IRQ the protection domain declares: a
mismatch is not reported.

Like channel events, IRQ events appear only inside process expressions
and have no top-level declaration:

```text
proc Notified() { irq?159 -> Handle_eth(); irq!159 -> Notified(); }
```

> 🚧 *`self.IRQ` syntax is planned ([#164]) — `irq?self.IRQ` / `irq!self.IRQ`
> will resolve the protection domain's IRQ number without a magic literal.*

[#164]: https://github.com/fiducia-lang/fic/issues/164
