//! Microkit's debug calls as Pancake FFIs.
//!
//! `@microkit_dbg_putc(0, 0, 0, ch)` in Pancake calls `ffimicrokit_dbg_putc`;
//! programs call it through the wrapper `microkit_dbg_putc(ch)` in
//! `pnk/microkit.pnk`.
//! `CakeML` hands an FFI two buffers, `(c, clen)` and `(a, alen)`; these scalar
//! calls take their argument in `alen`. The names must match
//! `fic::foreign::pnk::MICROKIT_FFI`, which declares them to the verifier.
//!
//! The public precedent is sDDF's own Pancake shims — `util/pancake_ffi.c`
//! and its Pancake wrappers `util/util.pnk` in au-ts/sddf, as of
//! `eb549782d7b6e9b1337c88f0b2ea269f8c7c1ba4` (#771). The `ffimicrokit_`
//! naming follows them; recheck against those files when they change. One
//! known difference: sDDF passes a scalar in `clen`, these take it in `alen`.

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

/// `@microkit_dbg_puts(0, 0, 0, w)`: up to eight characters packed into one
/// word, low byte first, ending at the first zero byte. Pancake has no string
/// literals, so `"ping\n"` is `p | i << 8 | n << 16 | g << 24 | 10 << 32`.
#[no_mangle]
#[allow(clippy::cast_sign_loss)] // the word's bytes, whatever its sign
pub extern "C" fn ffimicrokit_dbg_puts(_c: *mut u8, _clen: i64, _a: *mut u8, alen: i64) {
    for byte in (alen as u64).to_le_bytes() {
        if byte == 0 {
            break;
        }
        // SAFETY: as above.
        unsafe { microkit_dbg_putc(c_int::from(byte)) }
    }
}
