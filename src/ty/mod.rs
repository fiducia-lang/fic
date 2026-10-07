//! Semantic types — data only; the passes that build and read them live
//! under `pass/`.
//!
//! [`Ty`] is the value type τ of the vanilla type system: what an
//! expression evaluates to. A surface `ast::Type` is what the parser
//! produced; a `Ty` is its checked form, and the two differ only where
//! the type system refines: the aliases `int`/`uint` are sized to
//! `int64`/`uint64`, [`Ty::AddrIn`] (`Addr(m)`, address provenance)
//! has no surface spelling, and function types ([`FnTy`]) are second-class
//! — they inhabit Φ only, never Γ, struct fields or channel payloads.
//!
//! The system types σ (`Mem | Map τ | Chan τ | PD | IRQ`) need no enum:
//! Σ ([`context::SystemTypes`]) stores each channel's and mapping's τ
//! directly, and every name in the table's region/PD namespaces is a
//! declared region/PD by construction.
//!
//! [`context`] holds the declaration-level environments; [`foreign`]
//! lowers foreign-language spellings, one implementation per language.

pub mod context;
pub mod foreign;

use std::collections::HashMap;
use std::fmt::{self, Display, Formatter};

use crate::ast::{ArraySize, PrimitiveType, Type};
use crate::eval::fold::ConstValue;

/// A value type τ. Scalars are sized — the surface aliases `int` and
/// `uint` lower to `int64` and `uint64` — structs are nominal (fields live
/// on the `StructDecl`), function types live apart in [`FnTy`]. `Array`
/// classifies declared variables (`byte buf[16]`), never a channel payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    /// A fixed-width scalar; `Prim(Address)` is the unrefined `Addr`.
    Prim(PrimitiveType),
    /// `Addr(m)`: an address known to point into memory region `m`.
    /// Introduced at `μ.vaddr`, preserved by pointer arithmetic, forgotten
    /// by subtyping into `Prim(Address)`. Keyed by the region's name.
    AddrIn(String),
    /// A declared struct, by name.
    Struct(String),
    /// A fixed-length array of a scalar or struct element.
    Array {
        /// Element type.
        elem: Box<Ty>,
        /// Length, with `const` references already folded.
        len: u64,
    },
}

/// The type of a foreign function, `τ̄ → τ`. Second-class: it lives in Φ
/// only — no function pointers, nothing storable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnTy {
    /// Argument types, in order.
    pub params: Vec<Ty>,
    /// Result type; `None` for a procedure called only for effect.
    pub ret: Option<Ty>,
    /// Trailing `...` (C only): extra arguments are untyped.
    pub variadic: bool,
}

impl Ty {
    /// Lower a surface type. `consts` (`ConstEnv::const_values`) folds a
    /// named array length; struct names are taken as given (`resolve`
    /// checked they exist).
    ///
    /// # Errors
    ///
    /// A named array length that is undeclared, non-integer or negative —
    /// the caller attaches the span.
    pub fn from_surface(t: &Type, consts: &HashMap<String, ConstValue>) -> Result<Ty, String> {
        match t {
            Type::Primitive(p) => Ok(Ty::Prim(sized(*p))),
            Type::Struct(name) => Ok(Ty::Struct(name.clone())),
            Type::Array { elem, size } => {
                let len = match size {
                    ArraySize::Lit(n) => *n,
                    ArraySize::Named(c) => match consts.get(c) {
                        Some(ConstValue::Int(v)) if *v >= 0 => {
                            u64::try_from(*v).expect("non-negative i64 fits u64")
                        }
                        Some(ConstValue::Int(_)) => {
                            return Err(format!("array length const `{c}` is negative"));
                        }
                        Some(ConstValue::Bool(_)) => {
                            return Err(format!("array length const `{c}` is not an integer"));
                        }
                        None => {
                            return Err(format!("array length const `{c}` is not declared"));
                        }
                    },
                };
                Ok(Ty::Array {
                    elem: Box::new(Ty::from_surface(elem, consts)?),
                    len,
                })
            }
        }
    }

    /// `self <: other`: reflexive, plus `Addr(m) <: Addr` for every `m`.
    #[must_use]
    pub fn is_subtype(&self, other: &Ty) -> bool {
        self == other
            || matches!(
                (self, other),
                (Ty::AddrIn(_), Ty::Prim(PrimitiveType::Address))
            )
    }
}

