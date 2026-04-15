# Project Structure

```
.github/
└── workflows/
    ├── firs.yml            # CI: cargo + nix (ubuntu) on PRs to main
    ├── prerelease.yml      # Auto pre-release (linux binary) on every v* tag
    ├── release.yml         # Manual full release (linux + macOS) via workflow_dispatch
    └── release-check.yml   # nix flake check (ubuntu + macOS) on v* tags or manual dispatch
editors/
└── vscode/                 # VSCode extension (syntax highlighting + LSP client)
    ├── package.json        # Extension manifest
    ├── src/extension.ts    # LSP client (launches fic --lsp)
    ├── tsconfig.json       # TypeScript config
    ├── language-configuration-fis.json
    ├── language-configuration-fi.json
    └── syntaxes/
        ├── fiducia-system.tmLanguage.json   # .fis grammar
        └── fiducia-program.tmLanguage.json  # .fi grammar
fic/
├── Cargo.toml              # Project configuration and dependencies
├── Cargo.lock              # Locked dependency versions
├── src/
│   ├── config.rs           # sel4 kernel configuration
│   ├── main.rs             # CLI entry point (project discovery, compilation pipeline)
│   ├── lib.rs              # Library root
│   ├── parser/             # Winnow-based parsers (modular structure)
│   │   ├── mod.rs          # Parser module entry point
│   │   ├── ast.rs          # AST type definitions (System, Program, Project)
│   │   ├── datatypes.rs    # Core types (Address, PageSize, Permission, Type)
│   │   ├── infoflow.rs     # Security labels for information flow control
│   │   ├── error.rs        # Parse error diagnostics (annotate-snippets)
│   │   ├── lexer.rs        # Shared lexer (keywords, tokens, comments)
│   │   ├── system.rs       # Grammar rules for .fis files
│   │   ├── program.rs      # Grammar rules for .fi files
│   │   └── allocator.rs    # Virtual address and channel ID allocators
│   ├── resolve.rs          # Name resolution pass (duplicate/clash detection)
│   ├── validate.rs         # Cross-reference and semantic validation
│   ├── typecheck.rs        # Information flow type checking pass
│   ├── sdf.rs              # Core data structures (System, MemoryRegion, etc.)
│   ├── lower.rs            # Lowering pass (AST → System IR)
│   ├── xml.rs              # SDF XML generation
│   ├── dot.rs              # Graphviz DOT graph generation (--emit=dot)
│   └── lsp.rs              # LSP server (feature-gated, --features lsp)
├── benches/
│   └── benchmark.rs        # Criterion benchmarks (time + memory)
├── tests/
│   ├── integration.rs      # Integration tests (parser, CLI, lower pass)
│   ├── system_1.fis        # Test fixture for .fis parser
│   ├── program_1.fi        # Test fixture for .fi parser
│   └── datadiode/          # Test fixture for project-level parsing
│       ├── datadiode.fis   # System specification (3 PDs, 6 memory regions)
│       ├── eth_outer.fi    # eth_outer PD implementation
│       ├── eth_inner.fi    # eth_inner PD implementation
│       └── dd.fi           # dd PD implementation
└── target/                 # Build artifacts (gitignored)
    ├── debug/              # Debug builds
    └── release/            # Release builds
```
