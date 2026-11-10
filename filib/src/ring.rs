//! A buffered channel's ring: the bounded FIFO `Chan<T> c = a --> b via mr`
//! runs on, Lamport's single-producer single-consumer queue (Lamport,
//! "Specifying Concurrent Program Modules", TOPLAS 5(2), 1983, §3.4.2). A
//! send enqueues while the ring has a free slot and is lost when it has none
//! (the sender advances either way); a receive takes the head and blocks
//! while the ring is empty.
//!
//! Layout: a [`HEADER`] of two `u32` indices, `tail` at 0 and `head` at 4,
//! then `N` slots of `sizeof(T)` bytes each, packed. A value goes in and
//! comes out by copy, so a slot is free the moment it is received, and a
//! payload needs no alignment. fic computes `N` from the region and `T` and
//! rejects a channel whose region holds no slot (`tast`'s channel typing),
//! so a bound ring always has one.
//!
//! The indices run over `0..2N` and a slot is an index mod `N`, Lamport's
//! "integers modulo 2m" (p. 205): `tail − head` (mod `2N`) is the number of
//! values held, `0` empty and `N` full, so every slot is used and a full ring
//! is told from an empty one. Each index has one writer, `tail` the sender
//! and `head` the receiver, which is why one producer and one consumer need
//! no lock. The sender publishes `tail` with a release store after writing
//! the payload and the receiver reads it with an acquire load before reading
//! the payload; `head` the same way round, so the sender never overwrites a
//! slot still being read. Lamport's proof assumes sequential consistency.
//! These orderings are those of WeakRB (Lê, Guatto, Cohen, Pop, "Correct and
//! Efficient Bounded FIFO Queues", SBAC-PAD 2013, Fig. 3), proved correct in
//! the C11 model for any index modulus the slot count divides, so for 2N;
//! this ring is its case of one value per operation and no cached foreign
//! index.
//!
//! Each end keeps its own index in its own PD's [`Ring`] and only publishes
//! a copy in the header: a slot is addressed from the private index alone,
//! and the peer's published index only decides full or empty. A published
//! index out of range, or one that would make the ring hold more than `N`,
//! reads as full to the sender and empty to the receiver: a peer writing the
//! header can lose values, never move an access out of the region.
//!
//! A ring knows nothing of Microkit: it neither notifies nor waits. fic
//! notifies when a send was enqueued; a notification is one pending bit, so
//! two sends before the receiver runs wake it once, and the receiver must
//! keep receiving until [`Ring::is_empty`].
//!
//! A ring is not bound at run time: fic emits each end as a static `struct
//! fi_ring` in its PD's unit, complete before the PD runs, so there is no
//! unbound channel to answer for. The C the unit calls, one per method, are
//! `fi_enq`, `fi_deq`, `fi_is_full` and `fi_is_empty`, each on a pointer to
//! one of those rings; the image build hides them from foreign code, which
//! reaches a channel only through `!` and `?`.

use core::ptr::copy_nonoverlapping;
use core::sync::atomic::{AtomicU32, Ordering};

/// Bytes before the first slot: `tail`, then `head`.
pub const HEADER: usize = 8;

/// The most slots a ring holds, so that its indices, `0..2N`, fit a `u32`.
pub const MAX_SLOTS: u32 = i32::MAX.unsigned_abs();

/// `tail`'s offset: the sender's index, the next slot to write.
const TAIL: usize = 0;

/// `head`'s offset: the receiver's index, the next slot to read.
const HEAD: usize = 4;

/// One end of a ring: the sender's or the receiver's, each with its own
/// index into the shared region. A PD's unit defines each of its ends as a
/// static `struct fi_ring`, initialised with the region's vaddr and the
/// slot count and size fic computed and the index 0, under [`Ring::new`]'s
/// contract; this is its layout (`FI_RING` in `c_backend/ring.rs`).
#[repr(C)]
pub struct Ring {
    base: *mut u8,
    /// `N`.
    slots: u32,
    /// This end's index in `0..2N`: `tail` on the sender's end, `head` on
    /// the receiver's.
    idx: u32,
    /// A slot's bytes, `sizeof(T)`.
    slot: usize,
}

impl Ring {
    /// The ring of `slots` slots of `slot` bytes in the region at `base`.
    ///
    /// # Safety
    /// `base` is valid for reads and writes of `HEADER + slots * slot` bytes
    /// for as long as the ring is used, aligned to 4, and zeroed before
    /// either end is used. `1 <= slots <= MAX_SLOTS` and `slot >= 1`. One
    /// sender and one receiver are made over the same region; no other code
    /// touches it.
    #[must_use]
    pub const unsafe fn new(base: *mut u8, slots: u32, slot: usize) -> Self {
        Self {
            base,
            slots,
            idx: 0,
            slot,
        }
    }

