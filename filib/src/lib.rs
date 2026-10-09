//! Runtime for Fiducia-generated systems: the code `fic` links into a
//! protection domain beside what it generates. `fic` embeds these sources
//! (`fic::codegen::build::FILIB_SOURCES`) and compiles them for `aarch64-unknown-none`
//! when an image needs them. No channel operations: an event performed from
//! Pancake would be invisible to the model.

#![no_std]

pub mod microkit_ffi;

/// A PD has nowhere to unwind to. None of the runtime panics on its own.
#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
