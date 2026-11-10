//! A buffered channel's ring: Lamport's SPSC queue (TOPLAS 1983, §3.4.2)
//! with `WeakRB`'s orderings (Lê et al., SBAC-PAD 2013, Fig. 3).
//!
//! Layout: [`HEADER`] (`tail` at 0, `head` at 4, `signalled` at 8), then
//! `N` packed slots of `sizeof(T)`. Indices run mod `2N`; a slot is an index
//! mod `N`; `tail − head` is the count. Each index has one writer. A full
//! ring loses the send; an empty one blocks the receive. fic sizes `N`
//! (`ccfg::ring`) and notifies (`chan.rs`); the receiver drains until empty.
//! Any header value keeps every access in the region.
//!
//! `signalled` is sDDF's consumer-signalled flag: 0 asks the sender for a
//! notification, so a zeroed ring starts out asking. Each end stores one
//! word, then a `SeqCst` fence, then reads the other's: one of them sees
//! the other, so no wake-up is lost.

use core::ptr::copy_nonoverlapping;
use core::sync::atomic::{fence, AtomicU32, Ordering};

use crate::arithmetic::{advance, len, slot_idx};

/// Bytes before the first slot.
pub const HEADER: usize = 16;

/// So that the indices, `0..2N`, fit a `u32`.
pub const MAX_CAPACITY: u32 = i32::MAX.unsigned_abs();

/// The sender's index.
const TAIL: usize = 0;

/// The receiver's index.
const HEAD: usize = 4;

/// 0: the receiver asks to be notified.
const SIGNALLED: usize = 8;

/// A ring, as either end sees it; `struct fi_ring` in the unit.
#[repr(C)]
pub struct Ring {
    base_address: *mut u8,
    /// `N`.
    capacity: u32,
    /// `sizeof(T)`.
    slot_size: usize,
}

impl Ring {
    /// # Safety
    /// `base_address` is valid for `HEADER + capacity * slot_size` bytes while
    /// the ring is used, aligned to 4 and zeroed;
    /// `1 <= capacity <= MAX_CAPACITY`, `slot_size >= 1`; only one sender and one
    /// receiver write it.
    #[must_use]
    pub const unsafe fn new(base_address: *mut u8, capacity: u32, slot_size: usize) -> Self {
        Self {
            base_address,
            capacity,
            slot_size,
        }
    }

    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity as usize
    }

    /// Sender: a send would be lost.
    #[must_use]
    pub(crate) fn is_full(&self) -> bool {
        let tail = self.index(TAIL).load(Ordering::Relaxed);
        let head = self.index(HEAD).load(Ordering::Acquire);
        len(self.capacity, tail, head) >= self.capacity
    }

    /// Receiver: a receive would block.
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        let head = self.index(HEAD).load(Ordering::Relaxed);
        let tail = self.index(TAIL).load(Ordering::Acquire);
        len(self.capacity, tail, head) == 0
    }

    /// Sender: enqueue `src`, cut to a slot; `false` if lost.
    pub(crate) fn enq(&self, src: &[u8]) -> bool {
        if self.is_full() {
            return false;
        }
        let tail = self.index(TAIL).load(Ordering::Relaxed);
        let n = src.len().min(self.slot_size);
        // SAFETY: not full, so the slot is the sender's until `tail` moves.
        unsafe { copy_nonoverlapping(src.as_ptr(), self.msg_at(tail), n) };
        self.index(TAIL)
            .store(advance(self.capacity, tail), Ordering::Release);
        true
    }

    /// Receiver: dequeue the head into `dst`; `false` if empty.
    pub(crate) fn deq(&self, dst: &mut [u8]) -> bool {
        if self.is_empty() {
            return false;
        }
        let head = self.index(HEAD).load(Ordering::Relaxed);
        let n = dst.len().min(self.slot_size);
        // SAFETY: not empty, so the slot is the receiver's until `head` moves.
        unsafe { copy_nonoverlapping(self.msg_at(head), dst.as_mut_ptr(), n) };
        self.index(HEAD)
            .store(advance(self.capacity, head), Ordering::Release);
        true
    }

    /// Sender, after an `enq`: whether to notify; claims the request.
    pub(crate) fn take_signal(&self) -> bool {
        fence(Ordering::SeqCst);
        self.index(SIGNALLED).swap(1, Ordering::Relaxed) == 0
    }

    /// Receiver, having found the ring empty: ask to be notified; `true` if
    /// it is still empty, so the receiver may park.
    pub(crate) fn request_signal(&self) -> bool {
        self.index(SIGNALLED).store(0, Ordering::Relaxed);
        fence(Ordering::SeqCst);
        if self.is_empty() {
            return true;
        }
        self.index(SIGNALLED).store(1, Ordering::Relaxed);
        false
    }

    #[allow(clippy::cast_ptr_alignment, reason = "`new`: aligned to 4")]
    fn index(&self, offset: usize) -> &AtomicU32 {
        // SAFETY: an aligned word of the header (`new`).
        unsafe { &*self.base_address.add(offset).cast::<AtomicU32>() }
    }

    /// The slot of `index`, mod `N`.
    fn msg_at(&self, index: u32) -> *mut u8 {
        let k = slot_idx(self.capacity, index) as usize;
        // SAFETY: `k < capacity`, in the region (`new`).
        unsafe { self.base_address.add(HEADER + k * self.slot_size) }
    }
}

