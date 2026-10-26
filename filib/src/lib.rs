//! Runtime for Fiducia-generated systems: the code `fic` links into every
//! protection domain beside what it generates. `fic` embeds these sources
//! (`fic::image::FILIB_SOURCES`) and compiles them for
//! `aarch64-unknown-none` once per image. `dbg.rs` is a PD's debug output.

#![no_std]

pub mod dbg;

/// A PD has nowhere to unwind to. None of the runtime panics on its own.
#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
