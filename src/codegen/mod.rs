//! Compilation backends: what turns a checked program into something that
//! runs. `system.rs` lowers the `.fis` to Microkit's `SystemDescription`;
//! `build.rs` compiles the sources and assembles the image.

pub mod build;
pub mod system;
