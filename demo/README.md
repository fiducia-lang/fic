# Fiducia Demos

Each subdirectory here is a self-contained Fiducia project. Build any of
them with `fic <demo>/ --emit=img` and run with QEMU (see
[CONTRIBUTING.md](../CONTRIBUTING.md) for one-time toolchain setup).

| Demo | Source | What it demonstrates |
|------|--------|----------------------|
| [Data Diode](datadiode/README.md) | `datadiode/` | Static information-flow control: `Low → High` only, enforced by Fiducia's type checker. |
| [Dining Philosophers](philosophers/README.md) | `philosophers/` | CSP process algebra: prefix, external choice, guarded choice, parallel composition (`|||`), deadlock-freedom by construction (Hoare §2.5). |

## Build a demo

```bash
# Set up toolchain env once.
source env.sh

# Compile any demo to a bootable image.
fic datadiode/    --emit=img --output=datadiode.img
fic philosophers/ --emit=img --output=philosophers.img

# Run with the QEMU args from each demo's project.toml.
qemu-system-aarch64 ...   # see datadiode/README.md or philosophers/README.md
```

Or, with the Nix dev shell:

```bash
nix develop
fic demo/datadiode/    --emit=img
fic demo/philosophers/ --emit=img
```

## Inspect a demo without building

`fic` can stop after the parse / lower stages and print intermediate
forms — useful for sanity-checking a project before pulling in the
cross-toolchain:

```bash
fic demo/philosophers/                  # parse + validate + typecheck only
fic demo/philosophers/ --emit=ast       # AST as JSON
fic demo/philosophers/ --emit=ir        # SDF XML
fic demo/philosophers/ --emit=dot       # Graphviz topology
```

The `--emit=img` path additionally invokes the AArch64 cross-compiler
and the Microkit linker, so it requires `MICROKIT_SDK`, `GCC`, and `LD`
to be set per [CONTRIBUTING.md](../CONTRIBUTING.md).
