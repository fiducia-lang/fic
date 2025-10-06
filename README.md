# fiducia-lang
This repo hosts the sources to the Fiducia language: the design, parser, compiler and examples.

## Design Goals
- We will treat (shared) `memory region`s and `mapped memory regions` in `protection domains` (short as `PD`) as objects for capability resources where security levels, i.e. `High` and `Low` are labeled.
- Default security policies are enforced via type checking over (shared) `memory region` and their mappings pointers (a.k.a. `mapped memory regions`) in each `protection domain`.
- `Channel`s are the orchestration of communications among `protection domains` where system level (inter-PD) of **information flow** is implemented, assuming isolation of memories among PDs is enforced by seL4 kernel.
- Information flow within a PD, where we would call it, **local information flow** should be potentially revealed by code-level taint analysis which is not in the scope of Fiducia language design for now.

## Language Specification

See [grammar.md](grammar.md) for the up-to-date language specification.

## Installation

### Prerequisites

- Python 3.6 or higher
- ANTLR 4, please follow the instructoins on [ANTLR4](https://www.antlr.org) main page.

### Setup

1. **Setup Python Virtual Environment and Install Required Packages**

   ```bash
   python3 -m venv .venv
   source .venv/bin/activate
   pip install -r requirements.txt
   ```

2. **Check ANTLR 4 Install**
   ```bash
   antlr4
   ```

If this gives you and error downloading antlr, you may want to update your Python SSL certificates:

   ```bash
   /Applications/Python\ 3.13/Install\ Certificates.command
   ```

3. **Generate Parser:**
   ```bash
   make build
   ```

## For Users

To see all available commands and options:
```bash
make help
```

Common commands:
```bash
make parse data-diode.fi
make validate data-diode.fi
make compile data-diode.fi
```

## Examples

See `data-diode.fi` for a complete example of a data diode system specification.

## For Developers
### Project Structure

```
.
├── Fiducia.g4          # ANTLR grammar definition
├── Makefile            # Build automation and commands
├── grammar.md          # Language specification
├── README.md           # This file
├── data-diode.fi       # Example Fiducia program
├── src/                # Source files
│   ├── fiducia.py      # Main compiler implementation
│   └── validate.py     # Semantic validator
└── build/              # Generated parser files (not in git)
    ├── FiduciaLexer.py
    ├── FiduciaParser.py
    └── FiduciaListener.py
```

### Development Workflow

**Developping new language features:**
1. Edit `Fiducia.g4` and update `grammar.md`
2. Rebuild: `make clean && make build`
3. Test: `make compule <file>`

**Adding validation rules:**
1. Add `_validate_*` method in `src/validate.py`
2. Call it from appropriate `exit*` method
3. Create test `.fi` file in `tests/` with `// Expected: N errors` or `// Expected: No errors`
4. Verify: `make test`
