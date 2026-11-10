//! Runtime for Fiducia-generated systems: the code `fic` links into every
//! protection domain beside what it generates. fic's `build.rs` compiles it
//! for `aarch64-unknown-none` once per build of fic, and `fic` embeds the
//! library (`FILIB` in `microkit/runtime.rs`). `dbg.rs` is a PD's debug output;
//! `ring.rs` a buffered channel's ring, `index.rs` its index arithmetic,
//! `chan.rs` its send and receive.

#![no_std]

pub mod chan;
pub mod dbg;
mod index;
pub mod ring;

/// A PD has nowhere to unwind to: a panic (only a broken precondition) is
/// an undefined instruction, so seL4 suspends the PD and reports the fault.
#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it only traps.
    unsafe { core::arch::asm!("udf #0", options(noreturn)) }
}
