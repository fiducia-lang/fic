//! The C backend.

mod machine;
#[cfg(test)]
mod testing;
mod unit;

pub use unit::{generate, CFile};
