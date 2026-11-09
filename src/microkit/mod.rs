//! seL4 Microkit, the platform fic targets: a PD's kernel entry points
//! ([`EntryPoints`]), the system as Microkit's SDF ([`to_sdf`]) and the
//! bootable image built from both ([`Image`]).

mod entrypoints;
mod image;
mod runtime;
mod sdf;

pub use entrypoints::EntryPoints;
pub use image::Image;
pub use sdf::to_sdf;
