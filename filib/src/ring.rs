//! A buffered channel's ring: `CoreFi`'s Algorithm 1 (§5.2), the bounded FIFO
//! `Chan<T> c = a --> b via mr` runs on. A send enqueues while the ring has a
//! free slot and is lost when it has none (the sender advances either way);
//! a receive takes the head and blocks while the ring is empty.
//!
//! A value goes in and comes out by copy, `T` bytes each way. What a program
//! passes by reference, a device buffer's address, is the value `T` itself,
//! so the ring never hands out an address into itself and a slot is free the
//! moment it is received.
//!
//! The region is an array of slots, each a flag then the payload. The flag
//! says whether the slot is occupied, so a full ring and an empty one are told
//! apart without wasting a slot, and no index lives in shared memory: the
//! sender owns the write index and the receiver the read index, each in its
//! own PD's [`Ring`]. The flags are the only words both sides touch, and a
//! flag is only ever set by the sender, when it is clear, and cleared by the
//! receiver, when it is set. That is why one producer and one consumer need
//! no lock. The sender publishes with a release store after writing the
//! payload, the receiver tests with an acquire load before reading it, and
//! frees with a release store after reading it, so the sender never
//! overwrites a slot still being read.
//!
//! A ring knows nothing of Microkit: it neither notifies nor waits. fic
//! notifies when a send was enqueued; a notification is one pending bit, so
//! two sends before the receiver runs wake it once, and the receiver must
//! keep receiving until [`Ring::is_empty`].
//!
//! Layout: a slot is `stride` bytes, [`HDR`] of flag and the rest payload,
//! `stride` a multiple of [`HDR`] so a payload is 8-aligned in a page-aligned
//! region. The region holds `size / stride` slots, all free when zeroed, as
//! Microkit maps it. A region too small for one slot, or a bad stride, is a
//! ring that is always full and always empty: every send is lost.
//!
//! The C a PD's unit calls, one per method, are `fi_bind`, `fi_enq`,
//! `fi_deq`, `fi_is_full` and `fi_is_empty`, each naming the channel by its
//! id.

use core::ptr::{copy_nonoverlapping, null_mut};
use core::sync::atomic::{AtomicU8, Ordering};

/// Bytes before a slot's payload: the flag, padded.
pub const HDR: usize = 8;

/// One end of a ring: the sender's or the receiver's, each with its own
/// index into the shared region.
pub struct Ring {
    base: *mut u8,
    slots: usize,
    stride: usize,
    /// The next slot: to write on the sender's end, to read on the
    /// receiver's.
    idx: usize,
}

impl Ring {
    /// A ring over no region: nothing to send to or receive from.
    #[must_use]
    pub const fn unbound() -> Self {
        Self {
            base: null_mut(),
            slots: 0,
            stride: 0,
            idx: 0,
        }
    }

    /// The ring over `size` bytes at `base`, slots of `stride` bytes.
    ///
    /// # Safety
    /// `base` is valid for reads and writes of `size` bytes for as long as
    /// the ring is used, aligned to [`HDR`], and zeroed before either end
    /// binds. One sender and one receiver bind the same region; no other
    /// code touches it.
    #[must_use]
    pub unsafe fn bind(base: *mut u8, size: usize, stride: usize) -> Self {
        let slots = if stride > HDR && stride.is_multiple_of(HDR) {
            size / stride
        } else {
            0
        };
        Self {
            base,
            slots,
            stride,
            idx: 0,
        }
    }

    /// How many values the ring holds.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.slots
    }

    /// Whether the next slot to write is occupied: a send would be lost.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.slots == 0 || self.occupied()
    }

    /// Whether the next slot to read is free: a receive would block.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.occupied()
    }

    /// Enqueue `src`, truncated to the slot's payload. `false` is a lost
    /// send, the ring full; the sender goes on as if it had sent.
    pub fn enq(&mut self, src: &[u8]) -> bool {
        if self.is_full() {
            return false;
        }
        let n = src.len().min(self.stride - HDR);
        // SAFETY: the slot is free, so its payload of `stride - HDR` bytes is
        // the sender's, and `src` is a separate slice of at least `n`.
        unsafe { copy_nonoverlapping(src.as_ptr(), self.payload(), n) };
        self.flag().store(1, Ordering::Release);
        self.advance();
        true
    }

    /// Dequeue the head into `dst`, truncated to `dst`'s length. `false` if
    /// the ring is empty.
    pub fn deq(&mut self, dst: &mut [u8]) -> bool {
        if self.is_empty() {
            return false;
        }
        let n = dst.len().min(self.stride - HDR);
        // SAFETY: the slot is occupied, so its payload of `stride - HDR`
        // bytes is the receiver's, and `dst` is a separate slice of at
        // least `n`.
        unsafe { copy_nonoverlapping(self.payload(), dst.as_mut_ptr(), n) };
        self.flag().store(0, Ordering::Release);
        self.advance();
        true
    }

    /// Whether the slot at `idx` is occupied.
    fn occupied(&self) -> bool {
        self.slots != 0 && self.flag().load(Ordering::Acquire) != 0
    }

    /// The flag of the slot at `idx`; only with `slots > 0`.
    fn flag(&self) -> &AtomicU8 {
        // SAFETY: `bind` made `base` valid for `slots * stride` bytes and
        // `idx` is below `slots`; an `AtomicU8` is a byte.
        unsafe { &*self.base.add(self.idx * self.stride).cast::<AtomicU8>() }
    }

    /// The payload of the slot at `idx`; only with `slots > 0`.
    fn payload(&self) -> *mut u8 {
        // SAFETY: within the slot, as `flag`'s.
        unsafe { self.base.add(self.idx * self.stride + HDR) }
    }

    /// The index after `idx`, wrapping; only with `slots > 0`.
    fn advance(&mut self) {
        self.idx = (self.idx + 1) % self.slots;
    }
}

