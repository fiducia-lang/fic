# Validation & Information Flow

## Validation Rules

The compiler enforces these constraints after parsing. Violations are reported as
diagnostics with source spans.

### Memory regions (`.fis`)

- `size` must be a multiple of `pageSize`
- `physAddr`, if given, must be aligned to `pageSize`

### Channels (`.fis`)

- Both PD names must be declared with `ProtectionDomain` in the same `.fis` file

### System declaration (`.fis`)

- Every PD name must be declared with `ProtectionDomain` in the same `.fis` file

### Mappings (`.fi`)

- `memRegion` must be declared with `MemoryRegion` in the `.fis` file
- Explicit `vaddr`, if given, must be aligned to the region's `pageSize`
- Virtual address ranges of all mappings within a PD must not overlap
  (mappings without an explicit `vaddr` are auto-allocated to a non-overlapping address)

---

## Information-Flow Rules

Fiducia enforces a two-level security lattice: `Low ≤ High`.
A mapping's label must be **≥** the label of its memory region.
This prevents confidential data from being exposed through a lower-security mapping.

| Region label | Mapping label | Allowed? |
|-------------|---------------|----------|
| `Low`       | `Low`         | ✓        |
| `Low`       | `High`        | ✓ (upward flow is safe) |
| `High`      | `High`        | ✓        |
| `High`      | `Low`         | ✗ — information leak |

```fis
// .fis
High MemoryRegion secret(0x1000);
Low  MemoryRegion public(0x1000);

// .fi
High Mapping a(secret, "r");    // OK — High ≥ High
Low  Mapping b(public, "rw");   // OK — Low ≥ Low
Low  Mapping c(secret, "r");    // ERROR: High region through Low mapping
```

From the data-diode case study, `dd.fi` uses a `Low` mapping for the input buffer
(unclassified traffic arriving from outside) and a `High` mapping for the output buffer
(confidential traffic forwarded to the inner network):

```fis
{{#include ../../fic/tests/datadiode/dd.fi:dd-full}}
```
