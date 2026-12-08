//! Each buffered channel's ring ([`rings`]), sized as filib lays it out:
//! [`HEADER`], then as many payload-sized slots as fit. A lowering, not a
//! type, so it is sized here; a region with no slot is an error.
//!
//! A ring worked by a Pancake file (`by "ring.pnk"`) has the same header,
//! and a word in every slot ([`WORD`]): its payload is a scalar, which a
//! Pancake function takes and returns as one word, and it stays in its
//! region's first page ([`PANCAKE_CAPACITY`]), which is what the file's
//! contracts are proved for.

use serde::Serialize;

use crate::base::{ChanId, IdVec, MrId};
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Ty, TyEnv};

/// filib's `ring::HEADER`.
pub const HEADER: u64 = 16;

/// filib's `ring::MAX_CAPACITY`, the same for every ring: the indices are
/// `u32` and run mod 2N, so 2N fits a `u32`. A ring holds at most what fits
/// in its region, ⌊(size − [`HEADER`]) / sizeof(T)⌋, capped at this.
pub const MAX_CAPACITY: u64 = (1 << 31) - 1;

/// An `Address` on `AArch64`.
const ADDRESS_BYTES: u64 = 8;

/// A Pancake word, the slot of a ring a Pancake file works.
pub const WORD: u64 = 8;

/// The page a Pancake ring stays in.
pub const PANCAKE_PAGE: u64 = 0x1000;

/// The most slots a Pancake ring has: the [`WORD`]s of [`PANCAKE_PAGE`]
/// after the [`HEADER`].
pub const PANCAKE_CAPACITY: u64 = (PANCAKE_PAGE - HEADER) / WORD;

/// `capacity` slots of `slot_size` bytes after the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ring {
    /// `N`, at least one.
    pub capacity: u64,
    /// The payload's bytes, at least one.
    pub slot_size: u64,
}

/// Every channel's ring, `None` if unbuffered, and a warning for each ring
/// that leaves part of its region unused because what fits is more than
/// [`MAX_CAPACITY`].
///
/// # Errors
///
/// A payload with no bytes, a region with no slot, or a declared capacity
/// of 0 or more than fits, each at its channel.
pub fn rings(tenv: &TyEnv) -> Result<(IdVec<ChanId, Option<Ring>>, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let rings = tenv
        .chans
        .iter()
        .map(|ch| {
            let (Some(buffer), Some(payload)) = (&ch.buffer, &ch.payload) else {
                return None;
            };
            let at = |m: String| (format!("channel '{}': {m}", ch.name), ch.span.clone());
            let sized = if buffer.by.is_some() {
                pancake(tenv, buffer.region, payload, ch.capacity).map(|ring| (ring, None))
            } else {
                ring(tenv, buffer.region, payload, ch.capacity)
            };
            match sized {
                Ok((ring, unused)) => {
                    if let Some(m) = unused {
                        let (m, span) = at(m);
                        warnings.push(Diagnostic::warn_at(m, span, tenv.file.clone()));
                    }
                    Some(ring)
                }
                Err(m) => {
                    let (m, span) = at(m);
                    errors.push(Diagnostic::at(m, span, tenv.file.clone()));
                    None
                }
            }
        })
        .collect();
    if errors.is_empty() {
        Ok((rings, Diagnostics(warnings)))
    } else {
        Err(Diagnostics(errors))
    }
}

/// The ring, and a warning if it takes [`MAX_CAPACITY`] slots of a region
/// that fits more.
fn ring(
    tenv: &TyEnv,
    region: MrId,
    payload: &Ty,
    declared: Option<u64>,
) -> Result<(Ring, Option<String>), String> {
    let name = named(tenv, payload);
    let slot_size = bytes(tenv, payload);
    if slot_size == 0 {
        return Err(format!(
            "payload '{name}' has no bytes: a ring's slot holds at least one"
        ));
    }
    let region = &tenv.mrs[region];
    let size = region.size.value();
    // What fits or MAX_CAPACITY, whichever is smaller: the one limit a
    // capacity meets.
    let fits = size.saturating_sub(HEADER) / slot_size;
    let fit = fits.min(MAX_CAPACITY);
    let capacity = declared.unwrap_or(fit);
    if capacity == 0 || capacity > fit {
        let r = &region.name;
        let header = format!("after the ring's {HEADER}-byte header");
        return Err(if fit == 0 {
            format!("region '{r}' ({size:#x} bytes) holds no slot of '{name}' ({slot_size} bytes) {header}")
        } else {
            format!("capacity {capacity}: region '{r}' ({size:#x} bytes) holds 1 to {fit} slots of '{name}' ({slot_size} bytes) {header}")
        });
    }
    let unused = (declared.is_none() && fits > MAX_CAPACITY).then(|| {
        format!(
            "region '{}' fits {fits} slots of '{name}', but a ring's u32 indices reach {MAX_CAPACITY}: it takes {MAX_CAPACITY}, and {:#x} bytes of the region are unused",
            region.name,
            size - HEADER - MAX_CAPACITY * slot_size
        )
    });
    Ok((
        Ring {
            capacity,
            slot_size,
        },
        unused,
    ))
}

