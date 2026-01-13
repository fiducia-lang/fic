//! Fiducia Language Compiler
//!
//! A Rust implementation of the Fiducia compiler for seL4 Microkit systems.
//! Converts `.fis` files to System Description Format (SDF) XML.

pub mod sdf;
pub mod allocator;
pub mod xml;
pub mod parser;
pub mod lower;

pub use sdf::*;
pub use allocator::{SystemVAddrAllocator, ChannelIdAllocator};
