//! Each buffered channel's ring ([`rings`]), sized as filib lays it out:
//! [`HEADER`], then as many payload-sized slots as fit. A lowering, not a
//! type, so it is sized here; a region with no slot is an error.

use serde::Serialize;

use crate::base::{ChanId, IdVec, MrId};
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Ty, TyEnv};

/// filib's `ring::HEADER`.
pub const HEADER: u64 = 16;

/// filib's `ring::MAX_CAPACITY`.
pub const MAX_CAPACITY: u64 = (1 << 31) - 1;

/// An `Address` on `AArch64`.
const ADDRESS_BYTES: u64 = 8;

/// `capacity` slots of `slot_size` bytes after the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ring {
    /// `N`, at least one.
    pub capacity: u64,
    /// The payload's bytes, at least one.
    pub slot_size: u64,
}

/// Every channel's ring; `None` if unbuffered.
///
/// # Errors
///
/// A payload with no bytes, or a region with no slot or more than
/// [`MAX_CAPACITY`], each at its channel.
pub fn rings(tenv: &TyEnv) -> Result<IdVec<ChanId, Option<Ring>>, Diagnostics> {
    let mut errors = Vec::new();
    let rings = tenv
        .chans
        .iter()
        .map(|ch| {
            let (Some(buffer), Some(payload)) = (&ch.buffer, &ch.payload) else {
                return None;
            };
            ring(tenv, buffer.region, payload)
                .map_err(|m| {
                    errors.push(Diagnostic::at(
                        format!("channel '{}': {m}", ch.name),
                        ch.span.clone(),
                        tenv.file.clone(),
                    ));
                })
                .ok()
        })
        .collect();
    if errors.is_empty() {
        Ok(rings)
    } else {
        Err(Diagnostics(errors))
    }
}

fn ring(tenv: &TyEnv, region: MrId, payload: &Ty) -> Result<Ring, String> {
    let name = named(tenv, payload);
    let slot_size = bytes(tenv, payload);
    if slot_size == 0 {
        return Err(format!(
            "payload '{name}' has no bytes: a ring's slot holds at least one"
        ));
    }
    let region = &tenv.mrs[region];
    let size = region.size.value();
    let capacity = size.saturating_sub(HEADER) / slot_size;
    if capacity == 0 {
        return Err(format!(
            "region '{}' ({size:#x} bytes) holds no slot of '{name}' ({slot_size} bytes) after the ring's {HEADER}-byte header",
            region.name
        ));
    }
    if capacity > MAX_CAPACITY {
        return Err(format!(
            "region '{}' holds {capacity} slots of '{name}', more than a ring's {MAX_CAPACITY}",
            region.name
        ));
    }
    Ok(Ring {
        capacity,
        slot_size,
    })
}

fn named(tenv: &TyEnv, ty: &Ty) -> String {
    match ty {
        Ty::Prim(p) => p.to_string(),
        Ty::Addr(_) => "Address".to_owned(),
        Ty::Struct(id) => tenv.structs[*id].name.clone(),
        Ty::Array { elem, len } => format!("{}[{}]", named(tenv, elem), len.len),
    }
}

/// A value's bytes, as the C backend lays it out.
fn bytes(tenv: &TyEnv, ty: &Ty) -> u64 {
    match ty {
        Ty::Prim(p) => p.size_bytes().map_or(0, |n| n as u64),
        Ty::Addr(_) => ADDRESS_BYTES,
        Ty::Struct(id) => tenv.structs[*id].size,
        Ty::Array { elem, len } => len.len * bytes(tenv, elem),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Idx;
    use crate::tast::env::built;

    fn ring_of(fis: &str) -> Ring {
        let tenv = built(fis, &[]).expect("builds").0.tenv;
        rings(&tenv).expect("sized")[ChanId::new(0)].expect("buffered")
    }

    fn rejected(fis: &str) -> String {
        let tenv = built(fis, &[]).expect("builds").0.tenv;
        rings(&tenv).expect_err("rejected").to_string()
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

    #[test]
    fn a_ring_holds_every_slot_that_fits_after_the_header() {
        assert_eq!(
            ring_of(&system("0x200000, 0x200000", "Slot")),
            Ring {
                capacity: (0x20_0000 - 16) / 12,
                slot_size: 12
            }
        );
        assert_eq!(
            ring_of(&system("0x1000", "uint64")),
            Ring {
                capacity: 510,
                slot_size: 8
            }
        );
    }

    #[test]
    fn int_and_address_are_sized_as_typed() {
        for payload in ["int", "Address"] {
            assert_eq!(
                ring_of(&system("0x1000", payload)),
                Ring {
                    capacity: 510,
                    slot_size: 8
                },
                "{payload}"
            );
        }
    }

    #[test]
    fn a_payload_without_bytes_has_no_ring() {
        let e = rejected(&system("0x1000", "Empty"));
        assert!(
            e.contains("channel 'c': payload 'Empty' has no bytes"),
            "{e}"
        );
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
            e.contains("channel 'c': region 'ring' (0x1000 bytes) holds no slot of 'Big' (4096 bytes) after the ring's 16-byte header"),
            "{e}"
        );
    }

    #[test]
    fn a_ring_of_more_than_the_cap_is_reported() {
        let e = rejected(&system("0x100000000, 0x200000", "byte"));
        assert!(
            e.contains("channel 'c': region 'ring' holds 4294967280 slots of 'uint8', more than a ring's 2147483647"),
            "{e}"
        );
    }
}
