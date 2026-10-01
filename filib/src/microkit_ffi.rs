//! Microkit's debug calls as Pancake FFIs.
//!
//! `@microkit_dbg_putc(0, 0, 0, ch)` in Pancake calls `ffimicrokit_dbg_putc`.
//! `CakeML` hands an FFI two buffers, `(c, clen)` and `(a, alen)`; these scalar
//! calls take their argument in `alen`. The names must match
//! `fic::foreign::pnk::MICROKIT_FFI`, which declares them to the verifier.

use core::ffi::c_int;

extern "C" {
    fn microkit_dbg_putc(c: c_int);
    fn microkit_dbg_put8(x: u8);
    fn microkit_dbg_put32(x: u32);
}

/// `@microkit_dbg_putc(0, 0, 0, ch)`.
#[no_mangle]
#[allow(clippy::cast_possible_truncation)] // the C call takes an int, as `putc` does
pub extern "C" fn ffimicrokit_dbg_putc(_c: *mut u8, _clen: i64, _a: *mut u8, alen: i64) {
    // SAFETY: libmicrokit's debug output accepts any value.
    unsafe { microkit_dbg_putc(alen as c_int) }
}

/// `@microkit_dbg_put8(0, 0, 0, x)`.
#[no_mangle]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // the low byte, as in C
pub extern "C" fn ffimicrokit_dbg_put8(_c: *mut u8, _clen: i64, _a: *mut u8, alen: i64) {
    // SAFETY: as above.
    unsafe { microkit_dbg_put8(alen as u8) }
}

/// `@microkit_dbg_put32(0, 0, 0, x)`.
#[no_mangle]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // the low word, as in C
pub extern "C" fn ffimicrokit_dbg_put32(_c: *mut u8, _clen: i64, _a: *mut u8, alen: i64) {
    // SAFETY: as above.
    unsafe { microkit_dbg_put32(alen as u32) }
}
