//! A protection domain's debug output, what `dbg` prints: each line is
//! built in one buffer, prefixed with the PD's name, and written out in one
//! burst (a line longer than [`LINE`] in several), so lines from different
//! PDs interleave less on the shared console. Each value prints by its type, with no `core::fmt`: integers in
//! signed or unsigned decimal at full 64-bit width, booleans as `true` or
//! `false`.
//!
//! The C a PD's unit calls: `fi_dbg_str`, `fi_dbg_int`, `fi_dbg_uint`,
//! `fi_dbg_bool`, then `fi_dbg_end`. Microkit is reached for the PD's name
//! (`microkit_name`) and for one byte of output (`microkit_dbg_putc`) only.

/// The longest line held before it is written out; a longer one is written
/// in pieces.
pub const LINE: usize = 256;

/// One line being built.
pub struct Line {
    buf: [u8; LINE],
    len: usize,
    /// Whether the line has begun, its prefix written.
    open: bool,
}

impl Line {
    /// An empty line.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buf: [0; LINE],
            len: 0,
            open: false,
        }
    }

    /// `bytes` as written.
    pub fn str(&mut self, bytes: &[u8], name: &[u8], out: &mut impl FnMut(&[u8])) {
        for &b in bytes {
            self.byte(b, name, out);
        }
    }

    /// `v` in signed decimal.
    pub fn int(&mut self, v: i64, name: &[u8], out: &mut impl FnMut(&[u8])) {
        if v < 0 {
            self.byte(b'-', name, out);
        }
        self.uint(v.unsigned_abs(), name, out);
    }

    /// `v` in unsigned decimal.
    pub fn uint(&mut self, v: u64, name: &[u8], out: &mut impl FnMut(&[u8])) {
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

    /// `true` or `false`.
    pub fn bool(&mut self, b: bool, name: &[u8], out: &mut impl FnMut(&[u8])) {
        let text: &[u8] = if b { b"true" } else { b"false" };
        self.str(text, name, out);
    }

    /// The newline, then the line written out.
    pub fn end(&mut self, name: &[u8], out: &mut impl FnMut(&[u8])) {
        self.byte(b'\n', name, out);
        self.flush(out);
        self.open = false;
    }

    /// One byte, after the prefix `<name>: ` if the line has not begun.
    fn byte(&mut self, b: u8, name: &[u8], out: &mut impl FnMut(&[u8])) {
        if !self.open {
            self.open = true;
            for &c in name.iter().chain(b": ") {
                self.push(c, out);
            }
        }
        self.push(b, out);
    }

    /// One byte into the buffer, writing it out first when full.
    fn push(&mut self, b: u8, out: &mut impl FnMut(&[u8])) {
        if self.len == LINE {
            self.flush(out);
        }
        if let Some(slot) = self.buf.get_mut(self.len) {
            *slot = b;
            self.len += 1;
        }
    }

    fn flush(&mut self, out: &mut impl FnMut(&[u8])) {
        out(self.buf.get(..self.len).unwrap_or_default());
        self.len = 0;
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
    fn with(f: impl FnOnce(&mut Line, &[u8], &mut dyn FnMut(&[u8]))) {
        // SAFETY: libmicrokit defines `microkit_name` in every PD; a PD runs
        // one thread, so nothing else holds `LINE`.
        let (name, line) = unsafe {
            let name = &*addr_of!(microkit_name).cast::<[u8; 64]>();
            (name, &mut *addr_of_mut!(LINE))
        };
        let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        let mut out = |bytes: &[u8]| {
            for &b in bytes {
                // SAFETY: the debug console accepts any byte.
                unsafe { microkit_dbg_putc(c_int::from(b)) }
            }
        };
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

    /// `true` or `false`.
    #[no_mangle]
    pub extern "C" fn fi_dbg_bool(b: bool) {
        with(|line, name, out| line.bool(b, name, &mut |bytes| out(bytes)));
    }

    /// The line's newline, then the line written out.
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

    use super::{Line, LINE};

    /// What `f` writes out, as text, and each burst's length.
    fn printed(f: impl FnOnce(&mut Line, &mut dyn FnMut(&[u8]))) -> (String, Vec<usize>) {
        let mut line = Line::new();
        let mut bytes = Vec::new();
        let mut bursts = Vec::new();
        let mut out = |b: &[u8]| {
            bursts.push(b.len());
            bytes.extend_from_slice(b);
        };
        f(&mut line, &mut out);
        (String::from_utf8(bytes).expect("text"), bursts)
    }

    fn one(f: impl FnOnce(&mut Line, &mut dyn FnMut(&[u8]))) -> String {
        printed(|line, out| {
            f(line, out);
            line.end(b"pd", &mut |b| out(b));
        })
        .0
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
    fn a_line_is_its_parts_after_the_prefix_written_at_once() {
        let (text, bursts) = printed(|l, out| {
            l.str(b"n=", b"ping", &mut |b| out(b));
            l.int(-5, b"ping", &mut |b| out(b));
            l.str(b" ok ", b"ping", &mut |b| out(b));
            l.bool(true, b"ping", &mut |b| out(b));
            l.bool(false, b"ping", &mut |b| out(b));
            l.end(b"ping", &mut |b| out(b));
            l.uint(1 << 40, b"ping", &mut |b| out(b));
            l.end(b"ping", &mut |b| out(b));
        });
        assert_eq!(text, "ping: n=-5 ok truefalse\nping: 1099511627776\n");
        assert_eq!(bursts, [24, 20], "one burst per line");
    }

    #[test]
    fn a_line_longer_than_the_buffer_is_written_in_pieces() {
        let long = [b'x'; LINE * 2];
        let (text, bursts) = printed(|l, out| {
            l.str(&long, b"pd", &mut |b| out(b));
            l.end(b"pd", &mut |b| out(b));
        });
        assert_eq!(text.len(), "pd: ".len() + LINE * 2 + 1, "nothing lost");
        assert!(text.starts_with("pd: x") && text.ends_with("x\n"));
        assert_eq!(bursts, [LINE, LINE, 5]);
    }
}
