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
//! slot still being read. These are the orderings of the queue's proof in the
//! C11 model (Lê, Guatto, Cohen, Pop, "Correct and Efficient Bounded FIFO
//! Queues", SBAC-PAD 2013).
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
//! The C a PD's unit calls, one per method, are `fi_bind`, `fi_enq`,
//! `fi_deq`, `fi_is_full` and `fi_is_empty`, each naming the channel by its
//! id.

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
/// index into the shared region.
pub struct Ring {
    base: *mut u8,
    /// `N`.
    slots: u32,
    /// A slot's bytes, `sizeof(T)`.
    slot: usize,
    /// This end's index in `0..2N`: `tail` on the sender's end, `head` on
    /// the receiver's.
    idx: u32,
}

impl Ring {
    /// The ring of `slots` slots of `slot` bytes in the region at `base`.
    ///
    /// # Safety
    /// `base` is valid for reads and writes of `HEADER + slots * slot` bytes
    /// for as long as the ring is used, aligned to 4, and zeroed before
    /// either end binds. `1 <= slots <= MAX_SLOTS` and `slot >= 1`. One
    /// sender and one receiver bind the same region; no other code touches
    /// it.
    #[must_use]
    pub unsafe fn bind(base: *mut u8, slots: u32, slot: usize) -> Self {
        Self {
            base,
            slots,
            slot,
            idx: 0,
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
        reason = "`bind` requires `base` aligned to 4, and both offsets are multiples of 4"
    )]
    fn index(&self, offset: usize) -> &AtomicU32 {
        // SAFETY: `bind` made `base` valid for the header and aligned to 4,
        // and both offsets are multiples of 4 within it.
        unsafe { &*self.base.add(offset).cast::<AtomicU32>() }
    }

    /// The slot at this end's index.
    fn at(&self) -> *mut u8 {
        let k = (self.idx % self.slots) as usize;
        // SAFETY: `k < slots`, and `bind` made `base` valid for the header
        // and `slots` slots.
        unsafe { self.base.add(HEADER + k * self.slot) }
    }
}

/// The C functions a PD's unit calls, each on the ring of channel `ch`: one
/// ring per channel end, and a PD runs one thread. A channel id Microkit
/// does not have, or one not bound, has no ring: a send to it is lost and a
/// receive from it blocks.
#[cfg(target_os = "none")]
mod pd {
    use core::ptr::addr_of_mut;
    use core::slice::{from_raw_parts, from_raw_parts_mut};

    use super::Ring;

    /// Microkit numbers a PD's channels 0 to 63.
    const CHANNELS: usize = 64;

    /// This PD's rings, by channel id; `None` for a channel not bound.
    static mut RINGS: [Option<Ring>; CHANNELS] = [const { None }; CHANNELS];

    /// Channel `ch`'s ring, if it is bound.
    fn ring(ch: u64) -> Option<&'static mut Ring> {
        let i = usize::try_from(ch).ok()?;
        // SAFETY: a PD runs one thread, so nothing else holds `RINGS`.
        unsafe { (*addr_of_mut!(RINGS)).get_mut(i)?.as_mut() }
    }

    /// Bind channel `ch` to its region at `base`: `slots` slots of `slot`
    /// bytes after the header.
    #[no_mangle]
    pub extern "C" fn fi_bind(ch: u64, base: *mut u8, slots: u32, slot: usize) {
        let Some(entry) = usize::try_from(ch)
            .ok()
            // SAFETY: as `ring`'s.
            .and_then(|i| unsafe { (*addr_of_mut!(RINGS)).get_mut(i) })
        else {
            return;
        };
        // SAFETY: the unit passes the channel's mapping, which Microkit
        // zeroes and only these two PDs map, and the slot count and size
        // fic computed for it, at least one slot.
        *entry = Some(unsafe { Ring::bind(base, slots, slot) });
    }

    /// Send `len` bytes at `src`; false if lost.
    #[no_mangle]
    pub extern "C" fn fi_enq(ch: u64, src: *const u8, len: usize) -> bool {
        // SAFETY: the unit passes the address of a value of the payload type.
        let src = unsafe { from_raw_parts(src, len) };
        ring(ch).is_some_and(|r| r.enq(src))
    }

    /// Receive the head into `len` bytes at `dst`; false if empty.
    #[no_mangle]
    pub extern "C" fn fi_deq(ch: u64, dst: *mut u8, len: usize) -> bool {
        // SAFETY: the unit passes the address of a value of the payload type.
        let dst = unsafe { from_raw_parts_mut(dst, len) };
        ring(ch).is_some_and(|r| r.deq(dst))
    }

    /// Whether a send would be lost.
    #[no_mangle]
    pub extern "C" fn fi_is_full(ch: u64) -> bool {
        ring(ch).is_none_or(|r| r.is_full())
    }

    /// Whether a receive would block.
    #[no_mangle]
    pub extern "C" fn fi_is_empty(ch: u64) -> bool {
        ring(ch).is_none_or(|r| r.is_empty())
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
        unsafe { (Ring::bind(base, slots, slot), Ring::bind(base, slots, slot)) }
    }

    fn word(v: u64) -> [u8; 8] {
        v.to_le_bytes()
    }

    fn take(rx: &mut Ring) -> Option<u64> {
        let mut out = [0u8; 8];
        rx.deq(&mut out).then(|| u64::from_le_bytes(out))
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
