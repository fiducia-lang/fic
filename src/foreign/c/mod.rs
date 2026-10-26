//! C: the reader (libclang), and ACSL contracts read through Frama-C.

pub mod acsl;
mod clang;
pub(crate) mod header;
mod pair;

pub(crate) use clang::{Libclang, C};
pub(crate) use pair::source_for_header;
