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
