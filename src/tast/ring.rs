//! A buffered channel's ring in its region, as filib lays it out
//! (`filib/src/ring.rs`): a [`HEADER`] of the two published indices, then
//! as many slots of the payload's size as fit, at most [`MAX_CAPACITY`]. The
//! ring is sized here, where the payload's size is known, so a channel
//! whose region holds no slot is an error at the channel, and the C
//! backend emits each end's ring from these numbers, at least one slot.

use serde::Serialize;

use crate::base::{Buffer, IdVec, StructId, TypeRef};
use crate::rast::Env;

use super::env::Struct;
use super::ty::{size_of, Values};

/// filib's `ring::HEADER`: the bytes before the first slot.
pub const HEADER: u64 = 8;

/// filib's `ring::MAX_CAPACITY`: the indices, `0..2N`, fit a `u32`.
pub const MAX_CAPACITY: u64 = (1 << 31) - 1;

/// A buffered channel's ring: `capacity` slots of `slot` bytes after the
/// header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ring {
    /// `N`, how many values it holds: at least one.
    pub capacity: u64,
    /// A slot's bytes, the payload's size, at least one.
    pub slot: u64,
}

/// The ring of `buffer` in its region. An error is the payload with no
/// fixed size or no bytes, or the region too small for one slot or large
/// enough for more than [`MAX_CAPACITY`].
pub(super) fn ring(
    buffer: &Buffer,
    env: &Env,
    values: &Values,
    structs: &IdVec<StructId, Struct>,
) -> Result<Ring, String> {
    let slot = size_of(&buffer.payload, values, env, &|id| Ok(structs[id].size))?;
    let payload = match &buffer.payload {
        TypeRef::Prim(p) => p.to_string(),
        TypeRef::Struct(id) => env.structs[*id].name.clone(),
        TypeRef::Array { .. } => "the payload".to_owned(),
    };
    if slot == 0 {
        return Err(format!(
            "payload '{payload}' has no bytes: a ring's slot holds at least one"
        ));
    }
    let region = &env.mrs[buffer.region];
    let size = region.size.value();
    let capacity = size.saturating_sub(HEADER) / slot;
    if capacity == 0 {
        return Err(format!(
            "region '{}' ({size:#x} bytes) holds no slot of '{payload}' ({slot} bytes) after the ring's {HEADER}-byte header",
            region.name
        ));
    }
    if capacity > MAX_CAPACITY {
        return Err(format!(
            "region '{}' holds {capacity} slots of '{payload}', more than a ring's {MAX_CAPACITY}",
            region.name
        ));
    }
    Ok(Ring { capacity, slot })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{ChanId, Idx};
    use crate::tast::env::built;

    /// The ring of the system's first channel.
    fn ring_of(fis: &str) -> Ring {
        built(fis, &[]).expect("builds").0.tenv.chans[ChanId::new(0)]
            .ring
            .expect("buffered")
    }

    fn rejected(fis: &str) -> String {
        built(fis, &[]).expect_err("rejected").to_string()
    }

    fn system(region: &str, payload: &str) -> String {
        format!(
            "struct Slot {{ flags: uint16; seq: uint16; length: uint16; kind: uint16; offset: uint32; }}
             struct Empty {{ }}
             MemoryRegion ring({region});
             ProtectionDomain a(10);
             ProtectionDomain b(20);
             Chan c = a --> b via ring<{payload}>;"
        )
    }

    #[test]
    fn the_header_and_the_cap_are_filibs() {
        assert_eq!(HEADER, filib::ring::HEADER as u64);
        assert_eq!(MAX_CAPACITY, u64::from(filib::ring::MAX_CAPACITY));
    }

    /// datadiode's `Slot` in its 2 MiB region: every byte after the header
    /// that a whole slot fits in, however many that is.
    #[test]
    fn a_ring_holds_every_slot_that_fits_after_the_header() {
        assert_eq!(
            ring_of(&system("0x200000, 0x200000", "Slot")),
            Ring {
                capacity: (0x20_0000 - 8) / 12,
                slot: 12
            }
        );
        assert_eq!(
            ring_of(&system("0x1000", "uint64")),
            Ring {
                capacity: 511,
                slot: 8
            }
        );
    }

    #[test]
    fn a_payload_without_bytes_or_a_fixed_size_has_no_ring() {
        let e = rejected(&system("0x1000", "Empty"));
        assert!(
            e.contains("channel 'c': payload 'Empty' has no bytes"),
            "{e}"
        );
        let e = rejected(&system("0x1000", "int"));
        assert!(e.contains("channel 'c': 'int' has no fixed size"), "{e}");
    }

    #[test]
    fn a_region_too_small_for_one_slot_is_reported_at_the_channel() {
        let fis = "struct Big { bytes: uint8[4096]; }
             MemoryRegion ring(0x1000);
             ProtectionDomain a(10);
             ProtectionDomain b(20);
             Chan c = a --> b via ring<Big>;";
        let e = rejected(fis);
        assert!(
            e.contains("channel 'c': region 'ring' (0x1000 bytes) holds no slot of 'Big' (4096 bytes) after the ring's 8-byte header"),
            "{e}"
        );
    }

    #[test]
    fn a_ring_of_more_than_the_cap_is_reported() {
        let e = rejected(&system("0x100000000, 0x200000", "byte"));
        assert!(
            e.contains("channel 'c': region 'ring' holds 4294967288 slots of 'byte', more than a ring's 2147483647"),
            "{e}"
        );
    }
}
