//! A buffered channel's send and receive, by channel id: the only channel
//! calls exported to C, for the backends. filib finds the channel's [`Ring`]
//! and notifies through the platform's hooks; the image build hides all of
//! them from foreign code. A send notifies only if the value went in (else
//! `CoreFi`'s Loss) and the receiver asked; a receive that finds the ring
//! empty asks. `c.ready` is two calls: where the PD waits on the ring
//! (`ready_or_ask`) an empty ring is asked on, as by a receive; anywhere else
//! (`ready`) it is only looked at. The backend calls them only on a channel
//! with a ring.

use core::slice::{from_raw_parts, from_raw_parts_mut};

use crate::ring::Ring;

/// The table's size: Microkit numbers a PD's channels below 64
/// (`microkit_channel`, an `unsigned int`).
pub const CHANNELS: usize = 64;

/// `c!v`: enqueue `len` bytes at `src` on `ch`, and notify `ch` if they went
/// in and the receiver asked; `false` if lost.
///
/// # Safety
/// `ch` has a ring; `src` is valid for `len` bytes.
#[export_name = "fi_send"]
pub unsafe extern "C" fn send(ch: u32, src: *const u8, len: usize) -> bool {
    // SAFETY: the caller's contract.
    let ring = platform::ring(ch);
    let sent = ring.enq(unsafe { from_raw_parts(src, len) });
    if sent && ring.take_signal() {
        platform::notify(ch);
    }
    sent
}

/// `c?x`: take the head of `ch` into `len` bytes at `dst` (`len` 0 drops
/// it); `false` if empty, so the receive is not enabled, having asked to be
/// notified.
///
/// # Safety
/// `ch` has a ring; `dst` is valid for `len` bytes, or `len` is 0.
#[export_name = "fi_recv"]
pub unsafe extern "C" fn recv(ch: u32, dst: *mut u8, len: usize) -> bool {
    let dst: &mut [u8] = if len == 0 {
        &mut []
    } else {
        // SAFETY: the caller's contract.
        unsafe { from_raw_parts_mut(dst, len) }
    };
    let ring = platform::ring(ch);
    ring.deq(dst) || (!ring.request_signal() && ring.deq(dst))
}

/// `c.ready` where nothing waits on it: whether `ch`'s ring holds a value,
/// without taking it and without asking. The receiver alone takes values, so
/// one seen stays until it receives it.
///
/// # Safety
/// `ch` has a ring.
#[export_name = "fi_ready"]
pub unsafe extern "C" fn ready(ch: u32) -> bool {
    !platform::ring(ch).is_empty()
}

/// `c.ready` in the guard of a receive the PD waits on: as [`ready`], and on
/// an empty ring it asks to be notified, as an empty `recv` does: a PD that
/// parks on the false guard is woken by the next send.
///
/// # Safety
/// `ch` has a ring.
#[export_name = "fi_ready_or_ask"]
pub unsafe extern "C" fn ready_or_ask(ch: u32) -> bool {
    let ring = platform::ring(ch);
    !ring.is_empty() || !ring.request_signal()
}

/// Microkit: every unit defines `fic_rings`, its rings by channel id (zero
/// where a channel has none), and `fic_notify` around the inline
/// `microkit_notify`.
#[cfg(target_os = "none")]
mod platform {
    use core::ptr::addr_of;

    use super::{Ring, CHANNELS};

    extern "C" {
        static fic_rings: [Ring; CHANNELS];
        fn fic_notify(ch: u32);
    }

    pub(super) fn ring(ch: u32) -> &'static Ring {
        // SAFETY: the unit's table is constant, initialised before the PD runs.
        let rings = unsafe { &*addr_of!(fic_rings) };
        &rings[ch as usize]
    }

    pub(super) fn notify(ch: u32) {
        // SAFETY: the unit defines it; it only signals `ch`.
        unsafe { fic_notify(ch) }
    }
}

/// The host: a test installs the rings, and notifications are recorded.
#[cfg(not(target_os = "none"))]
mod platform {
    use core::ptr::null_mut;
    use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

    use super::{Ring, CHANNELS};

    pub(crate) static RINGS: [AtomicPtr<Ring>; CHANNELS] =
        [const { AtomicPtr::new(null_mut()) }; CHANNELS];

