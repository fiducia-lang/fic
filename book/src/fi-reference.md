# Program Implementation (`.fi`)

A `.fi` file implements one protection domain. Its filename stem must match the
PD name declared in the `.fis` file (e.g. `eth_outer.fi` implements `eth_outer`).

It contains three kinds of item, in any order:

| Item               | Purpose |
|--------------------|---------|
| `import`           | Bring in an external C or Rust source file |
| `Mapping`          | Map a memory region into this PD's address space |
| `(): { ... }`      | Constructor block: boot-time variable initialisation |

---

## `import`

Imports an external C or Rust source file and binds it to a local alias.

```text
import "path/to/file.c"  as alias;
import "path/to/file.rs" as alias;
```

Only `.c` and `.rs` extensions are accepted.

```fis
import "eth.c"     as eth;
import "driver.rs" as drv;
```

---

## `Mapping`

Maps a declared memory region into this protection domain's virtual address space.

```text
[High|Low] Mapping name(memRegion [, vaddr], "perms" [, cached]);
```

| Parameter   | Type   | Required | Default | Description |
|-------------|--------|----------|---------|-------------|
| `memRegion` | ident  | yes      | —       | Name of a `MemoryRegion` from the `.fis` file |
| `vaddr`     | hex    | no       | auto    | Virtual address; auto-allocated if omitted |
| `"perms"`   | string | yes      | —       | Permission string — see [Types](types.md) |
| `cached`    | bool   | no       | false   | Whether the mapping uses the CPU cache |

The mapping's security label must be ≥ the region's label — see [Information-Flow Rules](validation.md#information-flow-rules).

```fis
Mapping ring_buf(ring_buffer_outer, 0x3_000_000, "rw");      // fixed vaddr
Mapping pkt_buf(packet_buffer_outer, "rw", true);            // auto vaddr, cached
High Mapping secret(high_region, "r");                       // High mapping
Low  Mapping io(mmio_region, 0x2_000_000, "rw", false);     // uncached MMIO
```

From the data-diode case study:

```fis
{{#include ../../fic/tests/datadiode/eth_outer.fi:eth-outer-mappings}}
```

---

## Constructor Block

The optional constructor block initialises global variables once at boot time.

```text
(): {
    varName = mapping.vaddr;
    varName = mapping.paddr;
    varName = mapping.size;
    varName = <expr>;        // opaque — arbitrary runtime expression
}
```

Assignments whose right-hand side is exactly `mapping.field` with no arithmetic are
lowered to SDF `setvar` entries — the Microkit loader patches the named ELF symbol
before the PD starts, so the variable holds the correct address at `main()`.

| Field           | Value |
|-----------------|-------|
| `mapping.vaddr` | Virtual base address of the mapping |
| `mapping.paddr` | Physical base address of the underlying region |
| `mapping.size`  | Size in bytes of the underlying region |

Any expression beyond a bare field access (e.g. `buf.vaddr + 0x400`) is treated as
**opaque** — not emitted as a `setvar`; must be handled by the PD's own init code.

```fis
(): {
    ring_base = ring_buf.vaddr;              // setvar
    ring_phys = ring_buf.paddr;              // setvar
    ring_size = ring_buf.size;               // setvar
    tbd       = ring_buf.vaddr + 0x400;      // opaque — runtime only
}
```

From the data-diode case study:

```fis
{{#include ../../fic/tests/datadiode/eth_outer.fi:eth-outer-constructor}}
```

---

## Complete Example

A full `.fi` file from the data-diode case study (`eth_outer.fi`):

```fis
{{#include ../../fic/tests/datadiode/eth_outer.fi:eth-outer-full}}
```

A minimal example (`dd.fi`):

```fis
{{#include ../../fic/tests/datadiode/dd.fi:dd-full}}
```
