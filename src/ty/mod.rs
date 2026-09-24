//! Semantic types for the vanilla type system (POPL type-system paper,
//! §Vanilla Type System).
//!
//! This module hosts type *data structures* only — the analogue of
//! `rustc_middle::ty` (whose `context.rs` is the precedent for
//! `context::TypingContext`). The passes that build and consult them
//! live under `pass/`, mirroring the data/logic split every major
//! compiler uses (rustc `ty` vs `rustc_hir_typeck`, Clang `AST/` vs
//! `Sema/`).
//!
//! Two kinds of types, as in the paper:
//! - [`Ty`] — *value types* τ, classifying what expressions evaluate to.
//! - [`SysTy`] — *system types* σ, classifying static configuration
//!   entities (memory regions, mappings, channels, PDs, IRQs).
//!
//! Surface types (`ast::Type`) are what the parser produces; a [`Ty`] is
//! the checked, semantic form — the same syntax/semantics split as
//! rustc's `ast::Ty` vs `ty::Ty`. The two diverge exactly where the
//! paper refines: [`Ty::AddrIn`] (address provenance `Addr(m)`) has no
//! surface spelling, and function types ([`FnTy`]) are second-class —
//! they inhabit Φ only, never Γ, and cannot appear in struct fields,
//! variable declarations, or channel payloads.

pub mod context;

use std::collections::HashMap;

use crate::ast::{ArraySize, ForeignType, PrimitiveType, Type};
use crate::eval::fold::ConstValue;

/// A value type τ.
///
/// `τ ::= Int | Byte | Bool | Addr | Addr(m) | Struct{f̄:τ̄} | τ̄ → τ`
/// in the paper; here scalars keep their surface widths (the paper's
/// `Int`/`Byte`/`Bool`/`Addr` collapse), structs are nominal (fields
/// live on the data-layer `StructDecl`), and function types live apart
/// in [`FnTy`] because they are second-class. `Array` types classify
/// declared program variables (`byte buf[16]`); they are never
/// admissible as channel payloads (τ ∈ S ∪ P).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    /// A fixed-width scalar, reusing the surface enum.
    /// `Prim(Address)` is the *unrefined* `Addr`.
    Prim(PrimitiveType),
    /// `Addr(m)` — an address statically known to point into the memory
    /// region named `m` (paper: "Address provenance"). Introduced at
    /// `μ.vaddr` (T-MapField), preserved by pointer arithmetic (T-BinOp
    /// `aop`), forgotten by subtyping into `Prim(Address)` (T-Sub). No
    /// surface spelling. Keyed by the region's name, like every other
    /// reference in the symbol table.
    AddrIn(String),
    /// A nominal data-layer struct (the set 𝒮 collected by
    /// `pass::data::check_data`).
    Struct(String),
    /// A fixed-length array of a scalar or struct element.
    Array {
        /// Element type.
        elem: Box<Ty>,
        /// Length, with `const` references already folded.
        len: u64,
    },
}

/// The type of a foreign function: `τ̄ → τ`.
///
/// Second-class by design (paper: function types "inhabit Φ, never Γ"):
/// no function pointers, no higher-order functions, not storable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnTy {
    /// Argument types, in order.
    pub params: Vec<Ty>,
    /// Result type; `None` for a procedure called only for effect.
    pub ret: Option<Ty>,
    /// Trailing `...` (C only): extra arguments are untyped.
    pub variadic: bool,
}

/// A system type σ: `σ ::= Mem | Map τ | Chan τ | PD | IRQ`.
///
/// `Mem` and `PD` carry no payload here because their typing rules are
/// axioms discharged by construction: every region name in the symbol
/// table's `mrs` namespace *is* a declared region (T-Mem) and every PD
/// name in `pds` a declared PD with a parser-checked priority
/// (T-PDDecl) — the namespaces are the Σ entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SysTy {
    /// An untyped memory region (a raw byte array).
    Mem,
    /// A mapping interpreting its region's slots as `τ` values.
    Map(Ty),
    /// A channel whose messages carry `τ` values.
    Chan(Ty),
    /// A protection domain.
    Pd,
    /// A hardware interrupt registered for a PD.
    Irq,
}

