//! A buffered channel's send and receive, by channel id: the only channel
//! calls exported to C, for the backends. filib finds the channel's [`Ring`]
//! and notifies through the platform's hooks; the image build hides all of
//! them from foreign code. A send notifies only if the value went in (else
//! `CoreFi`'s Loss). A channel with no ring is never called (the backend
//! calls only buffered channels), so calling one faults: `false` is only
//! Loss or empty.

use core::slice::{from_raw_parts, from_raw_parts_mut};

use crate::ring::Ring;

/// The table's size: Microkit numbers a PD's channels below 64
/// (`microkit_channel`, an `unsigned int`).
pub const CHANNELS: usize = 64;

/// `c!v`: enqueue `len` bytes at `src` on `ch`, and notify `ch` if they went
/// in; `false` if lost.
///
/// # Safety
/// `src` is valid for `len` bytes.
#[export_name = "fi_send"]
pub unsafe extern "C" fn send(ch: u32, src: *const u8, len: usize) -> bool {
    // SAFETY: the caller's contract.
    send_bytes(ch, unsafe { from_raw_parts(src, len) })
}

/// `c?x`: take the head of `ch` into `len` bytes at `dst` (`len` 0 drops
/// it); `false` if empty, so the receive is not enabled.
///
/// # Safety
/// `dst` is valid for `len` bytes, or `len` is 0.
#[export_name = "fi_recv"]
pub unsafe extern "C" fn recv(ch: u32, dst: *mut u8, len: usize) -> bool {
    if len == 0 {
        return recv_bytes(ch, &mut []);
    }
    // SAFETY: the caller's contract.
    recv_bytes(ch, unsafe { from_raw_parts_mut(dst, len) })
}

fn send_bytes(ch: u32, src: &[u8]) -> bool {
    let ring = platform::ring(ch).unwrap_or_else(|| platform::fault(ch));
    let sent = ring.enq(src);
    if sent {
        platform::notify(ch);
    }
    sent
}

fn recv_bytes(ch: u32, dst: &mut [u8]) -> bool {
    platform::ring(ch)
        .unwrap_or_else(|| platform::fault(ch))
        .deq(dst)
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

    pub(super) fn ring(ch: u32) -> Option<&'static Ring> {
        let i = usize::try_from(ch).ok()?;
        // SAFETY: the unit's table is constant, initialised before the PD runs.
        let ring = unsafe { &*addr_of!(fic_rings) }.get(i)?;
        (ring.capacity() > 0).then_some(ring)
    }

    pub(super) fn notify(ch: u32) {
        // SAFETY: the unit defines it; it only signals `ch`.
        unsafe { fic_notify(ch) }
    }

    /// An undefined instruction: seL4 suspends the PD and reports the fault.
    pub(super) fn fault(_ch: u32) -> ! {
        // SAFETY: it only traps.
        unsafe { core::arch::asm!("udf #0", options(noreturn)) }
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

    pub(super) fn ring(ch: u32) -> Option<&'static Ring> {
        let p = RINGS
            .get(usize::try_from(ch).ok()?)?
            .load(Ordering::Relaxed);
        // SAFETY: a test installs a ring that outlives its use.
        unsafe { p.as_ref() }
    }

    pub(super) fn notify(ch: u32) {
        NOTIFIED.0.fetch_add(1, Ordering::Relaxed);
        NOTIFIED.1.store(u64::from(ch), Ordering::Relaxed);
    }

    pub(super) fn fault(ch: u32) -> ! {
        panic!("channel {ch} has no ring")
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::ptr::null_mut;
    use core::sync::atomic::Ordering;
    use std::boxed::Box;
    use std::vec;

    use super::platform::{NOTIFIED, RINGS};
    use super::{recv, recv_bytes, send, send_bytes};
    use crate::ring::{Ring, HEADER};

    /// One test, so nothing else notifies meanwhile.
    #[test]
    fn a_send_notifies_only_if_it_went_in_and_a_receive_takes_the_head() {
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
            assert!(!recv(3, out.as_mut_ptr(), 8), "empty: not enabled");
            assert!(send(3, v.as_ptr(), 8) && recv(3, null_mut(), 0), "dropped");
        }
    }

    #[test]
    #[should_panic(expected = "channel 5 has no ring")]
    fn a_channel_with_no_ring_faults() {
        recv_bytes(5, &mut []);
    }

    #[test]
    #[should_panic(expected = "channel 99 has no ring")]
    fn a_channel_id_past_the_table_faults() {
        send_bytes(99, &[0]);
    }
}
