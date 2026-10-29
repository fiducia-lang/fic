# Fiducia VSCode Extension

Syntax highlighting, syntax-error diagnostics and hover for `.fis` and `.fi` files in VSCode and Cursor.

## User Installation

Download `fiducia-<version>.vsix` from the [latest release](https://github.com/fiducia-lang/fic/releases) and install:

```bash
code --install-extension fiducia-<version>.vsix
```

## Development Setup

To work on the extension itself:

1. Build the language server:
   ```bash
   cargo install --path fic-lsp
   ```

2. Install the extension's dependencies and compile:
   ```bash
   cd editors/vscode
   npm install && npm run compile
   ```

3. Symlink the extension into your editor's extensions directory:
   ```bash
   # VSCode
   ln -s /path/to/fic/editors/vscode ~/.vscode/extensions/fiducia

   # Cursor
   ln -s /path/to/fic/editors/vscode ~/.cursor/extensions/fiducia
   ```

4. Reload the window (`Cmd+Shift+P` → `Developer: Reload Window`)

5. Open any `.fis` or `.fi` file — syntax highlighting, syntax-error diagnostics and hover apply automatically.

## LSP Server

The extension launches the standalone `fic-lsp` binary as a language server over stdio. On any file change the server re-parses the project's `.fis` and `.fi` files (open buffers over disk) and reports syntax errors as red squiggles. Resolution and type errors are not reported yet: the compiler's front end reads a project directory and returns its errors as text, so they carry no span for the server to mark. `fic --check` and `fire build` report them.

`fic-lsp` also serves `textDocument/semanticTokens/full`: highlighting is classified by `fic-lsp`'s own tokenizer (`fic-lsp/src/tokenize.rs`), which reuses the compiler's keyword/symbol tables (`src/parser/lexer.rs`) instead of a second hand-maintained grammar. Semantic tokens layer on top of (and can override, depending on your theme) the static TextMate grammars below.

`fic-lsp` also serves hover: hovering a channel endpoint, a `System = ...` PD reference, or a mapping's memory-region argument resolves to the *referenced* declaration's info (security label, priority/budget, etc.); hovering a declaration itself shows its own info.

If `fic-lsp` is not on your `PATH`, configure the binary location in settings:

```json
{ "fiducia.serverPath": "/path/to/fic-lsp" }
```

## Color Scheme (theme-independent)

These tokens carry a curated color regardless of theme (set in
`package.json`); everything else (control keywords, numbers, strings,
comments) is colored by the active theme.

| Token                                                       | Color                          |
| ----------------------------------------------------------- | ------------------------------ |
| `High`                                                      | **bold red** — classified data |
| `Low`                                                       | muted grey — public data       |
| `<->`, `-->`, `\|\|\|`                                      | orange — semantic operators    |
| Keywords (`MemoryRegion`, `Chan`, `Mapping`, `struct`, etc.)| blue                           |
| `@bind(...)` annotation                                     | *italic orange*                |
| Platform name (`microkit`)                                  | cyan                           |
| Entry point (`init`, `notified`)                            | blue                           |
| Protection domain identifiers                               | cyan                           |
| Memory region identifiers                                   | green                          |
| Channel names                                               | purple                         |
| `proc` / `evt` names                                        | blue (`proc` **bold**)         |
| `struct` / channel-payload type names                       | yellow                         |
| `const` names                                               | orange                         |
| Mapping names, import aliases                               | yellow                         |

The grammars live in `syntaxes/` — `fiducia-program.tmLanguage.json`
(`.fi`) and `fiducia-system.tmLanguage.json` (`.fis`). Keep them in sync
with the lexer (`src/parser/lexer.rs`) when the language changes.
