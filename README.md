# fiducia-lang
This repo hosts the sources to the Fiducia language: the design, parser, compiler and examples.

## Design Goals
- We will treat (shared) `memory region`s and `mapped memory regions` in `protection domains` (short as `PD`) as objects for capability resources where security levels, i.e. `High` and `Low` are labeled.
- Default security policies are enforced via type checking over (shared) `memory region` and their mappings pointers (a.k.a. `mapped memory regions`) in each `protection domain`.
- `Channel`s are the orchestration of communications among `protection domains` where system level (inter-PD) of **information flow** is implemented, assuming isolation of memories among PDs is enforced by seL4 kernel.
- Information flow within a PD, where we would call it, **local information flow** should be potentially revealed by code-level taint analysis which is not in the scope of Fiducia language design for now.

## Language Specification

See [grammar.md](grammar.md) for the up-to-date language specification.

## For Users
- Install the fiducia package from the dist directory, recommended to install in a python virtual environment.

   ```bash
   source venv/bin/activate
   pip install dist/fiducia-0.2.1-py3-none-any.whl
   ```

- Use the `fic` compiler to compile your Fiducia program
   ```bash
   # Compile and validate
   fic datadiode.fi

   # Generate SDF
   fic datadiode.fi --emit=sdf

   # Generate SDF with custom output
   fic datadiode.fi --emit=sdf -o output.system

   # Or use make commands (which auto-activate venv)
   make compile datadiode.fi
   make sdf datadiode.fi
   ```

## Examples

See `datadiode.fi` for a complete example of a data diode system specification.

## For Developers

### Prerequisites

- Python 3.12 or higher 
- ANTLR 4, please follow the instructions on [ANTLR4](https://www.antlr.org) main page.
- ```make parser```

### Project Structure

   ```
   .
   ├── Fiducia.g4          # ANTLR grammar definition
   ├── Makefile            # Build automation and commands
   ├── README.md           # This file
   ├── pyproject.toml      # Python package configuration
   ├── grammar.md          # Language specification
   ├── datadiode.fi        # Example Fiducia program
   ├── tests/              # Test files and scripts
   └── src/                # Source files
       ├── fiducia.py      # Main compiler implementation
       ├── allocator.py    # Address and channel ID allocation
       ├── lower.py        # AST lowering to system structures
       ├── structure.py    # Data structures for system representation
       └── validate.py     # Semantic validator
   ```

### Developing
If changes are only made to the language, you will need to:
1. Edit `Fiducia.g4` and update `grammar.md`
2. Rebuild: `make parser`
3. Debug: use ANTLR tools to explore the parser, e.g., 

   ```bash
   antlr4-parse Fiducia.g4 program <filename>.fi
   ```

If changes are made to the tools, you might rebuild the tool by `make dist`

Before you submit a PR, it is recommended a clean rebuild via
`make build`. The distributable package needs to be uploaded to git.

You can use `make install` to install the new tool or activate your virtual environment and `pip install` it.

Though, `make all` does everything for you.

### Testing
The directory `tests` contains the test scripts and test cases.

`make test` runs all the tests