/// The C functions a PD's unit calls, each on the ring of channel `ch`: one
/// ring per channel end, and a PD runs one thread. A channel id Microkit
/// does not have, or one not bound, is a ring with no slots.
#[cfg(target_os = "none")]
mod pd {
    use core::ptr::addr_of_mut;
    use core::slice::{from_raw_parts, from_raw_parts_mut};

    use super::Ring;

    /// Microkit numbers a PD's channels 0 to 63.
    const CHANNELS: usize = 64;

    /// This PD's rings, by channel id.
    static mut RINGS: [Ring; CHANNELS] = [const { Ring::unbound() }; CHANNELS];

    /// Channel `ch`'s ring, or none for an id out of range.
    fn ring(ch: u64) -> Option<&'static mut Ring> {
        let i = usize::try_from(ch).ok()?;
        // SAFETY: a PD runs one thread, so nothing else holds `RINGS`.
        unsafe { (*addr_of_mut!(RINGS)).get_mut(i) }
    }

    /// Bind channel `ch` to its region, `size` bytes at `base` in slots of
    /// `stride`.
    #[no_mangle]
    pub extern "C" fn fi_bind(ch: u64, base: *mut u8, size: usize, stride: usize) {
        if let Some(r) = ring(ch) {
            // SAFETY: the unit passes the channel's mapping, `_vaddr` and
            // `_size`, which Microkit zeroes and only these two PDs map.
            *r = unsafe { Ring::bind(base, size, stride) };
        }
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

    use std::collections::VecDeque;
    use std::vec;
    use std::vec::Vec;

    use super::{Ring, HDR};

    const STRIDE: usize = HDR + 8;

    /// A zeroed 8-aligned region of `slots` slots, as Microkit maps one.
    fn region(slots: usize) -> Vec<u64> {
        vec![0; slots * STRIDE / 8]
    }

    /// The sender's and receiver's ends over `mem`.
    fn ends(mem: &mut [u64]) -> (Ring, Ring) {
        let base = mem.as_mut_ptr().cast::<u8>();
        let size = mem.len() * 8;
        // SAFETY: `mem` outlives both ends in each test and is zeroed.
        unsafe {
            (
                Ring::bind(base, size, STRIDE),
                Ring::bind(base, size, STRIDE),
            )
        }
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
        let mut mem = region(4);
        let (tx, rx) = ends(&mut mem);
        assert_eq!(tx.capacity(), 4);
        assert!(!tx.is_full() && rx.is_empty());
    }

    #[test]
    fn a_full_ring_loses_the_send_and_keeps_its_values_in_order() {
        let mut mem = region(3);
        let (mut tx, mut rx) = ends(&mut mem);
        assert!([1, 2, 3].iter().all(|&v| tx.enq(&word(v))));
        assert!(tx.is_full());
        assert!(!tx.enq(&word(4)), "Loss");
        assert_eq!(
            [take(&mut rx), take(&mut rx), take(&mut rx), take(&mut rx)],
            [Some(1), Some(2), Some(3), None]
        );
        assert!(rx.is_empty() && !tx.is_full());
    }

    #[test]
    fn it_matches_a_bounded_fifo_across_many_wraps() {
        const N: usize = 5;
        let mut mem = region(N);
        let (mut tx, mut rx) = ends(&mut mem);
        let mut model: VecDeque<u64> = VecDeque::new();
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        for step in 0..10_000_u64 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            if seed >> 62 < 2 {
                let sent = tx.enq(&word(step));
                assert_eq!(sent, model.len() < N, "step {step}");
                if sent {
                    model.push_back(step);
                }
            } else {
                assert_eq!(take(&mut rx), model.pop_front(), "step {step}");
            }
            assert_eq!(tx.is_full(), model.len() == N, "step {step}");
            assert_eq!(rx.is_empty(), model.is_empty(), "step {step}");
        }
    }

    #[test]
    fn a_long_value_is_cut_to_the_payload_and_a_short_one_leaves_the_rest() {
        let mut mem = region(2);
        let (mut tx, mut rx) = ends(&mut mem);
        assert!(tx.enq(&[1; 12]));
        let mut out = [0u8; 12];
        assert!(rx.deq(&mut out));
        assert_eq!(out, [1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]);
    }

    #[test]
    fn a_ring_without_a_slot_is_full_empty_and_loses_everything() {
        let mut mem = region(2);
        let base = mem.as_mut_ptr().cast::<u8>();
        for (size, stride) in [(4, STRIDE), (64, HDR), (64, HDR + 4), (64, 0)] {
            // SAFETY: the region is `mem`, zeroed, and no slot is ever used.
            let mut r = unsafe { Ring::bind(base, size, stride) };
            assert_eq!(r.capacity(), 0, "{size} {stride}");
            assert!(r.is_full() && r.is_empty());
            assert!(!r.enq(&word(1)) && !r.deq(&mut [0; 8]));
        }
        let mut none = Ring::unbound();
        assert!(none.is_full() && none.is_empty() && !none.enq(&word(1)));
    }
}
