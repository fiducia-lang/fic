# Imports and Mappings

Two declarations sit at the top of every `.fi` file: `import` brings an
external C, Rust or Pancake source file into scope under a chosen alias,
and `Mapping` puts a [memory region](../system/memory-regions.md) declared
in the `.fis` into the protection domain's address space.

## Imports

```text
ImportDecl ::= 'import' '"' FilePath '"' 'as' ident ';'
FilePath   ::= ident '.' ('c' | 'h' | 'rs' | 'pnk')
```

An *import declaration* names the external implementation that backs the
PD's [computation events](event-blocks.md). The parser dispatches on the
extension. The alias becomes the prefix on every external call inside the
PD.

```text
import "eth.c" as eth;             // call: eth.send_frame(...)
import "dd.c" as dd;               // call: dd.forward_packet(...)
import "driver.rs" as driver;      // Rust source — same call shape
import "pingpong.pnk" as io;       // Pancake source — same call shape
```

Multiple imports are allowed, and they may interleave with mappings —
order does not matter for parsing. Each alias must be unique within the
file.

### Pancake imports and contracts

A `.pnk` import is a *Pancake leaf*. Pancake is the CakeML project's
verified systems language; a Pancake function may carry Viper contracts as
`/@ requires … @/` and `/@ ensures … @/` annotations, which the
`pancake2viper` verifier checks against the code.

Fiducia reads those contracts and uses them as the UPPAAL model's
summary of each call (`fic --emit=xta`). Where a call to a C
import is opaque — a comment in an event, the constant `0` in a guard — a
call to a Pancake function is replaced by its `ensures` clause:

```text
// pingpong.pnk
export fun 1 tally(1 r) {
    /@ requires 0 <= r && r < ROUNDS @/
    /@ ensures retval == r + 1 @/
    return r + 1;
}

// ping.fi
evt tally: rounds = io.tally(rounds);   // model: rounds = (rounds) + (1);
```

The compiler never parses Pancake itself: it preprocesses the PD's `.pnk`
imports, runs `cake --pancake --explore` — the verified compiler's own AST
listing — and reads the annotations out of that. `cake` is therefore
required for `--emit=xta` and image generation *only* when a project
imports `.pnk`.

**What the compiler checks at each call site.** The function must exist in
the PD's Pancake program, be declared `export fun`, and take the right
number of arguments (a Pancake export takes at most four machine words).
If the call's **value** is used, the function needs exactly one
deterministic `ensures retval == E`. If the call appears in a **guard**, it
must also be pure — no foreign call, no memory or shared-memory store, no
global write, transitively — because a guard may be evaluated more than
once and must have no effect.

**The contract subset.** Contracts may use integer and boolean literals,
parameters, `retval`, `old(…)`, arithmetic, comparisons, `!`/`&&`/`||`, and
the conditional `c ? a : b`. Quantifiers, `acc`, `heap`, implication and
Viper function calls are rejected with a message naming the construct — a
contract is never silently ignored.

**Non-deterministic contracts.** A contract that only *bounds* the return
value — `ensures retval == 1 || retval == 2`, or `ensures 0 <= retval &&
retval < 4` — is the environment's choice: a key press, a device status.
Where such a call's value is assigned in an event, the model binds it with a
UPPAAL `select` on the event's edge (`select sel_0 : int[1,2]`) and passes
it into the event function, so the model checker explores every admitted
value. A scattered set (`retval == 1 || retval == 4`) adds a guard narrowing
the selection. Such a function may not be used in a *guard*: assign its
value in an event and guard on the variable.

**Shared memory.** A Pancake function that reads or writes a mapped region
(`!ldw`, `!stw`) needs the region's meaning for the verifier: a
`/@ shared rw u64 NAME[addr] @/` declaration in the `.pnk` and a Viper file
with `load_NAME` / `store_NAME` method contracts, passed to pancake2viper
with `fire.toml`'s `[verify] pancake_model`. The store's `requires` is the
writer's guarantee; the load's `ensures` is the reader's reliance.

