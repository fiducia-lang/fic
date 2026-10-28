//! A protection domain's debug output, what `dbg` prints: each line starts
//! with the PD's name, and each value prints by its type, with no
//! `core::fmt`: integers in signed or unsigned decimal at full 64-bit width.
//! A `bool` is text, the C backend choosing `true` or `false`.
//!
//! Each byte is written as it comes, nothing held: the console takes one
//! byte per call anyway, so a buffered line would still go out a byte at a
//! time, and another PD's output can come between any two. Whole lines need
//! one owner of the console, not a buffer.
//!
//! The C a PD's unit calls: `fi_dbg_str`, `fi_dbg_int`, `fi_dbg_uint`, then
//! `fi_dbg_end`. Microkit is reached for the PD's name (`microkit_name`) and
//! for one byte of output (`microkit_dbg_putc`) only.

/// One line being written.
pub struct Line {
    /// Whether the line has begun, its prefix written.
    open: bool,
}

impl Line {
    /// No line begun.
    #[must_use]
    pub const fn new() -> Self {
        Self { open: false }
    }

    /// `bytes` as written.
    pub fn str(&mut self, bytes: &[u8], name: &[u8], out: &mut impl FnMut(u8)) {
        for &b in bytes {
            self.byte(b, name, out);
        }
    }

    /// `v` in signed decimal.
    pub fn int(&mut self, v: i64, name: &[u8], out: &mut impl FnMut(u8)) {
        if v < 0 {
            self.byte(b'-', name, out);
        }
        self.uint(v.unsigned_abs(), name, out);
    }

    /// `v` in unsigned decimal.
    pub fn uint(&mut self, v: u64, name: &[u8], out: &mut impl FnMut(u8)) {
        let mut digits = [0u8; 20];
        let mut start = digits.len();
        let mut v = v;
        for slot in digits.iter_mut().rev() {
            // The remainder is a decimal digit.
            #[allow(clippy::cast_possible_truncation)]
            let digit = (v % 10) as u8;
            *slot = b'0' + digit;
            start -= 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        for &d in digits.iter().skip(start) {
            self.byte(d, name, out);
        }
    }

    /// The newline, ending the line.
    pub fn end(&mut self, name: &[u8], out: &mut impl FnMut(u8)) {
        self.byte(b'\n', name, out);
        self.open = false;
    }

    /// One byte, after the prefix `<name>: ` if the line has not begun.
    fn byte(&mut self, b: u8, name: &[u8], out: &mut impl FnMut(u8)) {
        if !self.open {
            self.open = true;
            for &c in name.iter().chain(b": ") {
                out(c);
            }
        }
        out(b);
    }
}

impl Default for Line {
    fn default() -> Self {
        Self::new()
    }
}

/// The C functions a PD's unit calls, over Microkit's name and output.
#[cfg(target_os = "none")]
mod pd {
    use core::ffi::{c_char, c_int};
    use core::ptr::{addr_of, addr_of_mut};
    use core::slice::from_raw_parts;

    use super::Line;

    extern "C" {
        /// The PD's name, NUL-terminated; libmicrokit's.
        static microkit_name: [c_char; 64];
        /// One byte to the debug console; libmicrokit's.
        fn microkit_dbg_putc(c: c_int);
    }

    /// The PD's line. A PD runs one thread.
    static mut LINE: Line = Line::new();

    /// `f` on the PD's line, with its name and output.
    fn with(f: impl FnOnce(&mut Line, &[u8], &mut dyn FnMut(u8))) {
        // SAFETY: libmicrokit defines `microkit_name` in every PD; a PD runs
        // one thread, so nothing else holds `LINE`.
        let (name, line) = unsafe {
            let name = &*addr_of!(microkit_name).cast::<[u8; 64]>();
            (name, &mut *addr_of_mut!(LINE))
        };
        let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        // SAFETY: the debug console accepts any byte.
        let mut out = |b: u8| unsafe { microkit_dbg_putc(c_int::from(b)) };
        f(line, name.get(..len).unwrap_or_default(), &mut out);
    }

