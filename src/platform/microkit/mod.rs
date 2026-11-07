//! seL4 Microkit, the platform fic targets: a PD's kernel entry points
//! ([`EntryPoints`]), the system as Microkit's SDF ([`to_sdf`]), a node
//! tree from `rast` that Microkit's parser checks and builds into its
//! `SystemDescription`, and the bootable image built from both ([`Image`]).
//!
//! The channel/IRQ ids are `rast`'s, as are the vaddrs. The crate
//! documentation ([`crate`]) shows a project lowered to SDF.

mod entrypoints;
mod image;
mod sdf;

pub use entrypoints::EntryPoints;
pub use image::Image;
pub use sdf::to_sdf;
