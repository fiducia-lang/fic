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
- Install the fiducia package from the dist directory, recommended to install in a python virtual envrionment.

   ```bash
   source venv/bin/activate
   pip install dist/fiducia-0.1.0-py3-none-any.whl
   ```

- Use the fiducia tools to compile or transoile your fiducia program
   ```bash
   # See all available commands
   fiducia help

   # Common commands
   fiducia compile data-diode.fi
   fiducia fi2xml data-diode.fi

   # Or use make commands (which auto-activate venv)
   make compile data-diode.fi
   make fi2xml data-diode.fi
   ```

## Examples

See `data-diode.fi` for a complete example of a data diode system specification.

## For developers

### Prerequisites

- Python 3.12 or higher 
- ANTLR 4, please follow the instructions on [ANTLR4](https://www.antlr.org) main page.

## For Developers
### Project Structure

   ```
   .
   ├── Fiducia.g4          # ANTLR grammar definition
   ├── Makefile            # Build automation and commands
   ├── grammar.md          # Language specification
   ├── README.md           # This file
   ├── data-diode.fi       # Example Fiducia program
   └── src/                # Source files
      ├── fiducia.py      # Main compiler implementation
      ├── validate.py     # Semantic validator
      └── parser/         # Generated parser files (not in git)
         ├── FiduciaLexer.py
         ├── FiduciaParser.py
         └── FiduciaListener.py
   ```

### Developing

If changes are made to the language, you will need to:
1. Edit `Fiducia.g4` and update `grammar.md`
2. Rebuild: `make parser`

While any other changes would require build the package again:
`make build` buils the parser and distributable package, needs to be uploaded to git.

You can use `make install` to intsall the new tool or activate your virtual envrionment and `pip install` it.

Though, `make all` does everything for you.

### Testing
The directory `tests` contains the test scripts and test cases.

`make test` runs all the tests

### Version Management

**Setup (one-time):**

1. **Enable GitHub Actions write permissions:**
   - Go to your repo on GitHub
   - Settings → Actions → General
   - Scroll to "Workflow permissions"
   - Select "Read and write permissions"
   - Check "Allow GitHub Actions to create and approve pull requests"
   - Click "Save"

2. **Protect main branch (recommended):**
   - Settings → Branches → Branch protection rules
   - Add rule for `main`
   - Enable "Require a pull request before merging"
   - This ensures version bumps only happen on PR merges

**Automatic (on PR merge):**
When a PR is merged to `main`, the version is automatically bumped based on the PR title:
- `[major]` in title → bumps major version (0.1.0 → 1.0.0)
- `[minor]` in title → bumps minor version (0.1.0 → 0.2.0)
- Default → bumps patch version (0.1.0 → 0.1.1)

Example PR titles:
- `"Add new feature"` → patch bump (0.1.0 → 0.1.1)
- `"[minor] Add channel validation"` → minor bump (0.1.0 → 0.2.0)
- `"[major] Breaking API change"` → major bump (0.1.0 → 1.0.0)

**Manual:**
```bash
make version-patch  # 0.1.0 -> 0.1.1
make version-minor  # 0.1.0 -> 0.2.0
make version-major  # 0.1.0 -> 1.0.0
```

This updates the version in both `pyproject.toml` and `src/fiducia.py`, creates a git commit and tag.