    /// `len` bytes from `s`.
    #[no_mangle]
    pub extern "C" fn fi_dbg_str(s: *const u8, len: usize) {
        // SAFETY: the unit passes a string literal and its length.
        let bytes = unsafe { from_raw_parts(s, len) };
        with(|line, name, out| line.str(bytes, name, &mut |b| out(b)));
    }

    /// `v` in signed decimal.
    #[no_mangle]
    pub extern "C" fn fi_dbg_int(v: i64) {
        with(|line, name, out| line.int(v, name, &mut |b| out(b)));
    }

    /// `v` in unsigned decimal.
    #[no_mangle]
    pub extern "C" fn fi_dbg_uint(v: u64) {
        with(|line, name, out| line.uint(v, name, &mut |b| out(b)));
    }

    /// The line's newline.
    #[no_mangle]
    pub extern "C" fn fi_dbg_end() {
        with(|line, name, out| line.end(name, &mut |b| out(b)));
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::string::String;
    use std::vec::Vec;

    use super::Line;

    /// What `f` writes out, as text.
    fn printed(f: impl FnOnce(&mut Line, &mut dyn FnMut(u8))) -> String {
        let mut line = Line::new();
        let mut bytes = Vec::new();
        f(&mut line, &mut |b| bytes.push(b));
        String::from_utf8(bytes).expect("text")
    }

    fn one(f: impl FnOnce(&mut Line, &mut dyn FnMut(u8))) -> String {
        printed(|line, out| {
            f(line, out);
            line.end(b"pd", &mut |b| out(b));
        })
    }

    #[test]
    fn every_width_prints_its_extremes() {
        let ints: [(i64, &str); 8] = [
            (i64::from(i8::MIN), "-128"),
            (i64::from(i8::MAX), "127"),
            (i64::from(i16::MIN), "-32768"),
            (i64::from(i32::MIN), "-2147483648"),
            (i64::MIN, "-9223372036854775808"),
            (i64::MAX, "9223372036854775807"),
            (0, "0"),
            (-1, "-1"),
        ];
        for (v, text) in ints {
            assert_eq!(
                one(|l, out| l.int(v, b"pd", &mut |b| out(b))),
                std::format!("pd: {text}\n")
            );
        }
        let uints: [(u64, &str); 5] = [
            (u64::from(u8::MAX), "255"),
            (u64::from(u16::MAX), "65535"),
            (u64::from(u32::MAX), "4294967295"),
            (u64::MAX, "18446744073709551615"),
            (0, "0"),
        ];
        for (v, text) in uints {
            assert_eq!(
                one(|l, out| l.uint(v, b"pd", &mut |b| out(b))),
                std::format!("pd: {text}\n")
            );
        }
    }

    #[test]
    fn each_line_is_its_parts_after_the_prefix() {
        let text = printed(|l, out| {
            l.str(b"n=", b"ping", &mut |b| out(b));
            l.int(-5, b"ping", &mut |b| out(b));
            l.str(b" ok ", b"ping", &mut |b| out(b));
            l.str(b"true", b"ping", &mut |b| out(b));
            l.end(b"ping", &mut |b| out(b));
            l.uint(1 << 40, b"ping", &mut |b| out(b));
            l.end(b"ping", &mut |b| out(b));
        });
        assert_eq!(text, "ping: n=-5 ok true\nping: 1099511627776\n");
    }

    #[test]
    fn a_long_line_is_written_whole() {
        let long = [b'x'; 1000];
        let text = printed(|l, out| {
            l.str(&long, b"pd", &mut |b| out(b));
            l.end(b"pd", &mut |b| out(b));
        });
        assert_eq!(text.len(), "pd: ".len() + long.len() + 1, "nothing lost");
        assert!(text.starts_with("pd: x") && text.ends_with("x\n"));
        assert_eq!(text.matches("pd: ").count(), 1, "one prefix");
    }
}
