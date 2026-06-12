# Data Layer: Structs and Constants

```text
StructDecl ::= 'struct' UIdent '{' Field* '}'
Field      ::= ident ':' Type ';'
ConstDecl  ::= 'const' UPPER_IDENT ':' Type '=' Expr ';'
```

The *data layer* is the system-wide vocabulary shared by every
protection domain: payload struct types and layout constants. It lives
as flat, top-level items in the `.fis` file — like the rest of the
system description, declarations are visible to every `.fi` program
with no import ceremony.

```text
struct Packet {
    id: uint32;
    length: uint16;
    payload: uint8;
}

const RBD_COUNT: int = 64;
const RING_BYTES: int = RBD_COUNT * sizeof(Packet);
```

## Structs

- Names use `UpperCamelCase` by convention.
- Fields are flat — primitives or other declared structs; no collection
  types, no pointers.
- **No recursion**: a struct may not contain itself, directly or
  indirectly. This guarantees `sizeof` is computable at compile time by
  recursive field traversal.
- Fields must have **fixed-width** types (`uint32`, not `int`) so the
  layout is well-defined.
- Struct names are usable wherever a type is expected — variable
  declarations, [typed channel buffers](channels.md) (`via buf<Packet>`),
  and `sizeof`.

## Constants

- Names use `SCREAMING_SNAKE_CASE` by convention; a declared type is
  required.
- The right-hand side is a full [expression](../expressions.md), folded
  at **compile time** (rustc-style, before any lowering). The const
  subset covers: literals, references to *previously declared*
  constants, `sizeof(T)`, and unary/binary arithmetic, bitwise, shift,
  comparison, and logical operators.
- Function calls, runtime variables, and field access are rejected in
  const position. Forward references between constants are errors —
  declare in dependency order.
- The folded value must match the declared type (`bool` constants take
  boolean values; integer-family types take integers).

## Global state

There is deliberately **no** global-variable form. In CoreFi, global
state is exactly the channel-buffer view: shared mutable data lives in
declared [memory regions](memory-regions.md), mapped explicitly into
the PDs that may touch it and labelled for information flow. A shared
scalar is a typed slot of a declared region — never an ambient global.
