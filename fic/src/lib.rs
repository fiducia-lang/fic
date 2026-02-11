//! Fiducia Language Compiler
//!
//! A Rust implementation of the Fiducia compiler for seL4 Microkit systems.
//! Converts `.fis` files to System Description Format (SDF) XML.

pub mod allocator;
pub mod parser;
pub mod project;
pub mod lower;
pub mod sdf;
pub mod xml;

pub use allocator::{ChannelIdAllocator, SystemVAddrAllocator};
pub use sdf::*;
