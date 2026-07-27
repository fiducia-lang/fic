//! The [`Channel`] trait and a raw-memory ring-buffer implementation of it.

use core::ptr;

/// A message-passing endpoint. Implementors override only the methods
/// matching their role — the rest keep their default, panicking bodies.
/// A sender overrides `send`/`is_full`; a receiver overrides
/// `receive`/`has_msg`. Both roles are still `Channel` for callers that
/// want to treat them uniformly.
pub trait Channel {
    fn send(&mut self, _payload: &[u8]) {
        panic!("send() not supported on this channel");
    }

    fn receive(&mut self) -> &[u8] {
        panic!("receive() not supported on this channel");
    }

    fn is_full(&self) -> bool {
        panic!("is_full() not supported on this channel");
    }

    fn has_msg(&self) -> bool {
        panic!("has_msg() not supported on this channel");
    }
}

/// One ring slot: an occupancy flag plus a length-prefixed payload —
/// mirrors `demo/datadiode`'s C `struct Slot` header.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Slot<const N: usize> {
    occupied: bool,
    len: usize,
    data: [u8; N],
}

impl<const N: usize> Default for Slot<N> {
    fn default() -> Self {
        Slot {
            occupied: false,
            len: 0,
            data: [0; N],
        }
    }
}

fn advance(index: usize, slots: usize) -> usize {
    (index + 1) % slots
}

/// The write end of a ring-buffered channel. `base` points at a region
/// shared with the matching [`RingReceiver`] — a raw pointer, not a safe
/// borrow, because the real use case is two separate protection domains
/// (separate address spaces) sharing one physical region; Rust's
/// aliasing rules don't apply across that boundary. Every access goes
/// through `read_volatile`/`write_volatile` for the same reason the C
/// driver marks its ring accesses `volatile`.
pub struct RingSender<const N: usize, const SLOTS: usize> {
    base: *mut Slot<N>,
    write_index: usize,
}

impl<const N: usize, const SLOTS: usize> RingSender<N, SLOTS> {
    /// # Safety
    /// `base` must point at the first of `SLOTS` valid, properly aligned
    /// `Slot<N>` values, live for as long as this `RingSender` is used,
    /// and only otherwise accessed through a matching `RingReceiver`'s
    /// own volatile operations.
    pub unsafe fn new(base: *mut Slot<N>) -> Self {
        RingSender {
            base,
            write_index: 0,
        }
    }
}

impl<const N: usize, const SLOTS: usize> Channel for RingSender<N, SLOTS> {
    fn send(&mut self, payload: &[u8]) {
        assert!(payload.len() <= N, "payload longer than slot capacity");
        unsafe {
            let slot = self.base.add(self.write_index);
            let data = ptr::addr_of_mut!((*slot).data).cast::<u8>();
            for (i, byte) in payload.iter().enumerate() {
                ptr::write_volatile(data.add(i), *byte);
            }
            ptr::write_volatile(ptr::addr_of_mut!((*slot).len), payload.len());
            ptr::write_volatile(ptr::addr_of_mut!((*slot).occupied), true);
        }
        self.write_index = advance(self.write_index, SLOTS);
    }

    fn is_full(&self) -> bool {
        unsafe { ptr::read_volatile(ptr::addr_of!((*self.base.add(self.write_index)).occupied)) }
    }
}

/// The read end of a ring-buffered channel — see [`RingSender`] for why
/// this holds a raw pointer instead of a safe borrow.
pub struct RingReceiver<const N: usize, const SLOTS: usize> {
    base: *mut Slot<N>,
    read_index: usize,
}

impl<const N: usize, const SLOTS: usize> RingReceiver<N, SLOTS> {
    /// # Safety
    /// Same contract as [`RingSender::new`].
    pub unsafe fn new(base: *mut Slot<N>) -> Self {
        RingReceiver {
            base,
            read_index: 0,
        }
    }
}

impl<const N: usize, const SLOTS: usize> Channel for RingReceiver<N, SLOTS> {
    fn receive(&mut self) -> &[u8] {
        unsafe {
            let slot = self.base.add(self.read_index);
            let len = ptr::read_volatile(ptr::addr_of!((*slot).len));
            let data = ptr::addr_of!((*slot).data).cast::<u8>();
            ptr::write_volatile(ptr::addr_of_mut!((*slot).occupied), false);
            self.read_index = advance(self.read_index, SLOTS);
            core::slice::from_raw_parts(data, len)
        }
    }

    fn has_msg(&self) -> bool {
        unsafe { ptr::read_volatile(ptr::addr_of!((*self.base.add(self.read_index)).occupied)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLOTS: usize = 4;
    const CAP: usize = 8;

    fn new_ring() -> (
        Box<[Slot<CAP>; SLOTS]>,
        RingSender<CAP, SLOTS>,
        RingReceiver<CAP, SLOTS>,
    ) {
        let mut ring = Box::new([Slot::default(); SLOTS]);
        let base = ring.as_mut_ptr();
        // Safety: `ring` outlives both endpoints in every test below, and
        // no other reference to it exists.
        let tx = unsafe { RingSender::new(base) };
        let rx = unsafe { RingReceiver::new(base) };
        (ring, tx, rx)
    }

    #[test]
    fn send_then_receive_round_trips() {
        let (_ring, mut tx, mut rx) = new_ring();
        tx.send(b"hi");
        assert_eq!(rx.receive(), b"hi");
    }

    #[test]
    fn receiver_reports_empty_until_sent() {
        let (_ring, mut tx, rx) = new_ring();
        assert!(!rx.has_msg());
        tx.send(b"x");
        assert!(rx.has_msg());
    }

    #[test]
    fn sender_reports_full_at_wraparound() {
        let (_ring, mut tx, mut rx) = new_ring();
        for _ in 0..SLOTS {
            assert!(!tx.is_full());
            tx.send(b"x");
        }
        // Every slot now holds an unconsumed message: the next send would
        // wrap onto slot 0, still occupied.
        assert!(tx.is_full());

        rx.receive();
        assert!(!tx.is_full());
    }

    #[test]
    fn multiple_messages_preserve_order() {
        let (_ring, mut tx, mut rx) = new_ring();
        tx.send(b"a");
        tx.send(b"bb");
        assert_eq!(rx.receive(), b"a");
        assert_eq!(rx.receive(), b"bb");
    }

    /// A type that only ever sends — `receive`/`has_msg` keep the
    /// trait's default (panicking) bodies.
    struct SendOnly;
    impl Channel for SendOnly {
        fn send(&mut self, _payload: &[u8]) {}
    }

    #[test]
    #[should_panic(expected = "receive() not supported")]
    fn default_receive_panics_on_send_only_role() {
        SendOnly.receive();
    }

    #[test]
    #[should_panic(expected = "has_msg() not supported")]
    fn default_has_msg_panics_on_send_only_role() {
        SendOnly.has_msg();
    }
}
