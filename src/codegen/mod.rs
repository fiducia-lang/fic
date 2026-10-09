//! Compilation backends: what turns a checked program into something that
//! runs. `c/` prints each PD's state machine as C; `system.rs` lowers the
//! `.fis` to Microkit's `SystemDescription`; `build.rs` compiles the sources
//! and assembles the image.

pub mod build;
pub mod c;
pub mod system;
