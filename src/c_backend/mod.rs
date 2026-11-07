//! The C backend: each PD's translation unit, its `Orchestration` printed
//! as one C state machine.

mod dbg;
mod machine;
mod names;
mod ring;
mod unit;

pub use unit::{generate, CFile};
