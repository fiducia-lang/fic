# The `fic` Compiler

`fic` is the Fiducia compiler. `fire` drives it for the common
build-and-run / verify workflows; invoke it directly to check a
project, build an image with explicit flags, or inspect any
intermediate representation.

```bash
fic <PROJECT_DIR> --board <BOARD> --build-profile <PROFILE> [-o <IMG>]   # image (default)
fic <PROJECT_DIR> --check                                               # front-end only
fic <PROJECT_DIR> --emit=<FORMAT> [-o <PATH>]                           # inspection emits
```

`PROJECT_DIR` is a directory containing exactly one `.fis` file and
one `.fi` file per protection domain (bound by filename: `eth_outer.fi`
implements PD `eth_outer`).

By default — like `rustc`, whose default output is a binary — `fic`
compiles the project to a bootable Microkit image: it runs the full
front-end, lowers to SDF, cross-compiles each PD's C file, patches the
setvars, and packs the loader, seL4 kernel, and PD ELFs into
`<project>.img`. This requires `--board` / `--build-profile` and the
`MICROKIT_SDK` / `GCC` / `LD` environment.

With `--check`, `fic` stops after the front-end — parse, name
resolution, cross-reference validation, information-flow typecheck,
WF2 acyclicity — and reports diagnostics without writing any output
(the `cargo check` of Fiducia):

```console
$ fic demo/datadiode/ --check
  ✓ Parsed 1 system + 4 program files
  ✓ Resolved names
  ✓ Validated cross-references
  ✓ Type-checked information flow
  ✓ Checked channel dependency acyclicity (WF2)
```

## `--emit` formats

`--emit` replaces the default image output with an intermediate
representation:

| Format | Output (default path) | Description |
|--------|----------------------|-------------|
| `rawast` | stdout / `-o` | Parsed AST as JSON, before validation. |
| `ast` | stdout / `-o` | Validated AST as JSON (vaddrs allocated, names resolved). |
| `c` | `<project>/build/gen/` | Generated C state machines, one translation unit per protection domain, plus `fic_types.h` for the data layer. `-o` overrides the directory. |
| `sdf` | `<project>.system` | SDF IR as XML — debug bridge for Microkit developers. |
| `dot` | `<project>.dot` | Graphviz topology graph. Render with `dot -Tpng <project>.dot -o topology.png`. |
| `xta` | `<project>.xml` | UPPAAL XTA model. Queries are user-authored — see [`fire verify`](fire-verify.md#writing-queries). |

The inspection formats (`rawast`, `ast`, `c`, `dot`) skip the WF2
check — they have no deployment target. `xta` exists precisely to
analyse cyclic systems, so it also skips WF2; image generation (the
default) and `sdf` enforce it.

## Generated C

Image generation does not compile hand-written per-PD C files.
Instead, fic lowers each protection domain's `.fi` processes into a
run-to-completion state machine — `init()` from `proc init`, and
`notified()` dispatching on the current blocking point (channel
receives, IRQ awaits) — written to `<project>/build/gen/<pd>.c`.
Files named by `import "driver.c" as alias;` are `#include`d into
that generated translation unit, so driver functions are called
directly and type-checked against their real definitions. The system
data layer (`struct` / `const` items in the `.fis`) is emitted once
as `build/gen/fic_types.h`, shared by generated and driver code.
Use `--emit=c` to inspect the generated sources without building an
image.

## Options

### `--check`

Run the front-end only; produce no artifact. Conflicts with `--emit`.

### `-o, --output <PATH>`

Override the default output path for the image or the chosen emit mode.

### `--board <BOARD>`, `--build-profile <PROFILE>`

Required for image generation (the default mode): the Microkit board
identifier (e.g. `qemu_virt_aarch64`, `kria_k26`) and build profile
(`debug` / `release`). Must match a directory under
`$MICROKIT_SDK/board/`.

### `--platform <NAME>`

Selects the active platform for `@bind` resolution — a
`[platform.<NAME>]` section in the project's `fic.toml` (which lives
next to the `.fis` and declares each platform's kernel entry points):

```toml
[platform.microkit]
entrypoints = ["init", "notified", "protected"]
```

Required for image generation when any process carries a `@bind`
annotation; inspection emits and `--check` validate annotations
structurally without it. `fire` forwards `[run.target] platform` from
`project.toml`.

### `--allow-wf2-cycles`

Skip the WF2 acyclic-channel-dependency check.

WF2 is a structural over-approximation: it rejects any cyclic channel
dependency graph, including programs that are deadlock-free under a
fair scheduler (e.g. the asymmetric dining philosophers, Hoare CSP
§2.5.4). Use this flag when deadlock-freedom is established by an
external authority — typically [`fire verify`](fire-verify.md) on the
emitted UPPAAL model.

### `--lsp`

Start the Language Server Protocol server over stdio. Only available
in builds compiled with `--features lsp`; used by the editor
integrations under `editors/`.

## Environment variables

| Variable | Needed by | Description |
|----------|-----------|-------------|
| `MICROKIT_SDK` | image generation | Path to the extracted Microkit SDK. |
| `GCC` | image generation | AArch64 cross-compiler binary. |
| `LD` | image generation | AArch64 cross-linker binary. |
| `RUST_LOG` | debugging | Log verbosity (`debug`, `info`, `warn`). |
| `RUST_BACKTRACE` | debugging | Show backtraces on panic (`1` or `full`). |

## Diagnostics

Errors are rendered as annotated source snippets with the offending
span highlighted — parse errors, duplicate names, undeclared
references, vaddr misalignment / overlaps, information-flow
violations, and WF2 cycles all point back to the `.fis` / `.fi`
source location.

## Exit status

`fic` exits `0` on success and non-zero when any pipeline stage
reports diagnostics, making it safe to use in scripts and CI.
