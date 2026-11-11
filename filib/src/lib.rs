//! Runtime for Fiducia-generated systems: the code `fic` links into every
//! protection domain beside what it generates. fic's `build.rs` compiles it
//! for `aarch64-unknown-none` once per build of fic, and `fic` embeds the
//! library (`FILIB` in `microkit/runtime.rs`). `dbg.rs` is a PD's debug output;
//! `ring.rs` a buffered channel's ring, `arithmetic.rs` its index arithmetic,
//! `chan.rs` its send and receive.
//!
//! `c/` is not part of this crate: C's memory routines for a PD, which fic
//! compiles at image build and links ahead of this library
//! (`microkit/runtime.rs`), so `copy_nonoverlapping` here runs `c/mem.c`'s
//! `memcpy`.

#![no_std]

mod arithmetic;
pub mod chan;
pub mod dbg;
pub mod ring;

/// A PD has nowhere to unwind to: a panic (only a broken precondition) is
/// an undefined instruction, so seL4 suspends the PD and reports the fault.
#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it only traps.
    unsafe { core::arch::asm!("udf #0", options(noreturn)) }
}
