//! C: the reader (libclang), and ACSL contracts read through Frama-C.

pub mod acsl;
mod clang;
pub mod framac;
pub(crate) mod header;

pub(crate) use clang::C;
