//! Fiducia Language Compiler
//!
//! A Rust compiler for the Fiducia language, targeting [seL4 Microkit](https://trustworthy.systems/projects/microkit/) systems.
//! Fiducia describes system architecture (memory regions, protection domains, channels) in
//! `.fis` files and per-PD implementations (imports, memory mappings) in `.fi` files, then
//! compiles them to the System Description Format (SDF) XML consumed by Microkit.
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
//! assert_eq!(system.declarations.len(), 5);
//! ```
//!
//! Lower to SDF IR and inspect:
//!
//! ```
//! let system = fic::parser::parse_system("MemoryRegion buf(0x1000);").unwrap();
//! let fiducia = fic::parser::ast::Fiducia {system, programs: Vec::new()};
//! let sdk_env = std::env::var("MICROKIT_SDK");
//! let sdk_dir = match sdk_env {
//!     Ok(ref value) => std::path::Path::new(value),
//!     Err(err) => {
//!         println!("Could not read MICROKIT_SDK environment variable: {err}");
//!         std::path::Path::new("/")
//!     }
//! };
//! let config = microkit_tool::sel4::Config::from_board_profile(
//!     &"qemu_virt_aarch64".to_string(),
//!     &"debug".to_string(),
//!     &sdk_dir,
//! ).unwrap();
//!
//! let sdf = fic::lower::lower(&config, &fiducia);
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
pub mod config;

pub mod dot;
pub mod error;
pub mod ir;
pub mod lower;
#[cfg(feature = "lsp")]
pub mod lsp;
pub mod parser;
pub mod resolve;
pub mod sdf;
pub mod typecheck;
pub mod validate;
pub mod xml;

pub use parser::allocator::{ChannelIdAllocator, SystemVAddrAllocator};
pub use sdf::*;