/// A ring a Pancake file works: [`WORD`] slots, at most
/// [`PANCAKE_CAPACITY`] of them.
fn pancake(
    tenv: &TyEnv,
    region: MrId,
    payload: &Ty,
    declared: Option<u64>,
) -> Result<Ring, String> {
    let name = named(tenv, payload);
    if !matches!(payload, Ty::Prim(_) | Ty::Addr(_)) || bytes(tenv, payload) == 0 {
        return Err(format!(
            "payload '{name}': a ring worked by a Pancake file carries one word, a scalar"
        ));
    }
    let region = &tenv.mrs[region];
    let size = region.size.value();
    let fit = (size.saturating_sub(HEADER) / WORD).min(PANCAKE_CAPACITY);
    let capacity = declared.unwrap_or(fit);
    if capacity == 0 || capacity > fit {
        return Err(format!(
            "capacity {capacity}: a ring worked by a Pancake file holds 1 to {fit} slots, a word each in the first page of region '{}' ({size:#x} bytes) after the ring's {HEADER}-byte header",
            region.name
        ));
    }
    Ok(Ring {
        capacity,
        slot_size: WORD,
    })
}

/// A type as the source writes it.
pub(super) fn named(tenv: &TyEnv, ty: &Ty) -> String {
    match ty {
        Ty::Prim(p) => p.to_string(),
        Ty::Addr(_) => "Address".to_owned(),
        Ty::Struct(id) => tenv.structs[*id].name.clone(),
        Ty::Array { elem, len } => format!("{}[{}]", named(tenv, elem), len.len),
    }
}

/// A value's bytes, as the C backend lays it out.
pub fn bytes(tenv: &TyEnv, ty: &Ty) -> u64 {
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
        rings(&tenv).expect("sized").0[ChanId::new(0)].expect("buffered")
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
    fn a_declared_capacity_is_the_ring_s() {
        assert_eq!(
            ring_of(&system("0x1000", "uint64, 100")),
            Ring {
                capacity: 100,
                slot_size: 8
            }
        );
        let fis = "const N: int = 7;
             MemoryRegion ring(0x1000);
             ProtectionDomain a(10);
             ProtectionDomain b(20);
             Chan c = a --> b via ring<uint64, N>;";
        assert_eq!(ring_of(fis).capacity, 7);
        // Exactly what fits.
        assert_eq!(ring_of(&system("0x1000", "uint64, 510")).capacity, 510);
    }

    #[test]
    fn a_declared_capacity_must_fit_and_hold_one() {
        for n in [511, 0] {
            let e = rejected(&system("0x1000", &format!("uint64, {n}")));
            assert!(
                e.contains(&format!("channel 'c': capacity {n}: region 'ring' (0x1000 bytes) holds 1 to 510 slots of 'uint64' (8 bytes) after the ring's 16-byte header")),
                "{e}"
            );
        }
    }

    #[test]
    fn a_pancake_ring_holds_a_word_in_each_slot_of_one_page() {
        let by = |region: &str, payload: &str| {
            system(region, payload).replace(">;", "> by \"ring.pnk\";")
        };
        // A byte is carried as a word.
        assert_eq!(
            ring_of(&by("0x1000", "uint8, 4")),
            Ring {
                capacity: 4,
                slot_size: WORD
            }
        );
        // Undeclared: what fits in the first page, whatever the region's size.
        assert_eq!(ring_of(&by("0x200000, 0x200000", "uint8")).capacity, 510);
        assert_eq!(PANCAKE_CAPACITY, 510);
        let e = rejected(&by("0x200000, 0x200000", "uint8, 511"));
        assert!(
            e.contains("channel 'c': capacity 511: a ring worked by a Pancake file holds 1 to 510 slots, a word each in the first page of region 'ring' (0x200000 bytes) after the ring's 16-byte header"),
            "{e}"
        );
        let e = rejected(&by("0x1000", "Slot"));
        assert!(
            e.contains("channel 'c': payload 'Slot': a ring worked by a Pancake file carries one word, a scalar"),
            "{e}"
        );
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
    fn a_ring_holds_at_most_the_cap_whatever_fits() {
        let huge = "0x100000000, 0x200000";
        assert_eq!(ring_of(&system(huge, "byte")).capacity, MAX_CAPACITY);
        let tenv = built(&system(huge, "byte"), &[]).expect("builds").0.tenv;
        let warned = rings(&tenv).expect("sized").1.to_string();
        assert!(
            warned.contains("region 'ring' fits 4294967280 slots of 'uint8', but a ring's u32 indices reach 2147483647: it takes 2147483647, and 0x7ffffff1 bytes of the region are unused"),
            "{warned}"
        );
        // A declared capacity is the developer's choice: no warning.
        let declared = built(&system(huge, "byte, 100"), &[])
            .expect("builds")
            .0
            .tenv;
        assert!(rings(&declared).expect("sized").1.is_empty());
        let e = rejected(&system(huge, &format!("byte, {}", MAX_CAPACITY + 1)));
        assert!(e.contains("holds 1 to 2147483647 slots of 'uint8'"), "{e}");
    }
}
