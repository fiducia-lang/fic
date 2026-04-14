# Version History

## v1.*

- **v1.2.\***
  - v1.2.0 — Constructor block parsing and name resolution pass
- **v1.1.\***
  - v1.1.0 — `--emit=ir`: lower AST to internal SDF IR and generate XML
- **v1.0.\***
  - v1.0.0 — `--emit=dot`: Graphviz DOT topology graph generation

## v0.*

- **v0.6.\***
  - v0.6.3 — Convert to Microkit IR Format for System Descriptions
  - v0.6.2 — Error refactoring: rename ParseError → Diagnostic, move to crate root, clean up imports and code style
  - v0.6.1 — Auto-allocate missing virtual addresses, accept any permission char order, rename Project → Fiducia
  - v0.6.0 — Information-flow typechecking, directory-only compilation, validate/typecheck benchmarks
- **v0.5.0** — Data validation pass, `--emit=ast` JSON output, project directory input, criterion benchmarks
- **v0.4.0** — Migrated to winnow parser (removed ANTLR4 dependency)
- **v0.3.0** — Full `.fis` file support with parser, lowering, and SDF XML generation
- Earlier versions focused on data structures and XML generation only
