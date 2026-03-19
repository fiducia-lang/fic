# Fiducia Compiler (fic)

A Rust implementation of the Fiducia language compiler for embedded applications on seL4 Microkit systems.

Developpers please refer to [Developer Guide](fic/DEVELOPER.md) — build, test, benchmark, contribute.

## For Users

### Installation

Download the pre-built binary from the `dist/` folder:

```bash
# Download and extract
tar -xzf dist/fic-<version>.tar.gz

# Move to a directory in your PATH
sudo mv fic /usr/local/bin/
# Or for user-local installation
mv fic ~/.local/bin/

# Verify installation
fic --version
```

### Usage

```bash
# Compile a project directory (one .fis + .fi files per PD)
fic path/to/project/

# Dump the parsed AST as JSON
fic path/to/project/ --emit=rawast
fic path/to/project/ --emit=ast -o rawast.json

# Dump the validated AST as JSON
fic path/to/project/ --emit=ast
fic path/to/project/ --emit=ast -o ast.json

# Generate bootable image from a project
fic path/to/project --emit=img --board=qemu_virt_aarch64 --profile=debug -o output.img

# Help manual
fic -h
```

The compiler takes a project directory as input. A project directory contains exactly one `.fis` file (system specification) and one `.fi` file per protection domain (filename = PD name).

| Input        | Description                                                          |
| ------------ | -------------------------------------------------------------------- |
| `directory/` | Parse, validate, and typecheck a project (one `.fis` + `.fi` per PD) |

## Version History

- **v0.6.\***
  - v0.6.3 — Convert to Microkit IR Format for System Descriptions
  - v0.6.2 — Error refactoring: rename ParseError → Diagnostic, move to crate root, clean up imports and code style
  - v0.6.1 — Auto-allocate missing virtual addresses, accept any permission char order, rename Project → Fiducia
  - v0.6.0 — Information-flow typechecking, directory-only compilation, validate/typecheck benchmarks
- **v0.5.0** - Data validation pass, `--emit=ast` JSON output, project directory input, criterion benchmarks
- **v0.4.0** - Migrated to winnow parser (removed ANTLR4 dependency)
- **v0.3.0** - Full `.fis` file support with parser, lowering, and SDF XML generation
- Earlier versions focused on data structures and XML generation only

## Contribution

Please see the [Developer Guide](fic/DEVELOPER.md) for build instructions, coding conventions, and contribution workflow.
Feel free to propose an idea in a issue and chat with us your ideas.

## License
