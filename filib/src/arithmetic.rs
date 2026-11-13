//! A ring's index arithmetic: Lamport's two counters kept mod `2N`
//! (TOPLAS 1983, p. 205). Safe code over `u32` alone, no pointer and no
//! atomic, so that Aeneas can translate it to Lean: `Lean4Corefi` proves the
//! translation equal to `CoreFi/Ring/Arithmetic.lean`, where these three
//! functions give the count, the next counter and the counter mod `N`.
//! `filib/aeneas.sh` checks that the translation there is this file's.
//!
//! `capacity` is `N`, `1 <= N <= MAX_CAPACITY`, so `2N` fits a `u32`. On
//! indices below `2N` nothing wraps; any other value still gives a count and
//! an index, never a trap (`ring.rs`: any header keeps every access in the
//! region).

/// The number of values in the ring: `(tail − head) mod 2N`, by a compare.
pub(crate) const fn len(capacity: u32, tail: u32, head: u32) -> u32 {
    if tail >= head {
        tail - head
    } else {
        tail.wrapping_add(2 * capacity).wrapping_sub(head)
    }
}

/// `(i + 1) mod 2N`, by a compare.
pub(crate) const fn advance(capacity: u32, i: u32) -> u32 {
    if i >= 2 * capacity - 1 {
        0
    } else {
        i + 1
    }
}

/// The index of the slot that ring index `i` names: `i mod N`.
pub(crate) const fn slot_idx(capacity: u32, i: u32) -> u32 {
    i % capacity
}

/// Kani (`cargo kani -p filib`): for every capacity a ring may have and
/// every index, nothing overflows or divides by zero, a slot is in the ring,
/// and an index below `2N` advances to one.
#[cfg(kani)]
mod proofs {
    use super::{advance, len, slot_idx};
    use crate::ring::MAX_CAPACITY;

    fn any_capacity() -> u32 {
        let capacity: u32 = kani::any();
        kani::assume(1 <= capacity && capacity <= MAX_CAPACITY);
        capacity
    }

    #[kani::proof]
    fn any_index_gives_a_slot_in_the_ring() {
        let capacity = any_capacity();
        let (tail, head): (u32, u32) = (kani::any(), kani::any());
        let _ = len(capacity, tail, head);
        assert!(slot_idx(capacity, tail) < capacity);
        let next = advance(capacity, tail);
        assert!(next == 0 || next == tail + 1);
        if tail < 2 * capacity {
            assert!(next < 2 * capacity);
        }
    }

    /// Indices in step with counters at most `N` apart hold their difference.
    #[kani::proof]
    fn len_is_the_count() {
        let capacity = any_capacity();
        let (head, count): (u32, u32) = (kani::any(), kani::any());
        kani::assume(head < 2 * capacity && count <= capacity);
        let wrap = 2 * u64::from(capacity);
        let tail = (u64::from(head) + u64::from(count)) % wrap;
        assert!(len(capacity, tail as u32, head) == count);
    }
}

#[cfg(test)]
mod tests {
    use super::{advance, len, slot_idx};
    use crate::ring::MAX_CAPACITY;

    /// The indices of counters `H <= T <= H + N` give the counters' count,
    /// successor and slot: `Arithmetic.lean`'s `len_mod`, `advance_mod`,
    /// `slotIdx_mod`.
    #[test]
    fn indices_mod_2n_track_unbounded_counters() {
        for n in 1..=6_u32 {
            for head in 0..5 * n {
                for count in 0..=n {
                    let tail = head + count;
                    let (h, t) = (head % (2 * n), tail % (2 * n));
                    assert_eq!(len(n, t, h), count, "{n}: {head}..{tail}");
                    assert_eq!(advance(n, t), (tail + 1) % (2 * n), "{n}: {tail}");
                    assert_eq!(slot_idx(n, t), tail % n, "{n}: {tail}");
                }
            }
        }
    }

    #[test]
    fn the_largest_ring_does_not_overflow() {
        let n = MAX_CAPACITY;
        let last = 2 * n - 1;
        assert_eq!(advance(n, last), 0);
        assert_eq!(advance(n, last - 1), last);
        assert_eq!(len(n, n - 1, last), n, "full across the wrap");
        assert_eq!(len(n, last, last), 0);
        assert_eq!(slot_idx(n, last), n - 1);
    }

    /// Outside `0..2N` there is still a count and a next index.
    #[test]
    fn any_index_gives_a_value_not_a_trap() {
        for i in [0, 1, 7, 8, 9, u32::MAX - 1, u32::MAX] {
            for j in [0, 1, 7, 8, 9, u32::MAX - 1, u32::MAX] {
                let _ = len(4, i, j);
            }
            assert!(advance(4, i) == 0 || advance(4, i) == i + 1);
            assert!(slot_idx(4, i) < 4);
        }
    }
}
