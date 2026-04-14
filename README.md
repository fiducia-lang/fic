# Fiducia Compiler (fic)

A Rust implementation of the Fiducia language compiler for embedded applications on seL4 Microkit systems.

### Installation

Download the pre-built binary from the [GitHub Releases](https://github.com/fiducia-lang/fiducia-lang/releases) page:

```bash
# Download and extract (replace <version> and <platform> accordingly)
# Platforms: linux-x86-64, macos-arm64
curl -fsSL -o fic.tar.gz \
  https://github.com/fiducia-lang/fiducia-lang/releases/download/v<version>/fic-<platform>-<version>.tar.gz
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
# Validate a project (parse, validate, typecheck — no output file)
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

# Generate a bootable Microkit image (not yet implemented)
fic path/to/project/ --emit=img --board=qemu_virt_aarch64 --profile=debug -o output.img

# Help
fic --help
```

## Version History

See the [GitHub Releases](https://github.com/fiducia-lang/fiducia-lang/releases) page.

## Contribution

Please see the [Developer Guide](fic/DEVELOPER.md) for build instructions, coding conventions, and contribution workflow.
Feel free to propose an idea in a issue and chat with us your ideas.

## License
