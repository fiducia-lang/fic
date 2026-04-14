# Introduction

Fiducia is a system-architecture language for [seL4 Microkit](https://trustworthy.systems/projects/microkit/)
embedded systems. It separates *system structure* (memory, isolation domains, channels) from
*per-domain behaviour* (imported C/Rust code, memory mappings, boot-time initialisation), then
compiles both into the System Description Format (SDF) XML consumed by Microkit.

## Project Layout

A Fiducia project is a directory containing:

- Exactly **one** `.fis` file — the system description
- **One** `.fi` file per protection domain named in the `System` declaration

The filename stem of each `.fi` file must match its protection domain name exactly
(e.g. `eth_outer.fi` implements the PD named `eth_outer`).

```text
my_project/
  system.fis          # system description
  eth_outer.fi        # implements PD eth_outer
  eth_inner.fi        # implements PD eth_inner
  dd.fi               # implements PD dd
```

Compile a project with:

```bash
fic path/to/my_project/
```

## A Minimal Example

A single-PD system mapping a UART register:

**`wordle.fis`**

```fis
{{#include ../../fic/tests/microkit_tutorial/wordle.fis:wordle-full}}
```

**`serial_server.fi`**

```fis
{{#include ../../fic/tests/microkit_tutorial/serial_server.fi:serial-server-full}}
```

## Comments

Both `.fis` and `.fi` files support C-style comments:

```text
// line comment
/* block comment */
```

## Numeric Literals

Addresses, sizes, and priorities are written as integer literals:

| Form        | Example            |
|-------------|--------------------|
| Decimal     | `100`, `254`, `1000` |
| Hexadecimal | `0x1000`, `0x200000`, `0xFE00_0000` |

Underscores are allowed as digit separators in hex: `0x3_000_000`, `0x5b04_0000`.