    /// How many notifications, and the last channel notified.
    pub(crate) static NOTIFIED: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));

    pub(super) fn ring(ch: u32) -> &'static Ring {
        let p = RINGS[ch as usize].load(Ordering::Relaxed);
        // SAFETY: a test installs a ring that outlives its use.
        unsafe { p.as_ref() }.expect("a channel with a ring")
    }

    pub(super) fn notify(ch: u32) {
        NOTIFIED.0.fetch_add(1, Ordering::Relaxed);
        NOTIFIED.1.store(u64::from(ch), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::ptr::null_mut;
    use core::sync::atomic::Ordering;
    use std::boxed::Box;
    use std::vec;

    use super::platform::ring;
    use super::platform::{NOTIFIED, RINGS};
    use super::{ready, ready_or_ask, recv, send};
    use crate::ring::{Ring, HEADER};

    /// One test, so nothing else notifies meanwhile.
    #[test]
    fn a_send_notifies_only_if_it_went_in_and_was_asked_for() {
        let mem = Box::leak(vec![0u32; (HEADER + 8) / 4].into_boxed_slice());
        // SAFETY: `mem` is zeroed, aligned, holds one 8-byte slot, and lives
        // for the rest of the run.
        let ring = Box::leak(Box::new(unsafe {
            Ring::new(mem.as_mut_ptr().cast(), 1, 8)
        }));
        RINGS[3].store(ring, Ordering::Relaxed);
        let count = || NOTIFIED.0.load(Ordering::Relaxed);
        let before = count();
        let v = 42u64.to_le_bytes();
        let mut out = [0u8; 8];
        // SAFETY: `v` and `out` are 8 bytes; the null pointers have length 0.
        unsafe {
            assert!(send(3, v.as_ptr(), 8));
            assert_eq!(
                (count(), NOTIFIED.1.load(Ordering::Relaxed)),
                (before + 1, 3)
            );
            assert!(!send(3, v.as_ptr(), 8), "full: Loss");
            assert_eq!(count(), before + 1, "a lost send notifies no one");
            assert!(recv(3, out.as_mut_ptr(), 8));
            assert_eq!(u64::from_le_bytes(out), 42);
            assert!(send(3, v.as_ptr(), 8));
            assert_eq!(count(), before + 1, "not asked: the receiver is draining");
            assert!(recv(3, null_mut(), 0), "dropped");
            assert!(
                !recv(3, out.as_mut_ptr(), 8),
                "empty: not enabled, and asks"
            );
            assert!(send(3, v.as_ptr(), 8));
            assert_eq!(count(), before + 2, "asked: notified");
        }
    }

    /// `ready` sees a value without taking it and never asks; `ready_or_ask`
    /// asks on an empty ring, so the next send notifies.
    #[test]
    fn ready_sees_a_value_without_taking_it() {
        let mem = Box::leak(vec![0u32; (HEADER + 8) / 4].into_boxed_slice());
        // SAFETY: as in the test above.
        let ring = Box::leak(Box::new(unsafe {
            Ring::new(mem.as_mut_ptr().cast(), 1, 8)
        }));
        RINGS[4].store(ring, Ordering::Relaxed);
        let v = 7u64.to_le_bytes();
        let mut out = [0u8; 8];
        // SAFETY: `v` and `out` are 8 bytes.
        unsafe {
            // A zeroed ring asks; claim that, so only what follows asks.
            assert!(ring.take_signal());
            assert!(!ready(4));
            assert!(ring.enq(&v));
            assert!(!ring.take_signal(), "a look did not ask");
            assert!(ready(4) && ready_or_ask(4) && ready(4), "still there");
            assert!(recv(4, out.as_mut_ptr(), 8));
            assert!(!ready_or_ask(4));
            assert!(ring.enq(&v) && ring.take_signal(), "asked");
        }
    }

    /// The precondition broken: a panic, never an access.
    #[test]
    #[should_panic(expected = "a channel with a ring")]
    fn a_channel_with_no_ring_panics() {
        ring(5);
    }

    #[test]
    #[should_panic(expected = "index out of bounds")]
    fn a_channel_id_past_the_table_panics() {
        ring(99);
    }
}
