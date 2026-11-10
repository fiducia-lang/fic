//! A buffered channel's ring: Lamport's SPSC queue (TOPLAS 1983, §3.4.2)
//! with `WeakRB`'s orderings (Lê et al., SBAC-PAD 2013, Fig. 3).
//!
//! Layout: [`HEADER`] (`tail` at 0, `head` at 4), then `N` packed slots of
//! `sizeof(T)`. Indices run mod `2N`; a slot is an index mod `N`; `tail −
//! head` is the count. Each index has one writer. A full ring loses the
//! send; an empty one blocks the receive. fic sizes `N` (`ccfg::ring`) and
//! notifies; the receiver drains until [`Ring::is_empty`]. Any header value
//! keeps every access in the region.

use core::ptr::copy_nonoverlapping;
use core::sync::atomic::{AtomicU32, Ordering};

/// Bytes before the first slot.
pub const HEADER: usize = 8;

/// So that the indices, `0..2N`, fit a `u32`.
pub const MAX_CAPACITY: u32 = i32::MAX.unsigned_abs();

/// The sender's index.
const TAIL: usize = 0;

/// The receiver's index.
const HEAD: usize = 4;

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
    pub fn is_full(&self) -> bool {
        let tail = self.index(TAIL).load(Ordering::Relaxed);
        let head = self.index(HEAD).load(Ordering::Acquire);
        self.len(tail, head) >= self.capacity
    }

    /// Receiver: a receive would block.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let head = self.index(HEAD).load(Ordering::Relaxed);
        let tail = self.index(TAIL).load(Ordering::Acquire);
        self.len(tail, head) == 0
    }

    /// Sender: enqueue `src`, cut to a slot; `false` if lost.
    pub fn enq(&self, src: &[u8]) -> bool {
        if self.is_full() {
            return false;
        }
        let tail = self.index(TAIL).load(Ordering::Relaxed);
        let n = src.len().min(self.slot_size);
        // SAFETY: not full, so the slot is the sender's until `tail` moves.
        unsafe { copy_nonoverlapping(src.as_ptr(), self.msg_at(tail), n) };
        self.index(TAIL)
            .store(self.advance(tail), Ordering::Release);
        true
    }

    /// Receiver: dequeue the head into `dst`; `false` if empty.
    pub fn deq(&self, dst: &mut [u8]) -> bool {
        if self.is_empty() {
            return false;
        }
        let head = self.index(HEAD).load(Ordering::Relaxed);
        let n = dst.len().min(self.slot_size);
        // SAFETY: not empty, so the slot is the receiver's until `head` moves.
        unsafe { copy_nonoverlapping(self.msg_at(head), dst.as_mut_ptr(), n) };
        self.index(HEAD)
            .store(self.advance(head), Ordering::Release);
        true
    }

    const fn wrap(&self) -> u32 {
        2 * self.capacity
    }

    /// `(tail − head) mod 2N`, by a compare.
    const fn len(&self, tail: u32, head: u32) -> u32 {
        if tail >= head {
            tail - head
        } else {
            tail.wrapping_add(self.wrap()).wrapping_sub(head)
        }
    }

    /// `(i + 1) mod 2N`, by a compare.
    const fn advance(&self, i: u32) -> u32 {
        if i >= self.wrap() - 1 {
            0
        } else {
            i + 1
        }
    }

    #[allow(clippy::cast_ptr_alignment, reason = "`new`: aligned to 4")]
    fn index(&self, offset: usize) -> &AtomicU32 {
        // SAFETY: an aligned word of the header (`new`).
        unsafe { &*self.base_address.add(offset).cast::<AtomicU32>() }
    }

    /// The slot of `index`, mod `N`.
    fn msg_at(&self, index: u32) -> *mut u8 {
        let k = (index % self.capacity) as usize;
        // SAFETY: `k < capacity`, in the region (`new`).
        unsafe { self.base_address.add(HEADER + k * self.slot_size) }
    }
}

/// The C calls, `fi_<name>`; the image build hides them from foreign code.
mod pd {
    use core::slice::{from_raw_parts, from_raw_parts_mut};

    use super::Ring;

    /// # Safety
    /// `ring` is a unit's ring; `src` is valid for `len` bytes.
    #[export_name = "fi_enq"]
    pub unsafe extern "C" fn enq(ring: *const Ring, src: *const u8, len: usize) -> bool {
        // SAFETY: the caller's contract.
        unsafe { (*ring).enq(from_raw_parts(src, len)) }
    }

    /// # Safety
    /// `ring` is a unit's ring; `dst` is valid for `len` bytes.
    #[export_name = "fi_deq"]
    pub unsafe extern "C" fn deq(ring: *const Ring, dst: *mut u8, len: usize) -> bool {
        // SAFETY: the caller's contract.
        unsafe { (*ring).deq(from_raw_parts_mut(dst, len)) }
    }

    /// # Safety
    /// `ring` is a unit's ring.
    #[export_name = "fi_is_full"]
    pub unsafe extern "C" fn is_full(ring: *const Ring) -> bool {
        // SAFETY: the caller's contract.
        unsafe { (*ring).is_full() }
    }

    /// # Safety
    /// `ring` is a unit's ring.
    #[export_name = "fi_is_empty"]
    pub unsafe extern "C" fn is_empty(ring: *const Ring) -> bool {
        // SAFETY: the caller's contract.
        unsafe { (*ring).is_empty() }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::slice::from_raw_parts;
    use std::collections::VecDeque;
    use std::vec;
    use std::vec::Vec;

    use super::{Ring, HEAD, HEADER, TAIL};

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
}