    /// How many values the ring holds.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.slots as usize
    }

    /// On the sender's end: whether the ring is full, so a send would be
    /// lost.
    #[must_use]
    pub fn is_full(&self) -> bool {
        let head = self.index(HEAD).load(Ordering::Acquire);
        self.held(self.idx, head).is_none_or(|n| n == self.slots)
    }

    /// On the receiver's end: whether the ring is empty, so a receive would
    /// block.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let tail = self.index(TAIL).load(Ordering::Acquire);
        self.held(tail, self.idx).is_none_or(|n| n == 0)
    }

    /// On the sender's end: enqueue `src`, truncated to a slot. `false` is
    /// a lost send, the ring full; the sender goes on as if it had sent.
    pub fn enq(&mut self, src: &[u8]) -> bool {
        if self.is_full() {
            return false;
        }
        let n = src.len().min(self.slot);
        // SAFETY: the ring is not full, so the slot at `idx` is the
        // sender's until it publishes `tail`, and `src` is a separate slice
        // of at least `n`.
        unsafe { copy_nonoverlapping(src.as_ptr(), self.at(), n) };
        self.idx = self.next();
        self.index(TAIL).store(self.idx, Ordering::Release);
        true
    }

    /// On the receiver's end: dequeue the head into `dst`, truncated to
    /// `dst`'s length. `false` if the ring is empty.
    pub fn deq(&mut self, dst: &mut [u8]) -> bool {
        if self.is_empty() {
            return false;
        }
        let n = dst.len().min(self.slot);
        // SAFETY: the ring is not empty, so the slot at `idx` is the
        // receiver's until it publishes `head`, and `dst` is a separate
        // slice of at least `n`.
        unsafe { copy_nonoverlapping(self.at(), dst.as_mut_ptr(), n) };
        self.idx = self.next();
        self.index(HEAD).store(self.idx, Ordering::Release);
        true
    }

    /// How many values the ring holds between `tail` and `head`, `None` if
    /// either is out of `0..2N` or they are more than `N` apart.
    fn held(&self, tail: u32, head: u32) -> Option<u32> {
        let wrap = 2 * self.slots;
        if tail >= wrap || head >= wrap {
            return None;
        }
        let n = if tail >= head {
            tail - head
        } else {
            tail + wrap - head
        };
        (n <= self.slots).then_some(n)
    }

    /// The index after this end's, wrapping at `2N`.
    fn next(&self) -> u32 {
        let i = self.idx + 1;
        if i == 2 * self.slots {
            0
        } else {
            i
        }
    }

    /// The published index at `offset`, [`TAIL`] or [`HEAD`].
    #[allow(
        clippy::cast_ptr_alignment,
        reason = "`new` requires `base` aligned to 4, and both offsets are multiples of 4"
    )]
    fn index(&self, offset: usize) -> &AtomicU32 {
        // SAFETY: `new`'s contract makes `base` valid for the header and
        // aligned to 4,
        // and both offsets are multiples of 4 within it.
        unsafe { &*self.base.add(offset).cast::<AtomicU32>() }
    }

    /// The slot at this end's index.
    fn at(&self) -> *mut u8 {
        let k = (self.idx % self.slots) as usize;
        // SAFETY: `k < slots`, and `new`'s contract makes `base` valid for
        // the header and `slots` slots.
        unsafe { self.base.add(HEADER + k * self.slot) }
    }
}

/// The C functions a PD's unit calls, each on one of its static rings, by
/// their C names `fi_<name>`. Only the unit calls them: the image build
/// hides them from every other object in the PD.
mod pd {
    use core::slice::{from_raw_parts, from_raw_parts_mut};

    use super::Ring;

    /// Send `len` bytes at `src` on `ring`; false if lost.
    ///
    /// # Safety
    /// `ring` is the unit's sending end, a PD runs one thread, and `src` is
    /// valid for `len` bytes.
    #[export_name = "fi_enq"]
    pub unsafe extern "C" fn enq(ring: *mut Ring, src: *const u8, len: usize) -> bool {
        // SAFETY: the caller's contract.
        unsafe { (*ring).enq(from_raw_parts(src, len)) }
    }

    /// Receive the head of `ring` into `len` bytes at `dst`; false if
    /// empty.
    ///
    /// # Safety
    /// `ring` is the unit's receiving end, a PD runs one thread, and `dst`
    /// is valid for `len` bytes.
    #[export_name = "fi_deq"]
    pub unsafe extern "C" fn deq(ring: *mut Ring, dst: *mut u8, len: usize) -> bool {
        // SAFETY: the caller's contract.
        unsafe { (*ring).deq(from_raw_parts_mut(dst, len)) }
    }

