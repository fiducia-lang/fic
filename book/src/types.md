# Types

## Security Labels

Both memory regions (`.fis`) and mappings (`.fi`) carry an optional security label.

| Label  | Meaning               | Default |
|--------|-----------------------|---------|
| `Low`  | Public / unclassified | Yes     |
| `High` | Confidential          | No      |

If the label is omitted, `Low` is assumed.

```fis
High MemoryRegion secret(0x1000);   // confidential
MemoryRegion public(0x1000);        // Low by default
```

For flow rules, see [Information-Flow Rules](validation.md#information-flow-rules).

---

## Page Sizes

Memory region sizes and virtual addresses must align to one of two page granularities
(seL4 AArch64):

| Literal     | Size  |
|-------------|-------|
| `0x1000`    | 4 KiB |
| `0x200000`  | 2 MiB |

The page size of a `MemoryRegion` defaults to `0x1000` (4 KiB) if the second
parameter is omitted.

---

## Memory Permissions

Mappings take a quoted permission string (case-insensitive, order-insensitive):

| String   | Access              |
|----------|---------------------|
| `"r"`    | Read-only           |
| `"rw"`   | Read-write          |
| `"rx"`   | Read-execute        |
| `"rwx"`  | Read-write-execute  |
| `"x"`    | Execute-only        |
| `"wx"`   | Write-execute       |

Write-only (`"w"`) is rejected. Character order does not matter: `"wr"` equals `"rw"`.

---

## Variable Types

Types appear in constructor block variable declarations (planned feature).

**Primitive types:**

| Type     | Width      | Signed |
|----------|------------|--------|
| `int`    | arbitrary  | yes    |
| `int8`   | 8-bit      | yes    |
| `int16`  | 16-bit     | yes    |
| `int32`  | 32-bit     | yes    |
| `int64`  | 64-bit     | yes    |
| `uint`   | arbitrary  | no     |
| `uint8`  | 8-bit      | no     |
| `uint16` | 16-bit     | no     |
| `uint32` | 32-bit     | no     |
| `uint64` | 64-bit     | no     |
| `bool`   | 1-byte     | —      |
| `void`   | —          | —      |

**Pointer:** `ptr<T>` — e.g. `ptr<uint8>`, `ptr<void>`

**Struct:** any identifier not matching a primitive — e.g. `MyStruct`
