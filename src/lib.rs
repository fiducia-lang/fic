//! Fiducia Language Compiler
//!
//! A Rust compiler for the Fiducia language, targeting [seL4 Microkit](https://trustworthy.systems/projects/microkit/) systems.
//! Fiducia describes system architecture (memory regions, protection domains, channels) in
//! `.fis` files and per-PD implementations (imports, memory mappings) in `.fi` files, then
//! compiles them to the System Description Format (SDF) XML consumed by Microkit.
//!
//! # Fiducia Language Specification
//!
//! Fiducia is a system-architecture language for [seL4 Microkit](https://trustworthy.systems/projects/microkit/)
//! embedded systems. It separates *system structure* (memory, isolation domains, channels) from
//! *per-domain behaviour* (imported C/Rust code, memory mappings, boot-time initialisation).
//!
//! ## Project Layout
//!
//! A Fiducia project is a directory containing:
//!
//! - Exactly **one** `.fis` file — the system description
//! - **One** `.fi` file per protection domain named in the `System` declaration
//!   (filename stem must match the PD name, e.g. `eth_outer.fi` implements `eth_outer`)
//! - The **foreign sources** the programs import (`import "c/eth.h" as eth;`):
//!   `.h`/`.c` (C), `.rs` (Rust crate root), `.pnk` (Pancake). fic reads them
//!   to learn their exported functions, so `eth.send(..)` is checked against
//!   `c/eth.h` at `--check` time (C today; Rust and Pancake readers pending)
//!
//! ```text
//! my_project/
//!   system.fis          # system description
//!   eth_outer.fi        # implements PD eth_outer
//!   eth_inner.fi        # implements PD eth_inner
//!   dd.fi               # implements PD dd
//!   c/eth.h, c/eth.c    # a driver: the header is the interface, the .c is linked
//! ```
//!
//! ## Comments
//!
//! Both `.fis` and `.fi` files support C-style comments:
//!
//! ```text
//! // line comment
//! /* block comment */
//! ```
//!
//! ## Numeric Literals
//!
//! All addresses, sizes, and priorities are written as integer literals:
//!
//! - **Decimal** — `100`, `254`, `1000`
//! - **Hexadecimal** — `0x1000`, `0x200000`, `0xFE00_0000`
//! - Underscores are allowed as digit separators in hex literals: `0x3_000_000`
//!
//! # Quick Start
//!
//! Parse a system description:
//!
//! ```
//! let input = r#"
//! MemoryRegion uart(0x1000);
//! ProtectionDomain driver(100);
//! ProtectionDomain app(200);
//! Chan notify = driver <-> app;
//! System = driver ||| app;
//! "#;
//!
//! let system = fic::parser::parse_system(input).unwrap();
//! assert_eq!(system.protection_domains.len(), 2);
//! ```
//!
//! Lower to SDF IR and inspect:
//!
//! ```
//! let system = fic::parser::parse_system("ProtectionDomain test(100); MemoryRegion buf(0x1000);").unwrap();
//! let fiducia = fic::ast::Fiducia { system, programs: Vec::new() };
//! let symtab = fic::pass::symtab::build(&fiducia, fic::ast::ForeignModules::none()).unwrap();
//! fic::pass::resolve::resolve(&symtab).unwrap();
//! let layout = fic::pass::layout::layout(&symtab).unwrap();
//! let args = microkit_tool::argparse::Args {
//!   sdf_path: std::path::Path::new("").to_path_buf(),
//!   board: "qemu_virt_aarch64".to_string(),
//!   config: "debug".to_string(),
//!   report_path: std::path::Path::new("report.txt").to_path_buf(),
//!   capdl_json_path: None,
//!   viper_output_dir: None,
//!   output_path: std::path::Path::new("test.img").to_path_buf(),
//!   search_paths: vec![],
//!   requested_image_type: microkit_tool::argparse::RequestedImageType::Unspecified,
//!   override_kernel: None,
//! };
//!let sdk = microkit_tool::sdk::Sdk::discover().unwrap();
//!let config = microkit_tool::sel4::Config::build_kernel_config(&args, &sdk).unwrap();
//!
//! let sdf = fic::codegen::lower(&config, &fiducia, &layout).unwrap();
//! assert_eq!(sdf.memory_regions.len(), 1);
//! assert_eq!(sdf.memory_regions[0].name, "buf");
//! ```
//!
//! Parse a program implementation:
//!
//! ```
//! let input = r#"
//! import "eth.c" as eth;
//! Mapping ring_buffer(ring_buffer_outer, "rw", false);
//! "#;
//!
//! let program = fic::parser::parse_program(input).unwrap();
//! assert_eq!(program.imports.len(), 1);
//! assert_eq!(program.mappings.len(), 1);
//! ```

#![warn(missing_docs)]

/// C compilation and Microkit image generation pipeline.
pub mod compile;

pub mod abi;
pub mod ast;
pub mod backend;
pub mod codegen;
pub mod emit;
pub mod error;
pub mod eval;
pub mod fir;
pub mod parser;
pub mod pass;
pub mod platform;
pub mod symtab;
pub mod ty;
pub mod types;
pub mod uppaal;
