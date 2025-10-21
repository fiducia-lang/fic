# Information Flow Security via Type Checking in Fiducia

## Security Labels

In information flow analysis, each variable/memory region is assigned a security level:
- **Low (L)**: Publicly observable information (untrusted, low security)
- **High (H)**: Secret/confidential information (trusted, high security)

## Lattice Model (Denning 1976)

Security levels form a **lattice** structure where information flows upward:
```
    High (H)
      ↑
    Low (L)
```

**Flow Policy**: Information can only flow from Low → High, never High → Low
- This prevents **confidentiality breaches** (secrets leaking to public channels)
- Alternatively: Low → High prevents **integrity violations** (untrusted data corrupting trusted state)

## Type System Soundness

A sound information flow type system guarantees:
> **If a program type-checks, it satisfies non-interference**

**Non-interference**: High-security inputs do not affect Low-security outputs

## Type Checking Rules

### 1. Assignment Rule

```
Γ ⊢ e : τ @ ℓ₁    (expression e has type τ with label ℓ₁)
Γ ⊢ x : τ @ ℓ₂    (variable x has type τ with label ℓ₂)
ℓ₁ ⊑ ℓ₂           (ℓ₁ flows to ℓ₂, i.e., ℓ₁ ≤ ℓ₂ in lattice)
─────────────────
Γ ⊢ x = e : OK
```

**In Fiducia terms**:
- ✓ `Low x = Low_expr` → OK (L ⊑ L)
- ✓ `High x = Low_expr` → OK (L ⊑ H)
- ✓ `High x = High_expr` → OK (H ⊑ H)
- ✗ `Low x = High_expr` → **TYPE ERROR** (H ⋢ L)

### 2. Mapping Rule

When mapping a memory region to a PD:
```
mr : MemoryRegion @ ℓ₁
mapping : Mapping @ ℓ₂
ℓ₁ ⊑ ℓ₂
─────────────────────
pd.map(&mr) : Mapping @ ℓ₂
```

**Example**:
```fiducia
High Mapping ring_buffer = eth_inner.map(&ring_buffer_inner, "rw", false);  // OK
```

### 3. Field Access Rule (Mapping)

```
mapping : Mapping @ ℓ
─────────────────────
mapping.vaddr : uint_ptr @ ℓ
mapping.size : uint_ptr @ ℓ
```

### 4. Physical Address Rule (Memory Region)

```
mr : MemoryRegion @ ℓ
─────────────────────
mr.phys_addr : uint_ptr @ High
```

**Special case**: Physical addresses are always considered High security, regardless of the memory region's label, as they represent sensitive system information.

## References

1. Denning, D. E. (1976). "A Lattice Model of Secure Information Flow." Communications of the ACM.
2. Volpano, D., Irvine, C., & Smith, G. (1996). "A Sound Type System for Secure Flow Analysis."
3. Sabelfeld, A., & Myers, A. C. (2003). "Language-based Information-Flow Security." 