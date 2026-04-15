# System Description (`.fis`)

A `.fis` file declares the system-wide resources and topology.
It contains four kinds of declaration, in any order:

| Declaration       | Purpose |
|-------------------|---------|
| `MemoryRegion`    | A named region of physical memory |
| `ProtectionDomain` | An isolated execution domain |
| `Chan`            | A communication channel between two PDs |
| `System`          | Which PDs run in parallel |

---

## `MemoryRegion`

Declares a shared memory region that can be mapped into one or more protection domains.

```text
[High|Low] MemoryRegion name(size [, pageSize] [, physAddr]);
```

| Parameter  | Type | Required | Description |
|------------|------|----------|-------------|
| `size`     | hex  | yes      | Total size in bytes; must be a multiple of `pageSize` |
| `pageSize` | hex  | no       | `0x1000` (4 KiB, default) or `0x200000` (2 MiB); use an empty slot (`,`) to skip and still supply `physAddr` |
| `physAddr` | hex  | no       | Fixed physical address for MMIO; must be page-aligned |

If the security label is omitted, `Low` is assumed.

```fis
MemoryRegion buf(0x1000);                        // 4 KiB, Low, auto phys
High MemoryRegion secret(0x200000, 0x200000);    // 2 MiB large page, High
MemoryRegion mmio(0x1000, 0x1000, 0xFE00_0000);  // MMIO at fixed phys addr
MemoryRegion dev(0x1000, , 0xFE00_0000);         // skip pageSize (default 4 KiB)
```

From the data-diode case study:

```fis
{{#include ../../fic/tests/datadiode/datadiode.fis:datadiode-memory-regions}}
```

---

## `ProtectionDomain`

Declares an isolated execution domain (seL4 protection domain).

```text
ProtectionDomain name(priority [, irq [, budget [, period]]]);
```

| Parameter  | Type    | Required | Default  | Description |
|------------|---------|----------|----------|-------------|
| `priority` | decimal | yes      | —        | Scheduling priority, 0–254 |
| `irq`      | decimal | no       | none     | Hardware interrupt number |
| `budget`   | decimal | no       | 1000     | Scheduling budget in microseconds |
| `period`   | decimal | no       | = budget | Scheduling period in microseconds |

Any optional parameter can be skipped by leaving its slot empty (consecutive commas):

```fis
ProtectionDomain pd(100);                  // priority only
ProtectionDomain driver(200, 33);          // priority + IRQ
ProtectionDomain rt(250, 10, 500, 2000);   // all four
ProtectionDomain pd(100, , 500);           // skip IRQ, set budget
ProtectionDomain pd(100, , , 2000);        // skip IRQ and budget, set period
```

From the data-diode case study:

```fis
{{#include ../../fic/tests/datadiode/datadiode.fis:datadiode-pds}}
```

---

## `Chan`

Declares a communication channel between two protection domains.

```text
[Async] Chan name = pdA <-> pdB;     // async bidirectional
[Async] Chan name = pdA --> pdB;     // async unidirectional
   Sync Chan name = pdA --> pdB;     // sync unidirectional
```

| Form | Direction | Delivery |
|------|-----------|---------|
| `<->` | both ways | async notification |
| `-->` with `Chan` / `Async Chan` | A → B only | async notification |
| `-->` with `Sync Chan` | A → B only | synchronous call/reply |

The `Async` keyword is optional for async channels — `Chan` without `Sync` is always async.
The trailing `;` is optional.

```fis
Chan link = client <-> server;       // async bidirectional
Chan tx = producer --> consumer;     // async unidirectional
Async Chan out = sender --> recv;    // explicit Async keyword
Sync Chan rpc = caller --> handler;  // synchronous call
```

From the data-diode case study:

```fis
{{#include ../../fic/tests/datadiode/datadiode.fis:datadiode-channels}}
```

---

## `System`

Lists the protection domains that run in parallel.
Every name referenced here must be declared with `ProtectionDomain`.

```text
System = pd1 ||| pd2 ||| pd3;
```

`|||` is the parallel composition operator. At least one PD is required.

```fis
{{#include ../../fic/tests/datadiode/datadiode.fis:datadiode-system}}
```

---

## Complete Example

The full data-diode system description:

```fis
{{#include ../../fic/tests/datadiode/datadiode.fis:datadiode-full}}
```