/// Kani (`cargo kani -p filib`): no access leaves the region, whatever the
/// header holds (#637). The region is allocated at exactly the ring's size,
/// so an access past it fails the proof, and the three header words hold any
/// values, as a faulty peer might leave them. Every capacity is covered; the
/// slot size is one of `SLOTS`, as a product of two unknowns is
/// beyond the solver.
#[cfg(kani)]
mod proofs {
    extern crate std;

    use std::alloc::{alloc_zeroed, Layout};

    use super::{Ring, HEAD, HEADER, MAX_CAPACITY, SIGNALLED, TAIL};

    /// The longest value a harness sends or receives.
    const VALUE: usize = 16;

    /// A ring's slot size: a byte, a word, and two that are not powers of two.
    const SLOTS: [usize; 4] = [1, 3, 8, 24];

    /// A ring of any capacity, over a region of exactly its size, with any
    /// header.
    fn any_ring() -> Ring {
        let capacity: u32 = kani::any();
        let slot_size: usize = kani::any();
        kani::assume(1 <= capacity && capacity <= MAX_CAPACITY);
        kani::assume(SLOTS.contains(&slot_size));
        let size = HEADER + capacity as usize * slot_size;
        let layout = Layout::from_size_align(size, 4).expect("a layout");
        // SAFETY: the size is not zero.
        let base = unsafe { alloc_zeroed(layout) };
        kani::assume(!base.is_null());
        for offset in [TAIL, HEAD, SIGNALLED] {
            // SAFETY: an aligned word of the header.
            unsafe { base.add(offset).cast::<u32>().write(kani::any()) };
        }
        // SAFETY: the region is as `new` asks; one thread uses it.
        unsafe { Ring::new(base, capacity, slot_size) }
    }

