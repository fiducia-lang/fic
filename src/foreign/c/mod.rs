//! C: the reader (libclang), and ACSL contracts read through Frama-C.

pub mod acsl;
mod clang;
pub(crate) mod header;

pub(crate) use clang::{Libclang, C};

/// The contracts of the memory routines fic links into every PD
/// (`filib/c/mem.h`; their bodies are `microkit/runtime.rs`'s to compile).
pub(crate) const MEM_H: &str = include_str!("../../../filib/c/mem.h");