**Ghost fields carry the value into the model.** Give the cell an abstract
value in the model file — `field cmd_val: Int`, set by the store and
returned by the load — and the Pancake contracts can mention it as
`gv.cmd_val`, declared with `/@ extern field cmd_val: Int @/`. fic mirrors
every such field as a UPPAAL **global**: `ensures gv.f == E` on a called
function becomes the update `f = E` in the caller's event function, and
`ensures retval == gv.f` the deterministic summary `f`. `old(gv.f)` is the
value before the call. An FFI declaration (`/@ method ffi… @/`) may carry
such a postcondition too — an axiom about the foreign side, and the way the
model observes a value that leaves the system through an FFI call, via the
contract of the Pancake function that makes the call. Permission clauses (`acc(…)`) are recorded and
otherwise ignored. A function with such an effect may not be used in a
guard. The mapping itself — addresses, sizes, permissions — is still outside
the model (#328); its value is not.

**The data layer reaches Pancake** through a generated
`<project>_types.pnk` of `#define`s, so a contract can refer to a `.fis`
constant by name. Constants are expanded by the preprocessor before `cake`
sees them, so the model shows the folded value.

All of a PD's `.pnk` imports are concatenated in import order and
preprocessed together, forming one Pancake program per PD; the alias is a
Fiducia-level prefix only. A `pingpong.pnk` import is paired with an
optional `pingpong_ffi.c`, compiled and linked alongside, which holds the
`ffi<name>` shims the Pancake code's `@name(…)` calls need.

See [`demo/pingpongpan/`](https://github.com/fiducia-lang/fic/tree/main/demo/pingpongpan)
for a worked example.

## Mappings

```text
MappingDecl ::= SecurityLabel? 'Mapping' ident '(' region (',' vaddr)? ',' perms (',' cached)? ')' ';'

region      ::= ident                      // a MemoryRegion declared in .fis
vaddr       ::= hex                        // explicit virtual address (optional)
perms       ::= string_literal             // 'r', 'rw', 'rx', 'rwx', 'x', 'wx'
cached      ::= bool_literal               // default: true
```

A *mapping declaration* installs a `MemoryRegion` into the PD's address
space. The mapping's name derives the auto-emitted setvar symbols
(`<mapping>_vaddr`, `_paddr`, `_size`) patched into the PD's ELF — see
[Boot Initialisation](init-process.md).

### Fields

- **Security label** — `High` or `Low` prefix, default `Low`. The mapping
  inherits the region's confidentiality; the type-checker rejects a `Low`
  mapping over a `High` region. See
  [Information-flow labels](#information-flow-labels) below.
- **Name** — the mapping's own identifier. Distinct from the region's name;
  one region can have multiple mappings under different names.
- **Region** — the `MemoryRegion` declared in the `.fis` file.
- **Vaddr** (optional) — pin the mapping at a specific virtual address. If
  omitted, the loader allocates one. Hex literal.
- **Permissions** — a quoted string of `r`/`w`/`x` characters. Order and
  case are insensitive: `"rw"` and `"WR"` are equivalent. Write-only is
  rejected; at least `r` or `x` must be present. The accepted set is
  `r`, `rw`, `rx`, `rwx`, `x`, `wx`.
- **Cached** (optional, default `true`) — whether the mapping is cached
  in the CPU MMU. Device MMIO regions should be set `false` explicitly.

### Examples

```text
// Anonymous shared buffer at allocator-chosen vaddr, read-write, uncached.
Low Mapping ring_buffer(ring_buffer_outer, "rw", false);

// Same region, default cached flag (true).
Mapping packet_buffer(packet_buffer_outer, "rw");

// Pinned vaddr — useful for debugging or for binding two PDs to a
// shared layout that pre-allocates virtual addresses.
Low Mapping eth0(eth0, 0x2_000_000, "rw");

// High-side mapping. Backed by a High MemoryRegion; rejected if the PD
// or the region's label disagrees.
High Mapping eth_clk(eth_clk, 0x2_200_000, "rw");

// Read-only mapping (data-diode input).
Low Mapping input_buf(eth_outer_output, "r");
```

## Information-flow labels

Both `MemoryRegion` and `Mapping` declarations may carry a `High` or `Low`
prefix. The two-level lattice is:

```text
flows_to(Low,  Low)  = true
flows_to(Low,  High) = true       // upgrade is fine
flows_to(High, Low)  = false      // downgrade is rejected
flows_to(High, High) = true
```

In source: `Low` is the default — omitting the prefix is equivalent to
writing `Low`. Place the prefix **before** the `MemoryRegion` / `Mapping`
keyword; placing it elsewhere is a parse error.

The validator runs after parsing and rejects any mapping that violates
`flows_to(region.label, mapping.label)`. The data-diode demo uses this to
enforce one-way information flow at the type-checker.

## Validation

- Each `Mapping`'s `region` must reference a declared `MemoryRegion`.
- Permission strings must contain at least one of `r` or `x`. `"w"` alone
  is rejected.
- A pinned `vaddr` must be aligned to the region's page size.
- Mapping names are unique within the same `.fi` file.