    #[kani::proof]
    fn a_send_stays_in_the_region() {
        let ring = any_ring();
        let src: [u8; VALUE] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= VALUE);
        let _ = ring.is_full();
        let _ = ring.enq(&src[..len]);
        let _ = ring.take_signal();
    }

    #[kani::proof]
    fn a_receive_stays_in_the_region() {
        let ring = any_ring();
        let mut dst = [0u8; VALUE];
        let len: usize = kani::any();
        kani::assume(len <= VALUE);
        let _ = ring.is_empty();
        let _ = ring.deq(&mut dst[..len]);
        let _ = ring.request_signal();
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::slice::from_raw_parts;
    use std::collections::VecDeque;
    use std::vec;
    use std::vec::Vec;

    use super::{Ring, HEAD, HEADER, SIGNALLED, TAIL};

    /// A zeroed, 4-aligned region, as Microkit maps one.
    fn region(capacity: u32, slot_size: usize) -> Vec<u32> {
        vec![0; (HEADER + capacity as usize * slot_size).div_ceil(4)]
    }

    /// Both ends over the region at `base`.
    fn ends(base: *mut u32, capacity: u32, slot_size: usize) -> (Ring, Ring) {
        let base = base.cast::<u8>();
        // SAFETY: the region outlives both ends, zeroed and large enough.
        unsafe {
            (
                Ring::new(base, capacity, slot_size),
                Ring::new(base, capacity, slot_size),
            )
        }
    }

    fn word(v: u64) -> [u8; 8] {
        v.to_le_bytes()
    }

    fn take(rx: &Ring) -> Option<u64> {
        let mut out = [0u8; 8];
        rx.deq(&mut out).then(|| u64::from_le_bytes(out))
    }

    /// `struct fi_ring`'s layout.
    #[test]
    fn a_ring_is_laid_out_as_the_unit_declares_it() {
        use core::mem::{offset_of, size_of};
        assert_eq!(
            [
                offset_of!(Ring, base_address),
                offset_of!(Ring, capacity),
                offset_of!(Ring, slot_size),
                size_of::<Ring>()
            ],
            [0, 8, 16, 24]
        );
    }

    #[test]
    fn a_new_ring_is_empty_and_not_full() {
        let mut mem = region(4, 8);
        let (tx, rx) = ends(mem.as_mut_ptr(), 4, 8);
        assert_eq!(tx.capacity(), 4);
        assert!(!tx.is_full() && rx.is_empty());
    }

    #[test]
    fn a_full_ring_loses_the_send_and_keeps_its_values_in_order() {
        let mut mem = region(3, 8);
        let (tx, rx) = ends(mem.as_mut_ptr(), 3, 8);
        assert!([1, 2, 3].iter().all(|&v| tx.enq(&word(v))));
        assert!(tx.is_full());
        assert!(!tx.enq(&word(4)), "Loss");
        assert_eq!(
            [take(&rx), take(&rx), take(&rx), take(&rx)],
            [Some(1), Some(2), Some(3), None]
        );
        assert!(rx.is_empty() && !tx.is_full());
    }

    /// Against a bounded FIFO, across many wraps.
    #[test]
    fn it_matches_a_bounded_fifo_across_many_wraps() {
        for n in [1, 3, 5, 8] {
            let mut mem = region(n, 8);
            let (tx, rx) = ends(mem.as_mut_ptr(), n, 8);
            let mut model: VecDeque<u64> = VecDeque::new();
            let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
            for step in 0..10_000_u64 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                if seed >> 62 < 2 {
                    let sent = tx.enq(&word(step));
                    assert_eq!(sent, model.len() < n as usize, "{n}: step {step}");
                    if sent {
                        model.push_back(step);
                    }
                } else {
                    assert_eq!(take(&rx), model.pop_front(), "{n}: step {step}");
                }
                assert_eq!(tx.is_full(), model.len() == n as usize, "{n}: step {step}");
                assert_eq!(rx.is_empty(), model.is_empty(), "{n}: step {step}");
            }
        }
    }

    #[test]
    fn slots_are_packed_after_the_header() {
        let mut mem = region(3, 3);
        let base = mem.as_mut_ptr();
        let (tx, _) = ends(base, 3, 3);
        for v in [0x11, 0x22, 0x33] {
            assert!(tx.enq(&[v; 3]));
        }
        // SAFETY: within `mem`.
        let bytes = unsafe { from_raw_parts(base.cast::<u8>(), HEADER + 9) };
        assert_eq!(
            &bytes[HEADER..HEADER + 9],
            [0x11, 0x11, 0x11, 0x22, 0x22, 0x22, 0x33, 0x33, 0x33]
        );
        assert_eq!(bytes[TAIL..TAIL + 4], 3u32.to_ne_bytes(), "tail published");
    }

    #[test]
    fn a_long_value_is_cut_to_the_slot_and_a_short_one_leaves_the_rest() {
        let mut mem = region(2, 8);
        let (tx, rx) = ends(mem.as_mut_ptr(), 2, 8);
        assert!(tx.enq(&[1; 12]));
        let mut out = [0u8; 12];
        assert!(rx.deq(&mut out));
        assert_eq!(out, [1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]);
    }

    /// Any header value stays in the region (checked under Miri).
    #[test]
    fn any_header_keeps_every_access_in_the_region() {
        const N: u32 = 4;
        let mut mem = region(N, 8);
        let base = mem.as_mut_ptr();
        let (tx, rx) = ends(base, N, 8);
        // SAFETY: header words of `mem`.
        let write = |offset: usize, v: u32| unsafe { base.add(offset / 4).write(v) };
        let values = [
            0,
            1,
            N - 1,
            N,
            N + 1,
            2 * N - 1,
            2 * N,
            2 * N + 1,
            u32::MAX - 1,
            u32::MAX,
        ];
        for tail in values {
            for head in values {
                write(TAIL, tail);
                write(HEAD, head);
                let _ = tx.enq(&word(7));
                let _ = take(&rx);
            }
        }
    }

    fn signalled(base: *mut u32) -> u32 {
        // SAFETY: a header word of the region.
        unsafe { base.add(SIGNALLED / 4).read() }
    }

    #[test]
    fn a_zeroed_ring_asks_for_the_first_notification_only() {
        let mut mem = region(4, 8);
        let (tx, _) = ends(mem.as_mut_ptr(), 4, 8);
        assert!(tx.enq(&word(1)) && tx.take_signal(), "zeroed: asked");
        assert!(tx.enq(&word(2)) && !tx.take_signal(), "already notified");
    }

    #[test]
    fn a_receiver_that_parks_is_notified_by_the_next_send() {
        let mut mem = region(4, 8);
        let base = mem.as_mut_ptr();
        let (tx, rx) = ends(base, 4, 8);
        assert!(tx.enq(&word(1)) && tx.take_signal());
        assert_eq!(take(&rx), Some(1));
        assert!(rx.request_signal(), "empty: parks");
        assert_eq!(signalled(base), 0);
        assert!(tx.enq(&word(2)) && tx.take_signal(), "woken");
        assert_eq!(signalled(base), 1);
    }

    /// The send lands between the request and the re-check: the receiver
    /// cancels and takes it; the sender, seeing 1, does not notify.
    #[test]
    fn a_value_sent_while_the_receiver_asks_is_taken_not_lost() {
        let mut mem = region(4, 8);
        let base = mem.as_mut_ptr();
        let (tx, rx) = ends(base, 4, 8);
        assert!(tx.enq(&word(1)) && tx.take_signal());
        assert_eq!(take(&rx), Some(1));
        assert!(tx.enq(&word(2)));
        assert!(!rx.request_signal(), "the re-check sees it");
        assert!(!tx.take_signal(), "cancelled");
        assert_eq!(take(&rx), Some(2));
    }

    /// The sender reads the request first: it notifies, and the receiver's
    /// re-check also sees the value; a spurious wake-up, never a lost one.
    #[test]
    fn a_request_the_sender_sees_first_is_answered() {
        let mut mem = region(4, 8);
        let base = mem.as_mut_ptr();
        let (tx, rx) = ends(base, 4, 8);
        assert!(tx.enq(&word(1)) && tx.take_signal());
        assert_eq!(take(&rx), Some(1));
        assert!(rx.request_signal());
        assert!(tx.enq(&word(2)) && tx.take_signal());
        assert_eq!(take(&rx), Some(2));
    }

    /// Two threads; the sender waits for each value to be taken before the
    /// next, so every value is the last one and a lost wake-up parks the
    /// receiver for good. Checked under Miri.
    #[test]
    fn no_wake_up_is_lost_between_two_threads() {
        use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use std::sync::Arc;
        use std::thread;

        const VALUES: u64 = if cfg!(miri) { 30 } else { 20_000 };
        let mut mem = region(2, 8);
        let base = mem.as_mut_ptr() as usize;
        let pending = Arc::new(AtomicBool::new(false));
        let taken = Arc::new(AtomicU64::new(0));
        let receiver = {
            let (pending, taken) = (Arc::clone(&pending), Arc::clone(&taken));
            thread::spawn(move || {
                let (_, rx) = ends(base as *mut u32, 2, 8);
                while taken.load(Ordering::Relaxed) < VALUES {
                    match take(&rx) {
                        Some(v) => {
                            assert_eq!(v, taken.load(Ordering::Relaxed));
                            taken.fetch_add(1, Ordering::Release);
                        }
                        None if rx.request_signal() => {
                            while !pending.swap(false, Ordering::Acquire) {
                                thread::park();
                            }
                        }
                        None => {}
                    }
                }
            })
        };
        let (tx, _) = ends(base as *mut u32, 2, 8);
        for v in 0..VALUES {
            assert!(tx.enq(&word(v)));
            if tx.take_signal() {
                pending.store(true, Ordering::Release);
                receiver.thread().unpark();
            }
            while taken.load(Ordering::Acquire) <= v {
                thread::yield_now();
            }
        }
        receiver.join().expect("the receiver");
    }
}
