# Fiducia VSCode Extension

Syntax highlighting and real-time diagnostics for `.fis` and `.fi` files in VSCode and Cursor.

## User Installation

Download `fiducia-<version>.vsix` from the [latest release](https://github.com/fiducia-lang/fic/releases) and install:

```bash
code --install-extension fiducia-<version>.vsix
```

## Development Setup

To work on the extension itself:

1. Build the compiler with LSP support:
   ```bash
   cargo install --path . --features lsp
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

5. Open any `.fis` or `.fi` file — syntax highlighting and diagnostics apply automatically.

## LSP Server

The extension launches `fic --lsp` as a language server over stdio. On any file change the server re-runs the full pipeline (parse, validate, typecheck) and reports errors as red squiggles.

If `fic` is not on your `PATH`, configure the binary location in settings:

```json
{ "fiducia.serverPath": "/path/to/fic" }
```

## Color Scheme (theme-independent)

| Token                                              | Color                          |
| -------------------------------------------------- | ------------------------------ |
| `High`                                             | **bold red** — classified data |
| `Low`                                              | muted grey — public data       |
| `<->`, `-->`, `\|\|\|`                             | orange — semantic operators    |
| Keywords (`MemoryRegion`, `Chan`, `Mapping`, etc.) | blue                           |
| Protection domain identifiers                      | cyan                           |
| Memory region identifiers                          | green                          |
| Channel names                                      | purple                         |
| Mapping names                                      | yellow                         |
