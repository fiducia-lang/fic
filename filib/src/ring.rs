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
//! payload needs no alignment. fic computes `N`, the ring's capacity, from
//! the region and `T`, and rejects a channel whose region holds no slot
//! (`ccfg::ring`, in fic's middle end), so a ring always has one.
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
//! These orderings are those of `WeakRB` (Lê, Guatto, Cohen, Pop, "Correct and
//! Efficient Bounded FIFO Queues", SBAC-PAD 2013, Fig. 3), proved correct in
//! the C11 model for any index modulus the slot count divides, so for 2N;
//! this ring is its case of one value per operation and no cached foreign
//! index.
//!
//! Both indices live only in the header: each end reads its own index
//! there (relaxed: only it writes it) and the peer's (acquire), exactly
//! `WeakRB`'s accesses. Only filib writes the header, each end its own index:
//! fic's generated code reaches the ring only through these calls, and
//! foreign code never names the region (the unit does not export it). A
//! corrupt header can only lose or garble this channel's values: a slot is
//! an index mod `N` and the count is wrapping arithmetic, so whatever the
//! header holds, every access stays in the region.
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

/// The largest capacity, so that the indices, `0..2N`, fit a `u32`.
pub const MAX_CAPACITY: u32 = i32::MAX.unsigned_abs();

/// `tail`'s offset: the sender's index, the next slot to write.
const TAIL: usize = 0;

/// `head`'s offset: the receiver's index, the next slot to read.
const HEAD: usize = 4;

/// A ring over its region, as either end sees it: the ring keeps no state
/// of its own, both indices being in the header. A PD's unit defines each
/// of its ends as a static `struct fi_ring`, initialised with the region's
/// vaddr and the capacity and slot size fic computed, under [`Ring::new`]'s
/// contract; this is its layout (`DECLS` in `c_backend/ring.rs`).
#[repr(C)]
pub struct Ring {
    base_address: *mut u8,
    /// `N`, how many values the ring holds.
    capacity: u32,
    /// A slot's bytes, `sizeof(T)`.
    slot: usize,
}

impl Ring {
    /// The ring of `capacity` slots of `slot` bytes in the region at
    /// `base_address`. fic computes both from the region and the payload
    /// type (`ccfg::ring`); neither is the user's to set.
    ///
    /// # Safety
    /// `base_address` is valid for reads and writes of
    /// `HEADER + capacity * slot` bytes for as long as the ring is used,
    /// aligned to 4, and zeroed before either end is used.
    /// `1 <= capacity <= MAX_CAPACITY` and `slot >= 1`. One sender and one
    /// receiver use the same region; no other code writes it.
    #[must_use]
    pub const unsafe fn new(base_address: *mut u8, capacity: u32, slot: usize) -> Self {
        Self {
            base_address,
            capacity,
            slot,
        }
    }

