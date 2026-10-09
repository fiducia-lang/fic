//! C: the reader (libclang), and ACSL contracts read through Frama-C.

pub mod acsl;
mod clang;
pub mod framac;

pub(crate) use clang::read;
pub use clang::{c_imports, contracts};
