With the extensions of security labels to SDF, we enforce the following security policies via type checking.

- Mappings in a `Protection Domain` can only map to `Memory Regions` with the same level of security.

- `setvar` in a `Proteciton Domain` (PD) can only rewrite a symbol with the physical address of `Memory Region` (does not limit to the `Memory Region` mapped to this PD). 