impl Ty {
    /// Resolve a surface type to its semantic form.
    ///
    /// `consts` is `DataEnv::const_values`, needed to fold a named
    /// array length (`byte[PACKET_SIZE]`). Struct names are taken as
    /// given — existence in 𝒮 is `check_data`'s job, already run.
    ///
    /// # Errors
    ///
    /// A human-readable message when a named array length is undeclared,
    /// non-integer, or negative — the caller attaches the span.
    pub fn from_surface(t: &Type, consts: &HashMap<String, ConstValue>) -> Result<Ty, String> {
        match t {
            Type::Primitive(p) => Ok(Ty::Prim(*p)),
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

    /// Lower a foreign (C/Rust/Pancake) surface type to a fic type — the
    /// Φ projection at the FFI boundary, for the `AArch64` LP64 target fic
    /// compiles for: C `int` is 32 bits, `long` 64, pointers 64.
    ///
    /// Spellings fic can represent: fixed-width integers, C's plain
    /// integer keywords, `bool`, `char`, `size_t`, `uintptr_t`/`intptr_t`
    /// (→ `Address`), Rust's `u*`/`i*`/`usize`/`isize`; any pointer →
    /// `Address`; a struct by name → [`Ty::Struct`]; a Pancake word →
    /// `UInt64`. `Void` is not a value type — callers handle it as the
    /// absence of a return type before calling this.
    ///
    /// # Errors
    ///
    /// A message naming the spelling fic cannot represent (`float`, an
    /// unknown typedef, `enum X`, `void` in value position).
    pub fn from_foreign(t: &ForeignType) -> Result<Ty, String> {
        use PrimitiveType as P;
        let prim = |p: P| Ok(Ty::Prim(p));
        match t {
            ForeignType::Void => Err("void is not a value type".to_owned()),
            ForeignType::Pointer(_) => prim(P::Address),
            ForeignType::Word => prim(P::UInt64),
            ForeignType::Struct(name) => Ok(Ty::Struct(name.clone())),
            ForeignType::Scalar(spelling) => match spelling.as_str() {
                "uint8_t" | "unsigned char" | "u8" => prim(P::UInt8),
                "uint16_t" | "unsigned short" | "unsigned short int" | "u16" => prim(P::UInt16),
                "uint32_t" | "unsigned" | "unsigned int" | "u32" => prim(P::UInt32),
                "uint64_t"
                | "unsigned long"
                | "unsigned long int"
                | "unsigned long long"
                | "unsigned long long int"
                | "size_t"
                | "u64"
                | "usize" => prim(P::UInt64),
                "int8_t" | "signed char" | "char" | "i8" => prim(P::Int8),
                "int16_t" | "short" | "short int" | "signed short" | "i16" => prim(P::Int16),
                "int32_t" | "int" | "signed" | "signed int" | "i32" => prim(P::Int32),
                "int64_t" | "long" | "long int" | "long long" | "long long int" | "i64"
                | "isize" => prim(P::Int64),
                "bool" | "_Bool" => prim(P::Bool),
                "uintptr_t" | "intptr_t" => prim(P::Address),
                other => Err(format!("foreign type '{other}' has no fic representation")),
            },
        }
    }

    /// The subtyping relation `τ' <: τ` (T-Sub): reflexivity plus the
    /// provenance-forgetting axiom `Addr(m) <: Addr` for every `m`.
    #[must_use]
    pub fn is_subtype(&self, other: &Ty) -> bool {
        self == other
            || matches!(
                (self, other),
                (Ty::AddrIn(_), Ty::Prim(PrimitiveType::Address))
            )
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
    fn from_foreign_lowers_c_rust_and_pancake_spellings() {
        let scalar = |s: &str| ForeignType::Scalar(s.to_owned());
        for (spelling, expected) in [
            ("uint8_t", PrimitiveType::UInt8),
            ("unsigned char", PrimitiveType::UInt8),
            ("uint16_t", PrimitiveType::UInt16),
            ("unsigned", PrimitiveType::UInt32),
            ("unsigned int", PrimitiveType::UInt32),
            ("u32", PrimitiveType::UInt32),
            ("size_t", PrimitiveType::UInt64),
            ("unsigned long long", PrimitiveType::UInt64),
            ("int", PrimitiveType::Int32),
            ("char", PrimitiveType::Int8),
            ("long", PrimitiveType::Int64),
            ("isize", PrimitiveType::Int64),
            ("bool", PrimitiveType::Bool),
            ("uintptr_t", PrimitiveType::Address),
        ] {
            assert_eq!(
                Ty::from_foreign(&scalar(spelling)),
                Ok(Ty::Prim(expected)),
                "{spelling}"
            );
        }
        assert_eq!(
            Ty::from_foreign(&ForeignType::Pointer(Box::new(scalar("uint8_t")))),
            Ok(Ty::Prim(PrimitiveType::Address))
        );
        assert_eq!(
            Ty::from_foreign(&ForeignType::Struct("Slot".to_owned())),
            Ok(Ty::Struct("Slot".to_owned()))
        );
        assert_eq!(
            Ty::from_foreign(&ForeignType::Word),
            Ok(Ty::Prim(PrimitiveType::UInt64))
        );
        for bad in [
            scalar("float"),
            scalar("enum Kind"),
            scalar("cb_t"),
            ForeignType::Void,
        ] {
            assert!(Ty::from_foreign(&bad).is_err(), "{bad}");
        }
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
