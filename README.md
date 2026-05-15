# Fiducia Compiler (fic)

A Rust implementation of the Fiducia language compiler for embedded applications on seL4 Microkit systems.

### Installation

Download the pre-built binary from the [GitHub Releases](https://github.com/fiducia-lang/fic/releases) page:

```bash
# Download and extract (replace <version> and <platform> accordingly)
# Platforms: linux-x86-64, macos-arm64
curl -fsSL -o fic.tar.gz \
  https://github.com/fiducia-lang/fic/releases/download/v<version>/fic-<platform>-<version>.tar.gz
tar -xzf fic.tar.gz

# Move to a directory in your PATH
sudo mv fic /usr/local/bin/
# Or for user-local installation
mv fic ~/.local/bin/

# Verify installation
fic --version
```

### Usage

See [CHEATSHEET.md](CHEATSHEET.md) for a full command reference.

#### `fire` — build and run

`fire` reads a `project.toml` manifest, compiles the project to a Microkit bootable image via `fic`, and launches it in QEMU (or stubs out hardware deployment):

```bash
# Build and run the data-diode demo in QEMU
fire demo/datadiode/

# Build only (no QEMU launch)
fire --build-only demo/datadiode/
```

A minimal `project.toml`:

```toml
[project]
name = "datadiode"
src  = "."                    # dir with .fis/.fi files, relative to this file

[target]
board   = "qemu_virt_aarch64"
profile = "debug"

[run]
mode = "qemu"

[qemu]
# {img} is substituted with the built image path at runtime
args = [
    "-machine", "virt,virtualization=on",
    "-cpu",     "cortex-a53",
    "-serial",  "mon:stdio",
    "-device",  "loader,file={img},addr=0x70000000,cpu-num=0",
    "-m",       "size=2G",
    "-nographic",
]
```

#### `fic` — compiler

```bash
# Validate a project (parse, validate, WF2 acyclicity check, typecheck — no output file)
fic path/to/project/

# Emit the raw parsed AST as JSON (before validation)
fic path/to/project/ --emit=rawast

# Emit the validated AST as JSON
fic path/to/project/ --emit=ast
fic path/to/project/ --emit=ast -o ast.json

# Emit SDF IR as XML (seL4 Microkit system description)
fic path/to/project/ --emit=ir
fic path/to/project/ --emit=ir -o system.xml

# Emit a Graphviz DOT topology graph and render it
fic path/to/project/ --emit=dot
dot -Tpng path/to/project/project.dot -o topology.png

# Emit a UPPAAL timed-automata model + companion query file and verify
fic path/to/project/ --emit=uppaal -o path/to/project/system.xml
verifyta path/to/project/system.xml path/to/project/system.q

# Worked example — the Dining Philosophers (CSP §2.5). The symmetric
# variant deadlocks (verifyta exhibits the trace); Hoare's right-handed
# fix is deadlock-free.
fic tests/uppaal/philosophers --emit=uppaal -o /tmp/phil.xml
verifyta /tmp/phil.xml /tmp/phil.q
fic tests/uppaal/philosophers-asymmetric --emit=uppaal -o /tmp/asym.xml
verifyta /tmp/asym.xml /tmp/asym.q

# Generate a bootable Microkit image (not yet implemented)
fic path/to/project/ --emit=img --board=qemu_virt_aarch64 --profile=debug -o output.img

# Help
fic --help
```

## Language Reference

The Fiducia Language Reference is an mdBook covering `.fis` system files, `.fi`
program files, and the expression grammar. The source lives under `book/`.

```bash
# Install mdBook once.
cargo install mdbook

# Build the rendered book into book/book/index.html
mdbook build book/

# Or live-preview with auto-reload at http://localhost:3000
mdbook serve book/
```

See [CHEATSHEET.md](CHEATSHEET.md#language-reference) for the same incantation
plus the deploy-on-`main` workflow.

## Editor Support

Syntax highlighting and real-time diagnostics for `.fis` and `.fi` files in VSCode and Cursor.

1. Download `fic` and `fiducia-<version>.vsix` from the [latest release](https://github.com/fiducia-lang/fic/releases).
2. Install the extension:
   ```bash
   code --install-extension fiducia-<version>.vsix
   ```
3. Ensure `fic` is on your `PATH`, or set the binary path in settings:
   ```json
   { "fiducia.serverPath": "/path/to/fic" }
   ```

## Publications

- [CoreFi](devdoc/corefi.pdf) \[submitted to OOPSLA26\]

## Version History

See the [GitHub Releases](https://github.com/fiducia-lang/fic/releases) page.