/// The sized type a surface spelling denotes: `int` is `int64` and `uint`
/// is `uint64` on every target (as `emit/c.rs` already prints them); every
/// other primitive is its own width.
fn sized(p: PrimitiveType) -> PrimitiveType {
    match p {
        PrimitiveType::Int => PrimitiveType::Int64,
        PrimitiveType::UInt => PrimitiveType::UInt64,
        p => p,
    }
}

impl Display for Ty {
    /// The type as a diagnostic names it: `int64`, `Addr(ring)`, `Slot`,
    /// `byte[16]`.
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Prim(p) => write!(f, "{p}"),
            Ty::AddrIn(region) => write!(f, "Addr({region})"),
            Ty::Struct(name) => f.write_str(name),
            Ty::Array { elem, len } => write!(f, "{elem}[{len}]"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_consts() -> HashMap<String, ConstValue> {
        HashMap::new()
    }

    #[test]
    fn addr_refinement_is_subtype_of_addr() {
        let refined = Ty::AddrIn("ring".to_owned());
        assert!(refined.is_subtype(&Ty::Prim(PrimitiveType::Address)));
        // Not the other way round, and not into a different scalar.
        assert!(!Ty::Prim(PrimitiveType::Address).is_subtype(&refined));
        assert!(!refined.is_subtype(&Ty::Prim(PrimitiveType::Int)));
        // Reflexive on every form.
        assert!(refined.is_subtype(&refined));
    }

    #[test]
    fn from_surface_sizes_the_int_aliases() {
        let consts = no_consts();
        for (surface, sized) in [
            (PrimitiveType::Int, PrimitiveType::Int64),
            (PrimitiveType::UInt, PrimitiveType::UInt64),
            (PrimitiveType::Int32, PrimitiveType::Int32),
            (PrimitiveType::Byte, PrimitiveType::Byte),
            (PrimitiveType::Address, PrimitiveType::Address),
        ] {
            assert_eq!(
                Ty::from_surface(&Type::Primitive(surface), &consts),
                Ok(Ty::Prim(sized))
            );
        }
        // An array of the alias is sized through its element.
        let surface = Type::Array {
            elem: Box::new(Type::Primitive(PrimitiveType::Int)),
            size: ArraySize::Lit(4),
        };
        assert_eq!(
            Ty::from_surface(&surface, &consts),
            Ok(Ty::Array {
                elem: Box::new(Ty::Prim(PrimitiveType::Int64)),
                len: 4,
            })
        );
    }

    #[test]
    fn display_names_every_form() {
        let cases = [
            (Ty::Prim(PrimitiveType::Int64), "int64"),
            (Ty::Prim(PrimitiveType::Address), "Address"),
            (Ty::AddrIn("ring".to_owned()), "Addr(ring)"),
            (Ty::Struct("Slot".to_owned()), "Slot"),
            (
                Ty::Array {
                    elem: Box::new(Ty::Prim(PrimitiveType::Byte)),
                    len: 16,
                },
                "byte[16]",
            ),
        ];
        for (ty, text) in cases {
            assert_eq!(ty.to_string(), text);
        }
    }

    #[test]
    fn from_surface_folds_named_array_lengths() {
        let mut consts = no_consts();
        consts.insert("CAP".to_owned(), ConstValue::Int(8));
        let surface = Type::Array {
            elem: Box::new(Type::Primitive(PrimitiveType::Byte)),
            size: ArraySize::Named("CAP".to_owned()),
        };
        assert_eq!(
            Ty::from_surface(&surface, &consts),
            Ok(Ty::Array {
                elem: Box::new(Ty::Prim(PrimitiveType::Byte)),
                len: 8,
            })
        );
    }

    #[test]
    fn from_surface_rejects_bad_array_lengths() {
        let mut consts = no_consts();
        consts.insert("FLAG".to_owned(), ConstValue::Bool(true));
        consts.insert("NEG".to_owned(), ConstValue::Int(-1));
        for (name, needle) in [
            ("FLAG", "not an integer"),
            ("NEG", "negative"),
            ("MISSING", "not declared"),
        ] {
            let surface = Type::Array {
                elem: Box::new(Type::Primitive(PrimitiveType::Byte)),
                size: ArraySize::Named(name.to_owned()),
            };
            let err = Ty::from_surface(&surface, &consts).unwrap_err();
            assert!(err.contains(needle), "{name}: got `{err}`");
        }
    }
}
