# Boot Initialisation: `Init` Process and Auto-Setvars

Boot-time behaviour of a protection domain is expressed in two ways:

1. **Address binding** is automatic: every [`Mapping`](imports-and-mappings.md)
   exports its addresses to the imported C / Rust implementation through
   a *naming convention* (the `setvar` mechanism below). No syntax is
   required.
2. **Boot-time logic** is modelled by an ordinary
   [process](process-blocks.md) conventionally named `Init` — the
   model-level counterpart of Microkit's `void init(void)` entrypoint,
   which the imported source file implements.

> ℹ️ Earlier versions of Fiducia used a special `(): { ... }`
> *constructor block* for both purposes. It was removed in [#168];
> `(): {` is now a parse error.

[#168]: https://github.com/fiducia-lang/fic/issues/168

## The `Init` process

The boot process is conventionally named `Init`. It is an ordinary
process — `UpperCamelCase` like every other, with no special casing:

```text
proc Init() {
    setup_eth -> Skip;
}
```

Microkit calls the PD's entrypoint exactly once, before any event is
delivered. Declaring `proc Init` documents and models that boot
behaviour in the same CSP language used for event handlers; the
imported `.c` / `.rs` file provides the matching `void init(void)`
implementation.

## Auto-emitted setvars

For every mapping named `m`, the compiler emits `setvar` candidates for
three ELF symbols:

| Symbol     | Patched with                                              |
|------------|-----------------------------------------------------------|
| `m_vaddr`  | Virtual address where the mapping was installed.          |
| `m_paddr`  | Physical address of the backing region. Always linked: if the region was declared without an explicit `phys_addr`, the kernel fills it at boot. |
| `m_size`   | Region size in bytes.                                     |

Before image generation (`--emit=img`), candidates whose symbol is not
declared in the PD's compiled ELF are dropped — the implementation only
receives the symbols it declares. The Microkit loader patches the
surviving symbols before the PD starts.

```text
import "eth.c" as eth;

Low Mapping ring_buffer(ring_buffer_outer, "rw");
Low Mapping packet_buffer(packet_buffer_outer, "rw");
```

```c
/* eth.c — declared symbols are patched by the loader */
uintptr_t ring_buffer_vaddr;    /* ← ring_buffer.vaddr  */
uintptr_t ring_buffer_paddr;    /* ← ring_buffer.paddr  */
uintptr_t packet_buffer_vaddr;  /* ← packet_buffer.vaddr */
/* packet_buffer_size not declared → no setvar emitted   */
```

Pick mapping names so that `<mapping>_vaddr` matches the symbol your
implementation uses.

### Derived values

`setvar` only supports literal-substitution patching: it cannot
evaluate arithmetic. Values derived from a mapping address (for
example, an offset into a ring buffer) are computed at runtime inside
the implementation's `init` function — or, in future, in `proc Init`
once compile-time expression evaluation ([#111]) lands.

[#111]: https://github.com/fiducia-lang/fic/issues/111

## Validation

- Mapping names must be unique within a PD (checked by name
  resolution); this also guarantees the derived setvar symbols are
  unique.
- `m_paddr` is always linked: when the underlying `MemoryRegion` has an
  explicit physical address that value is patched in, otherwise the
  kernel assigns one at boot.
