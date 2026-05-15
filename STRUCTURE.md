# Project Structure

```
.github/
├── dependabot.yml
├── PULL_REQUEST_TEMPLATE.md
└── workflows/
    ├── benchmark.yml           # Benchmark on PRs — posts results as a comment
    ├── firs.yml                # CI: cargo + nix (ubuntu) on PRs to main
    ├── release.yml             # Monthly + manual release (linux + macOS binaries, VSCode extension)
    └── version-bump.yml        # Automated version bump on merged PRs
book/                           # Fiducia Language Reference (mdBook)
├── book.toml                   # mdBook config
└── src/                        # Chapter sources (Introduction, .fis items, .fi items, Expressions)
    ├── SUMMARY.md              # Table of contents
    ├── introduction.md
    ├── notation.md
    ├── system/                 # .fis chapters
    ├── items/                  # .fi chapters
    └── expressions.md
datadiode/                      # Standalone datadiode reference implementation
demo/                           # Demo projects
└── datadiode/                  # Datadiode demo with simulation harness
devdoc/                         # Documentation and papers
├── corefi.pdf                  # CoreFi language specification
├── fiducia.pdf                 # Fiducia language tech report
└── fiducia.tex                 # Tech report LaTeX source
editors/
└── vscode/                     # VSCode extension (syntax highlighting + LSP client)
    ├── package.json            # Extension manifest
    ├── src/extension.ts        # LSP client (launches fic --lsp)
    ├── syntaxes/
    │   ├── fiducia-program.tmLanguage.json  # .fi grammar
    │   └── fiducia-system.tmLanguage.json   # .fis grammar
    └── tsconfig.json
src/                            # Compiler crate source (Cargo root at repo root)
├── main.rs                     # CLI entry point (project discovery, compilation pipeline)
├── lib.rs
├── compile.rs
├── config.rs                   # seL4 kernel configuration
├── error.rs                    # Diagnostic / Diagnostics — compiler-wide error types
├── resolve.rs                  # Name resolution pass (duplicate/clash detection)
├── validate.rs                 # Cross-reference and semantic validation
├── welltyped.rs                # Well-typedness checks: WF2 acyclic channel dependency graph
├── typecheck.rs                # Information flow type checking pass
├── sdf.rs                      # SDF IR types (seL4 Microkit target)
├── lower.rs                    # Lowering pass (AST → SDF IR)
├── ir.rs
├── img.rs
├── xml.rs                      # SDF IR → XML output
├── dot.rs                      # Graphviz DOT graph generation (--emit=dot)
├── uppaal/                     # UPPAAL timed-automata emit (--emit=uppaal)
│   ├── mod.rs                  # public emit() — writes .xml + sibling .q
│   ├── ir.rs                   # Nta / Template / Location / Transition
│   ├── lower.rs                # Fiducia AST → Nta
│   └── xml.rs                  # Nta → flat-system-1.5 XML
├── lsp.rs                      # LSP server (feature-gated, --features lsp)
└── parser/
    ├── mod.rs
    ├── ast.rs                  # AST: System, Program, Declaration, Fiducia
    ├── datatypes.rs            # Address, PageSize, Permission
    ├── infoflow.rs             # SecurityLabel (High/Low)
    ├── lexer.rs                # Shared lexer (keywords, tokens, comments)
    ├── system.rs               # Grammar rules for .fis files
    ├── program.rs              # Grammar rules for .fi files
    └── allocator.rs            # VAddrAllocator, ChannelIdAllocator
benches/
└── benchmark.rs                # Criterion benchmarks (time + memory)
tests/
├── integration.rs
├── uppaal_emit.rs              # --emit=uppaal snapshot + verifyta tests
├── comments.fi
├── comments.fis
├── program_1.fi
├── system_1.fis
├── datadiode/                  # Test fixture (project-level parsing)
├── microkit_tutorial/          # Test fixture (Microkit tutorial project)
└── uppaal/                     # --emit=uppaal fixtures + expected snapshots
    ├── philosophers/           # Hoare CSP §2.5 — symmetric, deadlocks
    └── philosophers-asymmetric/# Hoare §2.5.4 — right-handed fix, deadlock-free
Cargo.toml                      # Compiler crate manifest
Cargo.lock
flake.nix                       # Nix flake for reproducible builds
flake.lock
rustfmt.toml
CONTRIBUTING.md                    # Build instructions, workflows, coding conventions
CHEATSHEET.md                   # Quick command reference
CLAUDE.md                       # Claude Code instructions
README.md                       # Project overview and installation
STRUCTURE.md                    # This file
```
