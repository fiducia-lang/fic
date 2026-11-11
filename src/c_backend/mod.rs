//! The C backend: each PD's translation unit, its `Orchestration` printed
//! as one C state machine.

mod copy;
mod dbg;
mod machine;
mod message;
mod names;
mod ring;
mod unit;

pub(crate) use ring::HIDDEN;
pub use unit::{generate, CFile};
