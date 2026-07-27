//! Runtime primitives for Fiducia-generated systems.
//!
//! This crate is the design seed for the runtime that Fiducia's eventual
//! Rust emit target will use — nothing generates code against it yet.
//! `demo/datadiode/c/channel.h` hand-mirrors the [`Channel`] trait's shape
//! in C today, since `fic` currently only emits C for that demo.

mod channel;

pub use channel::{Channel, RingReceiver, RingSender, Slot};
