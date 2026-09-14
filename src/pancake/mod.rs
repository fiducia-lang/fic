//! Pancake leaves: contracts as summaries for the UPPAAL model.
//!
//! A `.pnk` import brings a Pancake program into a protection domain. Its
//! `export fun`s are compiled by the verified CakeML/Pancake compiler and
//! called from the generated C; their Viper contracts (`/@ requires … @/`,
//! `/@ ensures … @/`) are read here — via the compiler's own explorer output,
//! never a second Pancake parser — and turned into the UPPAAL model's summary
//! of each call. pancake2viper proves the contracts against the code;
//! UPPAAL assumes them (see `demo/pingpongpan/README.md`).

pub mod contract;
pub mod explore;
pub mod sexpr;
pub mod toolchain;
