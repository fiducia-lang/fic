# Expressions

This chapter describes the expression grammar designed for Fiducia and
the subset that today's parser actually accepts. Expressions appear as:

- the right-hand side of assignments inside event bodies and the
  constructor block;
- the payload of a [channel send](items/event-blocks.md#channel-events) (`c!e`);
- the body of a [guard](items/process-blocks.md#guards) (`[b]`);
- arguments to sub-process calls and computation-event references.

The grammar is divided into four sub-languages: arithmetic (integer-
valued), logical (boolean / relational), boolean (lifted), and call
expressions. Only call expressions are fully implemented today. The
others are flagged 🚧 below.

```text
Expr  ::= AExpr | LExpr | BExpr | CExpr
```

## Call expressions ([`CExpr`])

```text
CExpr ::= ident '.' ident '(' (Expr (',' Expr)*)? ')'
```

A *call expression* invokes a function defined in an imported `.c` /
`.rs` file, prefixed with the import alias chosen at the
[`import` declaration](items/imports-and-mappings.md#imports). The alias
is **required** — there are no local callables in Fiducia, only
externally-implemented functions reached through an alias.

The first `ident` is the alias; the second is the function name. No
whitespace is permitted around the `.` or before the `(`:

```text
eth.send_frame()                  // OK
drv.start()                       // OK
drv .start()                      // rejected — whitespace before '.'
drv. start()                      // rejected — whitespace after '.'
drv.start ()                      // rejected — whitespace before '('
```

### Argument lists

Argument parsing is currently a stub: the parser accepts an empty `(...)`
argument list and stores `Vec::new()` for the args. Once the rest of the
expression grammar lands, arguments will be `Vec<Expr>` and the call site
shape (`eth.send_frame(pkt)`) will parse as expected.

> 🚧 *Argument parsing for call expressions is gated on the broader
> expression grammar — see [#105]. Today, only `()` is accepted; calls
> with arguments parse only inside places that do their own
> identifier-list handling (sub-process calls, computation-event
> carriers).*

[`CExpr`]: https://github.com/fiducia-lang/fic/blob/main/src/parser/expr.rs

## Arithmetic expressions ([`AExpr`])

> 🚧 *Not yet implemented — see [#105].*
>
> The designed grammar covers integer literals, variables, unary negation,
> and the standard binary arithmetic operators (`+`, `-`, `*`, `/`, `%`).
> Until the grammar lands, integer values appear in source only as
> literals at fixed positions (IRQ numbers, page sizes, sizes / phys-addrs
> in [`MemoryRegion`](system/memory-regions.md)).

[`AExpr`]: https://github.com/fiducia-lang/fic/blob/main/src/parser/expr.rs

## Logical expressions ([`LExpr`])

> 🚧 *Not yet implemented — see [#105].*
>
> The designed grammar covers comparison (`==`, `!=`, `<`, `<=`, `>`,
> `>=`) and boolean composition (`&&`, `||`, `!`). Until the grammar
> lands, [guards](items/process-blocks.md#guards) accept only `[var]` and
> `[!var]`.

[`LExpr`]: https://github.com/fiducia-lang/fic/blob/main/src/parser/expr.rs

## Boolean expressions ([`BExpr`])

> 🚧 *Not yet implemented — see [#105].*
>
> A lifted boolean form for use as a payload type, distinct from
> `LExpr` which composes other relations. Likely to merge into `LExpr`
> in the final grammar — tracked under [#105].

[`BExpr`]: https://github.com/fiducia-lang/fic/blob/main/src/parser/expr.rs

[#105]: https://github.com/fiducia-lang/fic/issues/105

## Stand-ins for unimplemented forms

Where the grammar currently lacks a construct, the surrounding parser
accepts a narrow stand-in so existing fixtures continue to parse:

| Position                            | Stand-in accepted                       |
|-------------------------------------|-----------------------------------------|
| `MemoryRegion` size / page / phys   | hex literal only                        |
| Mapping `vaddr`                     | hex literal only                        |
| `c!e` send payload                  | identifier                              |
| `irq?N` / `irq!N` IRQ number        | integer literal                         |
| Computation-event carrier args      | identifier                              |
| Sub-process call args               | identifier                              |
| Constructor RHS                     | `mapping.field` or opaque text to `;`   |
| Guard expression                    | `var` or `!var`                         |

These accept-narrow / reject-everything-else windows keep the parser
honest: every position where an expression *should* go either has a
fully-typed `Expr` (via `CExpr`) today, or accepts a clearly-restricted
shape that surfaces an error if you reach for an un-implemented form.
