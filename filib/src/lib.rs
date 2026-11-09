//! Runtime for Fiducia-generated systems: the code `fic` links into every
//! protection domain beside what it generates. fic's `build.rs` compiles it
//! for `aarch64-unknown-none` once per build of fic, and `fic` embeds the
//! library (`FILIB` in `microkit/runtime.rs`). `dbg.rs` is a PD's debug output;
//! `ring.rs` is a buffered channel's ring.

#![no_std]

pub mod dbg;
pub mod ring;

/// A PD has nowhere to unwind to. None of the runtime panics on its own.
#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
