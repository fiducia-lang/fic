//! What `tast`'s types are built from: [`foreign`] lowers foreign-language
//! spellings to fic scalars, one implementation per language; [`width`]
//! is a fic width's Rust integer type, and [`value`] a constant's value in
//! it.

pub mod foreign;
pub mod value;
pub mod width;