    /// How many values the ring holds.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity as usize
    }

    /// On the sender's end: whether the ring is full, so a send would be
    /// lost.
    #[must_use]
    pub fn is_full(&self) -> bool {
        let tail = self.index(TAIL).load(Ordering::Relaxed);
        let head = self.index(HEAD).load(Ordering::Acquire);
        self.len(tail, head) >= self.capacity
    }

    /// On the receiver's end: whether the ring is empty, so a receive would
    /// block.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let head = self.index(HEAD).load(Ordering::Relaxed);
        let tail = self.index(TAIL).load(Ordering::Acquire);
        self.len(tail, head) == 0
    }

    /// On the sender's end: enqueue `src`, truncated to a slot. `false` is
    /// a lost send, the ring full; the sender goes on as if it had sent.
    pub fn enq(&self, src: &[u8]) -> bool {
        if self.is_full() {
            return false;
        }
        let tail = self.index(TAIL).load(Ordering::Relaxed);
        let n = src.len().min(self.slot);
        // SAFETY: the ring is not full, so the slot at `tail` is the
        // sender's until it publishes `tail`, and `src` is a separate slice
        // of at least `n`.
        unsafe { copy_nonoverlapping(src.as_ptr(), self.msg_at(tail), n) };
        self.index(TAIL)
            .store(self.advance(tail), Ordering::Release);
        true
    }

    /// On the receiver's end: dequeue the head into `dst`, truncated to
    /// `dst`'s length. `false` if the ring is empty.
    pub fn deq(&self, dst: &mut [u8]) -> bool {
        if self.is_empty() {
            return false;
        }
        let head = self.index(HEAD).load(Ordering::Relaxed);
        let n = dst.len().min(self.slot);
        // SAFETY: the ring is not empty, so the slot at `head` is the
        // receiver's until it publishes `head`, and `dst` is a separate
        // slice of at least `n`.
        unsafe { copy_nonoverlapping(self.msg_at(head), dst.as_mut_ptr(), n) };
        self.index(HEAD)
            .store(self.advance(head), Ordering::Release);
        true
    }

    /// `2N`, where the indices wrap.
    const fn wrap(&self) -> u32 {
        2 * self.capacity
    }

    /// How many values the ring holds, `(tail − head) mod 2N`: at most `N`
    /// while the header is only written by filib, and defined whatever it
    /// holds.
    fn len(&self, tail: u32, head: u32) -> u32 {
        tail.wrapping_sub(head).wrapping_add(self.wrap()) % self.wrap()
    }

    /// The index after `i`, wrapping at `2N` (and a corrupt `i` past it
    /// back to 0): a compare, not a division.
    const fn advance(&self, i: u32) -> u32 {
        if i >= self.wrap() - 1 {
            0
        } else {
            i + 1
        }
    }

    /// The header index at `offset`, [`TAIL`] or [`HEAD`].
    #[allow(
        clippy::cast_ptr_alignment,
        reason = "`new` requires `base_address` aligned to 4, and both offsets are multiples of 4"
    )]
    fn index(&self, offset: usize) -> &AtomicU32 {
        // SAFETY: `new`'s contract makes `base_address` valid for the header
        // and aligned to 4, and both offsets are multiples of 4 within it.
        unsafe { &*self.base_address.add(offset).cast::<AtomicU32>() }
    }

    /// The start of the slot holding the message at `index`: the index
    /// mod `N`, so in the region for every `index`.
    fn msg_at(&self, index: u32) -> *mut u8 {
        let k = (index % self.capacity) as usize;
        // SAFETY: `k < capacity`, and `new`'s contract makes `base_address`
        // valid for the header and `capacity` slots.
        unsafe { self.base_address.add(HEADER + k * self.slot) }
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
    /// `ring` is one of the unit's sending ends, and `src` is valid for
    /// `len` bytes.
    #[export_name = "fi_enq"]
    pub unsafe extern "C" fn enq(ring: *const Ring, src: *const u8, len: usize) -> bool {
        // SAFETY: the caller's contract.
        unsafe { (*ring).enq(from_raw_parts(src, len)) }
    }

    /// Receive the head of `ring` into `len` bytes at `dst`; false if
    /// empty.
    ///
    /// # Safety
    /// `ring` is one of the unit's receiving ends, and `dst` is valid for
    /// `len` bytes.
    #[export_name = "fi_deq"]
    pub unsafe extern "C" fn deq(ring: *const Ring, dst: *mut u8, len: usize) -> bool {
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

    /// A zeroed 4-aligned region for `capacity` slots of `slot` bytes, as
    /// Microkit maps one.
    fn region(capacity: u32, slot: usize) -> Vec<u32> {
        vec![0; (HEADER + capacity as usize * slot).div_ceil(4)]
    }

    /// The sender's and receiver's ends over the region at `base`; a test
    /// reaches the region only through `base` after.
    fn ends(base: *mut u32, capacity: u32, slot: usize) -> (Ring, Ring) {
        let base = base.cast::<u8>();
        // SAFETY: the region outlives both ends in each test, is zeroed and
        // holds the header and `capacity` slots.
        unsafe {
            (
                Ring::new(base, capacity, slot),
                Ring::new(base, capacity, slot),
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

    /// The layout `struct fi_ring` in a PD's unit declares.
    #[test]
    fn a_ring_is_laid_out_as_the_unit_declares_it() {
        use core::mem::{offset_of, size_of};
        assert_eq!(
            [
                offset_of!(Ring, base_address),
                offset_of!(Ring, capacity),
                offset_of!(Ring, slot),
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

    /// Against a bounded FIFO, for one slot, odd counts and a power of two,
    /// across many wraps of the indices at `2N`.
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
        let (tx, rx) = ends(mem.as_mut_ptr(), 2, 8);
        assert!(tx.enq(&[1; 12]));
        let mut out = [0u8; 12];
        assert!(rx.deq(&mut out));
        assert_eq!(out, [1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]);
    }

    /// Whatever the header holds, `enq` and `deq` stay in the region and do
    /// not panic: a slot is an index mod `N`, and the count wraps. Under
    /// Miri, an access past the exact-size region is an error.
    #[test]
    fn any_header_keeps_every_access_in_the_region() {
        const N: u32 = 4;
        let mut mem = region(N, 8);
        let base = mem.as_mut_ptr();
        let (tx, rx) = ends(base, N, 8);
        // SAFETY: both offsets are words of the header in `mem`.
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
