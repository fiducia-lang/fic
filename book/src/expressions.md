# Expressions

This chapter describes the expression grammar `fic` actually parses.
Expressions appear as:

- the right-hand side of assignments inside event bodies;
- the payload of a [channel send](items/event-blocks.md#channel-events) (`c!e`);
- the body of a [guard](items/process-blocks.md#guards) (`[b]`);
- arguments to calls, sub-process calls, and computation-event
  carriers.

One grammar (`Expr`) covers literals, variables, calls, `sizeof`, unary
and binary operators, field access, and casts. There's no separate arithmetic
vs. logical vs. boolean sub-grammar — a boolean-*shaped* subset of
`Expr` is what's required in guard position (see below), not a
different grammar.

```text
Expr    ::= Lit | ident | CExpr | 'sizeof' '(' Type ')'
          | '(' Expr ')'                  -- grouping
          | UnOp Expr | Expr BinOp Expr
          | FieldBase '.' ident           -- field access
          | Expr 'as' Type                -- cast
FieldBase ::= ident | CExpr | FieldBase '.' ident  -- var, call, or field chain

Lit     ::= int_lit | hex_lit | bool_lit
                                        -- hex_lit allows '_' (0xFE00_0000); int_lit does not
UnOp    ::= '-' | '!' | '~'
BinOp   ::= '+' | '-' | '*' | '/' | '%'
          | '==' | '!=' | '<' | '<=' | '>' | '>='
          | '&&' | '||'
          | '&' | '|' | '^' | '<<' | '>>'
```

## Operator precedence

Loosest to tightest:

| Level | Operators              |
|-------|------------------------|
| 1     | `\|\|`                 |
| 2     | `&&`                   |
| 3     | `\|`                   |
| 4     | `^`                    |
| 5     | `&`                    |
| 6     | `==`, `!=`             |
| 7     | `<`, `<=`, `>`, `>=`   |
| 8     | `<<`, `>>`             |
| 9     | `+`, `-`               |
| 10    | `*`, `/`, `%`          |
| 11    | `as`                   |
| 12    | unary `-`, `!`, `~`    |
| 13    | field access `.f`      |
| 14    | primary atoms          |

## Names, mappings and fields

A variable is a program or body variable or a system `const`. A mapping is
not a value: `m` alone is an error, and only `m.vaddr` and `m.paddr` are
expressions, the two [addresses of a mapping](items/imports-and-mappings.md#a-mappings-addresses).
A channel is not a value either: only `c.ready` is, a `bool` that says
whether buffered channel `c`'s ring holds a value, without taking it. Only
the ring's receiver may read it. In a guard it lets a receive stand where
no other may: guarded at the head, as a *join*, and off the head, as a
*take* ([Ring Tests and Carried Cycles](checks/carried-cycles.md)); a
receive guarded by it in any other way draws the usual
[warning](checks/well-formedness.md#the-notified-handler-is-receive-headed).
In the guard of a join, a test that finds its ring empty also asks the
sender for a notification, as a receive on an empty ring does; everywhere
else `c.ready` only looks.
Any other `x.f` is field access on a struct value (a variable, a call, or
a chain of fields). Field access binds tighter than a unary operator:
`!s.ok` is `!(s.ok)`, `!c.ready` is `!(c.ready)` and `-s.a` is `-(s.a)`.

A constant subexpression is folded at compile time in the checked
arithmetic of its type; a constant that overflows is a compile error, not
a wrapped value.

## Casts

`e as T` converts an integer or an address to another integer type or to
`Address`, explicitly: fic never widens or narrows on its own, so
`m.vaddr + w` with `w: uint32` is an error and `m.vaddr + w as uint` is the
way to write it. The semantics are Rust's: widening is lossless, narrowing
is modulo 2ⁿ (`300 as uint8` is `44`, `200 as uint8 as int8` is `-56`), and
a constant cast folds at compile time. `as` binds tighter than every binary
operator and looser than unary: `-x as uint` is `(-x) as uint`. A cast to
`bool`, to a struct or to an array is rejected, as is a cast of one.

## Call expressions ([`CExpr`])

```text
CExpr ::= ident '.' ident '(' (Expr (',' Expr)*)? ')'
```

A *call expression* invokes a function exported by an imported `.c`, `.h`
or `.pnk` file, prefixed with the import alias chosen at the
[`import` declaration](items/imports-and-mappings.md#imports). The alias
is **required** — there are no local callables in Fiducia, only
externally-implemented functions reached through an alias.

The first `ident` is the alias; the second is the function name. No
whitespace is permitted around the `.` or before the `(`:

```text
eth.send_frame()                  // OK
eth.send_frame(pkt, len)          // OK — arguments are full Expr, comma-separated
drv .start()                      // rejected — whitespace before '.'
drv. start()                      // rejected — whitespace after '.'
drv.start ()                      // rejected — whitespace before '('
```

[`CExpr`]: https://github.com/fiducia-lang/fic/blob/main/src/parser/expr.rs

## Guard expressions

A [guard](items/process-blocks.md#guards) (`[b] P`) requires a
*boolean-shaped* `Expr` — arithmetic like `[a + b]` is rejected at parse
time, since a guard must denote a yes/no decision, not a value. Boolean-shaped means:
a boolean literal, a variable, a call, a field access, a `!`-negated
boolean-shaped expression, or a comparison/`&&`/`||` combination of
boolean-shaped expressions.

```text
[a + b == c]              // OK — comparison of arithmetic is boolean-shaped
[eth.is_forward()]         // OK — call
[!flag && ready]           // OK — negation + conjunction
[true]                     // OK
[a + b]                    // rejected — arithmetic isn't boolean-shaped
```

A call in a guard must be side-effect free, because the generated C may
evaluate a guard more than once. For a Pancake function with a contract,
`fic --check` and `--emit=xta` reject a call whose contract is impure.
