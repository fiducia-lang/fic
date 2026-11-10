//! A buffered channel's send and receive over its [`Ring`], the only calls
//! exported to C for the backends; the image build hides them from foreign code. A send
//! notifies the receiver only if the value went in (else `CoreFi`'s Loss),
//! through the platform's hook.

use core::slice::{from_raw_parts, from_raw_parts_mut};

use crate::ring::Ring;

/// `c!v`: enqueue `len` bytes at `src`, notify `ch` if they went in.
///
/// # Safety
/// `ring` is a unit's ring; `src` is valid for `len` bytes.
#[export_name = "fi_send"]
pub unsafe extern "C" fn send(ring: *const Ring, ch: u64, src: *const u8, len: usize) -> bool {
    // SAFETY: the caller's contract.
    let sent = unsafe { (*ring).enq(from_raw_parts(src, len)) };
    if sent {
        platform::notify(ch);
    }
    sent
}

/// `c?x`: take the head into `len` bytes at `dst` (`len` 0 drops it);
/// `false` if the ring is empty, so the receive is not enabled.
///
/// # Safety
/// `ring` is a unit's ring; `dst` is valid for `len` bytes, or `len` is 0.
#[export_name = "fi_recv"]
pub unsafe extern "C" fn recv(ring: *const Ring, dst: *mut u8, len: usize) -> bool {
    let dst: &mut [u8] = if len == 0 {
        &mut []
    } else {
        // SAFETY: the caller's contract.
        unsafe { from_raw_parts_mut(dst, len) }
    };
    // SAFETY: the caller's contract.
    unsafe { (*ring).deq(dst) }
}

/// Microkit: `microkit_notify` is inline in `microkit.h`, so the unit
/// defines `fic_notify` around it.
#[cfg(target_os = "none")]
mod platform {
    extern "C" {
        fn fic_notify(ch: u64);
    }

    pub(super) fn notify(ch: u64) {
        // SAFETY: the unit defines it; it only signals `ch`.
        unsafe { fic_notify(ch) }
    }
}

/// The host: notifications are recorded, for the tests.
#[cfg(not(target_os = "none"))]
mod platform {
    use core::sync::atomic::{AtomicU64, Ordering};

    /// How many notifications, and the last channel notified.
    pub(crate) static NOTIFIED: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));

    pub(super) fn notify(ch: u64) {
        NOTIFIED.0.fetch_add(1, Ordering::Relaxed);
        NOTIFIED.1.store(ch, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::sync::atomic::Ordering;
    use std::vec;

    use super::platform::NOTIFIED;
    use core::ptr::null_mut;

    use super::{recv, send};
    use crate::ring::{Ring, HEADER};

    /// One test, so nothing else notifies meanwhile.
    #[test]
    fn a_send_notifies_only_if_it_went_in_and_a_receive_takes_the_head() {
        let mut mem = vec![0u32; (HEADER + 8) / 4];
        // SAFETY: `mem` is zeroed, aligned and holds one 8-byte slot.
        let ring = unsafe { Ring::new(mem.as_mut_ptr().cast(), 1, 8) };
        let count = || NOTIFIED.0.load(Ordering::Relaxed);
        let before = count();
        let r = &raw const ring;
        let v = 42u64.to_le_bytes();
        // SAFETY: `ring` and `v` are valid for every call below.
        unsafe {
            assert!(send(r, 3, v.as_ptr(), 8));
            assert_eq!(
                (count(), NOTIFIED.1.load(Ordering::Relaxed)),
                (before + 1, 3)
            );
            assert!(!send(r, 3, v.as_ptr(), 8), "full: Loss");
            assert_eq!(count(), before + 1, "a lost send notifies no one");
            let mut out = [0u8; 8];
            assert!(recv(r, out.as_mut_ptr(), 8));
            assert_eq!(u64::from_le_bytes(out), 42);
            assert!(!recv(r, out.as_mut_ptr(), 8), "empty: not enabled");
            assert!(
                send(r, 3, v.as_ptr(), 8) && recv(r, null_mut(), 0),
                "dropped"
            );
            assert!(!recv(r, null_mut(), 0));
        }
    }
}