    /// Whether a send on `ring` would be lost.
    ///
    /// # Safety
    /// `ring` is the unit's sending end.
    #[export_name = "fi_is_full"]
    pub unsafe extern "C" fn is_full(ring: *const Ring) -> bool {
        // SAFETY: the caller's contract.
        unsafe { (*ring).is_full() }
    }

    /// Whether a receive on `ring` would block.
    ///
    /// # Safety
    /// `ring` is the unit's receiving end.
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

    /// A zeroed 4-aligned region for `slots` slots of `slot` bytes, as
    /// Microkit maps one.
    fn region(slots: u32, slot: usize) -> Vec<u32> {
        vec![0; (HEADER + slots as usize * slot).div_ceil(4)]
    }

    /// The sender's and receiver's ends over the region at `base`; a test
    /// reaches the region only through `base` after.
    fn ends(base: *mut u32, slots: u32, slot: usize) -> (Ring, Ring) {
        let base = base.cast::<u8>();
        // SAFETY: the region outlives both ends in each test, is zeroed and
        // holds the header and `slots` slots.
        unsafe { (Ring::new(base, slots, slot), Ring::new(base, slots, slot)) }
    }

    fn word(v: u64) -> [u8; 8] {
        v.to_le_bytes()
    }

    fn take(rx: &mut Ring) -> Option<u64> {
        let mut out = [0u8; 8];
        rx.deq(&mut out).then(|| u64::from_le_bytes(out))
    }

    /// The layout `struct fi_ring` in a PD's unit declares.
    #[test]
    fn a_ring_is_laid_out_as_the_unit_declares_it() {
        use core::mem::{offset_of, size_of};
        assert_eq!(
            [
                offset_of!(Ring, base),
                offset_of!(Ring, slots),
                offset_of!(Ring, idx),
                offset_of!(Ring, slot),
                size_of::<Ring>()
            ],
            [0, 8, 12, 16, 24]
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
        let (mut tx, mut rx) = ends(mem.as_mut_ptr(), 3, 8);
        assert!([1, 2, 3].iter().all(|&v| tx.enq(&word(v))));
        assert!(tx.is_full());
        assert!(!tx.enq(&word(4)), "Loss");
        assert_eq!(
            [take(&mut rx), take(&mut rx), take(&mut rx), take(&mut rx)],
            [Some(1), Some(2), Some(3), None]
        );
        assert!(rx.is_empty() && !tx.is_full());
    }

    /// Against a bounded FIFO, for one slot, odd counts and a power of two,
    /// across many wraps of the indices at `2N`.
    #[test]
    fn it_matches_a_bounded_fifo_across_many_wraps() {
        for n in [1, 3, 5, 8] {
            let mut mem = region(n, 8);
            let (mut tx, mut rx) = ends(mem.as_mut_ptr(), n, 8);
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
                    assert_eq!(take(&mut rx), model.pop_front(), "{n}: step {step}");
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
        let (mut tx, _) = ends(base, 3, 3);
        for v in [0x11, 0x22, 0x33] {
            assert!(tx.enq(&[v; 3]));
        }
        // SAFETY: the region is `mem`'s, `HEADER + 9` bytes and more.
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
        let (mut tx, mut rx) = ends(mem.as_mut_ptr(), 2, 8);
        assert!(tx.enq(&[1; 12]));
        let mut out = [0u8; 12];
        assert!(rx.deq(&mut out));
        assert_eq!(out, [1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]);
    }

    /// A peer writing the header can lose values but never move an access:
    /// an index out of `0..2N`, or more than `N` from this end's, reads as
    /// full to the sender and empty to the receiver.
    #[test]
    fn a_corrupt_published_index_is_full_to_the_sender_and_empty_to_the_receiver() {
        let mut mem = region(4, 8);
        let base = mem.as_mut_ptr();
        let (mut tx, mut rx) = ends(base, 4, 8);
        // SAFETY: both offsets are words of the header in `mem`.
        let publish = |offset: usize, v: u32| unsafe { base.add(offset / 4).write(v) };
        for bad in [8, 9, u32::MAX] {
            publish(HEAD, bad);
            assert!(tx.is_full() && !tx.enq(&word(1)), "head {bad}");
        }
        publish(HEAD, 0);
        for bad in [5, 8, u32::MAX] {
            publish(TAIL, bad);
            assert!(rx.is_empty() && take(&mut rx).is_none(), "tail {bad}");
        }
    }
}
