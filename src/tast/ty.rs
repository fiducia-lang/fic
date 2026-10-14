//! The value type every `tast` node carries, by id.
//!
//! `int` and `uint` are sized here (`int64`, `uint64`), `byte` is `uint8`
//! (as C spells it, `uint8_t`); `Address` is
//! `Addr(None)`, and an address known to point into a region, `m.vaddr`,
//! is `Addr(Some(m))`, a subtype of `Addr(None)`. An array length is
//! folded and keeps the const it was written as, which the C backend
//! spells. A foreign signature lowers through `ty::foreign::lowering`, its
//! struct names resolved in the importing program's scope; one fic cannot
//! represent is an `Err` in Φ saying why.

use serde::Serialize;

use crate::ast::PrimitiveType;
use crate::eval::fold::ConstValue;
use crate::foreign::{ForeignFn, ForeignLang, ForeignType};
use crate::rast::{self, ConstId, IdVec, MrId, Rast, StructRef, TypeRef};
use crate::ty::width::{width, Width};
use crate::ty::{self, foreign::lowering};

use super::{Program, Tast};

/// A value type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Ty {
    /// A sized scalar: never `int`, `uint`, `byte` or `Address`.
    Prim(PrimitiveType),
    /// An address; `Some(m)` when known to point into region `m`.
    Addr(Option<MrId>),
    /// A struct.
    Struct(StructRef),
    /// `T[N]`.
    Array {
        /// Element type.
        elem: Box<Ty>,
        /// Element count.
        len: ArrayLen,
    },
}

/// A folded array length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ArrayLen {
    /// The count.
    pub len: u64,
    /// The const it was written as, if any.
    pub written: Option<ConstId>,
}

/// A foreign function's signature, `τ̄ → τ`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FnSig {
    /// Parameter types, in order.
    pub params: Vec<Ty>,
    /// Result type; `None` for a procedure.
    pub ret: Option<Ty>,
    /// Trailing `...` (C only): extra arguments are untyped.
    pub variadic: bool,
}

/// The names a type's ids denote, for diagnostics.
#[derive(Clone, Copy)]
pub struct TyNames<'a> {
    /// The project.
    pub rast: &'a Rast,
    /// The program a local struct is named in.
    pub program: Option<&'a rast::Program>,
}

impl<'a> TyNames<'a> {
    /// The declaration `r` names.
    ///
    /// # Panics
    ///
    /// If `r` is a local struct and there is no program.
    #[must_use]
    pub fn struct_decl(&self, r: StructRef) -> &'a rast::Struct {
        match r {
            StructRef::System(id) => &self.rast.structs[id],
            StructRef::Local(id) => {
                let program = self.program.expect("a local struct is named in a program");
                &program.structs[id]
            }
        }
    }
}

/// The consts folded so far, by id; `None` for one that did not fold.
pub(super) type Values = IdVec<ConstId, Option<ConstValue>>;

impl Ty {
    /// `bool`.
    pub const BOOL: Ty = Ty::Prim(PrimitiveType::Bool);
    /// `int64`: what `int` is, and an integer with no expected type.
    pub const INT: Ty = Ty::Prim(PrimitiveType::Int64);
    /// `uint64`: what `uint` is, and `sizeof` with no expected type.
    pub const UINT: Ty = Ty::Prim(PrimitiveType::UInt64);

    /// `self <: other`: reflexive, plus `Addr(m) <: Addr` for every `m`.
    #[must_use]
    pub fn is_subtype(&self, other: &Ty) -> bool {
        self == other || matches!((self, other), (Ty::Addr(Some(_)), Ty::Addr(None)))
    }

    /// The scalar, if this is an integer type (every primitive but `bool`).
    #[must_use]
    pub fn integer(&self) -> Option<PrimitiveType> {
        match self {
            Ty::Prim(p) if *p != PrimitiveType::Bool => Some(*p),
            _ => None,
        }
    }

    /// The Rust integer type this type's values are checked and folded
    /// in; `None` for a type that holds no integer.
    #[must_use]
    pub(super) fn width(&self) -> Option<&'static dyn Width> {
        match self {
            Ty::Prim(p) => width(*p),
            Ty::Addr(_) => width(PrimitiveType::Address),
            Ty::Struct(_) | Ty::Array { .. } => None,
        }
    }

    /// A decimal literal against this type: it must enter the type's Rust
    /// integer type (`T::try_from`).
    ///
    /// # Errors
    ///
    /// `v` is out of the type's range.
    pub(super) fn fits_i64(&self, v: i64, names: TyNames<'_>) -> Result<(), String> {
        match self.width() {
            Some(w) if w.signed(v).is_none() => Err(self.out_of_range(&v, w, names)),
            _ => Ok(()),
        }
    }

    /// A hex literal or a size against this type, as [`Ty::fits_i64`].
    ///
    /// # Errors
    ///
    /// `v` is out of the type's range.
    pub(super) fn fits_u64(&self, v: u64, names: TyNames<'_>) -> Result<(), String> {
        match self.width() {
            Some(w) if w.unsigned(v).is_none() => Err(self.out_of_range(&v, w, names)),
            _ => Ok(()),
        }
    }

    fn out_of_range(&self, v: &dyn std::fmt::Display, w: &dyn Width, names: TyNames<'_>) -> String {
        let (lo, hi) = w.bounds();
        format!(
            "value {v} is out of range for {} ({lo}..={hi})",
            self.display(names)
        )
    }

    /// The type as a diagnostic names it.
    #[must_use]
    pub fn display(&self, names: TyNames<'_>) -> String {
        match self {
            Ty::Prim(p) => p.to_string(),
            Ty::Addr(None) => "Address".to_owned(),
            Ty::Addr(Some(m)) => format!("Addr({})", names.rast.mrs[*m].name),
            Ty::Struct(r) => names.struct_decl(*r).name.clone(),
            Ty::Array { elem, len } => format!("{}[{}]", elem.display(names), len.len),
        }
    }
}

impl Ty {
    /// The name-keyed `ty::Ty` the backends read until they read `tast`:
    /// `Addr(m)` keyed by its region's name, a struct by its name.
    #[must_use]
    pub fn named(&self, tast: &Tast, program: Option<&Program>) -> ty::Ty {
        match self {
            Ty::Prim(p) => ty::Ty::Prim(*p),
            Ty::Addr(None) => ty::Ty::Prim(PrimitiveType::Address),
            Ty::Addr(Some(m)) => ty::Ty::AddrIn(tast.mrs[*m].name.clone()),
            Ty::Struct(StructRef::System(id)) => ty::Ty::Struct(tast.structs[*id].name.clone()),
            Ty::Struct(StructRef::Local(id)) => {
                let program = program.expect("a local struct is named in a program");
                ty::Ty::Struct(program.structs[*id].name.clone())
            }
            Ty::Array { elem, len } => ty::Ty::Array {
                elem: Box::new(elem.named(tast, program)),
                len: len.len,
            },
        }
    }
}

impl FnSig {
    /// The name-keyed `ty::FnTy` the backends read until they read `tast`.
    #[must_use]
    pub fn named(&self, tast: &Tast, program: Option<&Program>) -> ty::FnTy {
        ty::FnTy {
            params: self.params.iter().map(|p| p.named(tast, program)).collect(),
            ret: self.ret.as_ref().map(|r| r.named(tast, program)),
            variadic: self.variadic,
        }
    }
}

/// The type of a primitive: the aliases sized, `Address` an address.
pub(super) fn prim(p: PrimitiveType) -> Ty {
    match p {
        PrimitiveType::Int => Ty::Prim(PrimitiveType::Int64),
        PrimitiveType::UInt => Ty::Prim(PrimitiveType::UInt64),
        PrimitiveType::Byte => Ty::Prim(PrimitiveType::UInt8),
        PrimitiveType::Address => Ty::Addr(None),
        p => Ty::Prim(p),
    }
}

/// Lower a written type.
///
/// # Errors
///
/// An array length that is not a folded, non-negative integer const.
pub(super) fn lower(t: &TypeRef, consts: &Values, names: TyNames<'_>) -> Result<Ty, String> {
    Ok(match t {
        TypeRef::Prim(p) => prim(*p),
        TypeRef::Struct(r) => Ty::Struct(*r),
        TypeRef::Array { elem, len } => Ty::Array {
            elem: Box::new(lower(elem, consts, names)?),
            len: array_len(len, consts, names.rast)?,
        },
    })
}

/// Fold a written array length.
///
/// # Errors
///
/// A const that is not a count (negative, or above `u64::MAX`), a bool,
/// or not yet folded (declared after the array).
pub(super) fn array_len(
    len: &rast::ArrayLen,
    consts: &Values,
    rast: &Rast,
) -> Result<ArrayLen, String> {
    match len {
        rast::ArrayLen::Lit(n) => Ok(ArrayLen {
            len: *n,
            written: None,
        }),
        rast::ArrayLen::Const(id) => {
            let name = &rast.consts[*id].name;
            match consts.get(*id).copied().flatten() {
                Some(ConstValue::Bool(_)) => {
                    Err(format!("array length '{name}' is a bool, not an integer"))
                }
                Some(v) => v
                    .count()
                    .map(|len| ArrayLen {
                        len,
                        written: Some(*id),
                    })
                    .ok_or_else(|| format!("array length '{name}' is not a count ({v})")),
                None => Err(format!(
                    "array length '{name}' is not a declared constant (declare it before the array)"
                )),
            }
        }
    }
}

/// The byte size of a written type; `structs` sizes a struct by id.
///
/// # Errors
///
/// A primitive with no fixed width (`int`, `uint`, `Address`), a struct
/// with no fixed size, or an array whose length does not fold or whose
/// size overflows.
pub(super) fn size_of(
    t: &TypeRef,
    consts: &Values,
    rast: &Rast,
    structs: &dyn Fn(StructRef) -> Result<u64, String>,
) -> Result<u64, String> {
    match t {
        TypeRef::Prim(p) => p.size_bytes().map(|n| n as u64).ok_or_else(|| {
            format!("'{p}' has no fixed size \u{2014} use a sized type (e.g. int32, not int)")
        }),
        TypeRef::Struct(r) => structs(*r),
        TypeRef::Array { elem, len } => {
            let len = array_len(len, consts, rast)?.len;
            let elem = size_of(elem, consts, rast, structs)?;
            len.checked_mul(elem)
                .ok_or_else(|| "array size overflows".to_owned())
        }
    }
}

/// Φ's entry for `f`: its signature, or why fic cannot express it (a
/// parameter or a non-`void` return with no fic type). `structs` resolves
/// a struct name in the importing program's scope.
///
/// # Errors
///
/// Which parameter, or the return, has no fic type.
pub(super) fn fn_sig(
    f: &ForeignFn,
    lang: ForeignLang,
    structs: &dyn Fn(&str) -> Option<StructRef>,
) -> Result<FnSig, String> {
    let mut params = Vec::with_capacity(f.params.len());
    for (i, p) in f.params.iter().enumerate() {
        let ty = foreign(&p.ty, lang, structs).ok_or_else(|| {
            let name = p
                .name
                .as_deref()
                .map_or(String::new(), |n| format!(" ('{n}')"));
            format!(
                "parameter {}{name} has type '{}', which has no fic type",
                i + 1,
                spell(&p.ty)
            )
        })?;
        params.push(ty);
    }
    let ret = match &f.ret {
        ForeignType::Void => None,
        t => Some(
            foreign(t, lang, structs)
                .ok_or_else(|| format!("it returns '{}', which has no fic type", spell(t)))?,
        ),
    };
    Ok(FnSig {
        params,
        ret,
        variadic: f.variadic,
    })
}

/// A foreign type as its language spells it, for a diagnostic.
fn spell(t: &ForeignType) -> String {
    match t {
        ForeignType::Void => "void".to_owned(),
        ForeignType::Scalar(s) => s.clone(),
        ForeignType::Pointer(t) => format!("{} *", spell(t)),
        ForeignType::Struct(name) => format!("struct {name}"),
        ForeignType::Word => "a word".to_owned(),
    }
}

/// A foreign value type as a fic type; `None` when fic has none for it.
fn foreign(
    t: &ForeignType,
    lang: ForeignLang,
    structs: &dyn Fn(&str) -> Option<StructRef>,
) -> Option<Ty> {
    match t {
        ForeignType::Void => None,
        ForeignType::Pointer(_) => Some(Ty::Addr(None)),
        ForeignType::Struct(name) => structs(name).map(Ty::Struct),
        ForeignType::Word => lowering(lang).word().map(prim),
        ForeignType::Scalar(s) => lowering(lang).scalar(s).map(prim),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foreign::ForeignParam;
    use crate::rast::{Idx, LocalStructId, StructId};
    use crate::tast::tree::built;

    const FIS: &str = "struct Slot { tag: byte; }
        const N: uint32 = 4;
        const NEG: int = -1;
        const FLAG: bool = true;
        MemoryRegion ring(0x1000);
        ProtectionDomain a(10);";

    fn rast() -> Rast {
        crate::rast::tree::built(FIS, &[]).expect("resolves").0
    }

    fn values() -> Values {
        [
            Some(ConstValue::UInt32(4)),
            Some(ConstValue::Int64(-1)),
            Some(ConstValue::Bool(true)),
        ]
        .into_iter()
        .collect()
    }

    #[test]
    fn the_int_aliases_are_sized_and_address_is_addr() {
        let rast = rast();
        let names = TyNames {
            rast: &rast,
            program: None,
        };
        for (written, ty) in [
            (PrimitiveType::Int, Ty::Prim(PrimitiveType::Int64)),
            (PrimitiveType::UInt, Ty::Prim(PrimitiveType::UInt64)),
            (PrimitiveType::Byte, Ty::Prim(PrimitiveType::UInt8)),
            (PrimitiveType::Int32, Ty::Prim(PrimitiveType::Int32)),
            (PrimitiveType::Address, Ty::Addr(None)),
        ] {
            assert_eq!(lower(&TypeRef::Prim(written), &values(), names), Ok(ty));
        }
    }

    #[test]
    fn an_array_length_is_folded_and_keeps_its_const() {
        let rast = rast();
        let names = TyNames {
            rast: &rast,
            program: None,
        };
        let array = |len| TypeRef::Array {
            elem: Box::new(TypeRef::Prim(PrimitiveType::Byte)),
            len,
        };
        assert_eq!(
            lower(
                &array(rast::ArrayLen::Const(ConstId::new(0))),
                &values(),
                names
            ),
            Ok(Ty::Array {
                elem: Box::new(Ty::Prim(PrimitiveType::UInt8)),
                len: ArrayLen {
                    len: 4,
                    written: Some(ConstId::new(0)),
                },
            })
        );
        for (id, needle) in [(1, "is not a count (-1)"), (2, "is a bool, not an integer")] {
            let err = lower(
                &array(rast::ArrayLen::Const(ConstId::new(id))),
                &values(),
                names,
            )
            .unwrap_err();
            assert!(err.contains(needle), "{err}");
        }
        // Not folded yet: declared after the array.
        let err = lower(
            &array(rast::ArrayLen::Const(ConstId::new(0))),
            &Values::new(),
            names,
        )
        .unwrap_err();
        assert!(err.contains("declare it before the array"), "{err}");
    }

    #[test]
    fn display_names_every_form() {
        let rast = rast();
        let names = TyNames {
            rast: &rast,
            program: None,
        };
        let cases = [
            (Ty::Prim(PrimitiveType::Int64), "int64"),
            (Ty::Addr(None), "Address"),
            (Ty::Addr(Some(MrId::new(0))), "Addr(ring)"),
            (Ty::Struct(StructRef::System(StructId::new(0))), "Slot"),
            (
                Ty::Array {
                    elem: Box::new(Ty::Prim(PrimitiveType::UInt8)),
                    len: ArrayLen {
                        len: 16,
                        written: None,
                    },
                },
                "uint8[16]",
            ),
        ];
        for (ty, text) in cases {
            assert_eq!(ty.display(names), text);
        }
    }

    #[test]
    fn an_address_into_a_region_is_a_subtype_of_address() {
        let refined = Ty::Addr(Some(MrId::new(0)));
        assert!(refined.is_subtype(&Ty::Addr(None)));
        assert!(!Ty::Addr(None).is_subtype(&refined));
        assert!(!refined.is_subtype(&Ty::Prim(PrimitiveType::Int64)));
        assert!(refined.is_subtype(&refined));
        assert_eq!(
            Ty::Prim(PrimitiveType::UInt8).integer(),
            Some(PrimitiveType::UInt8)
        );
        assert_eq!(Ty::BOOL.integer(), None);
        assert_eq!(Ty::Addr(None).integer(), None);
    }

    #[test]
    fn a_foreign_signature_lowers_in_the_programs_struct_scope() {
        let (tast, _) = built(FIS, &[("a", "struct Rbd { n: byte; }")]).expect("builds");
        let structs = |name: &str| match name {
            "Rbd" => Some(StructRef::Local(LocalStructId::new(0))),
            "Slot" => Some(StructRef::System(StructId::new(0))),
            _ => None,
        };
        let f = |ret: ForeignType, params: Vec<ForeignType>| ForeignFn {
            name: "f".to_owned(),
            params: params
                .into_iter()
                .map(|ty| ForeignParam { name: None, ty })
                .collect(),
            ret,
            variadic: false,
            span: 0..0,
        };
        let scalar = |s: &str| ForeignType::Scalar(s.to_owned());
        let sig = fn_sig(
            &f(
                ForeignType::Void,
                vec![
                    scalar("int"),
                    ForeignType::Struct("Rbd".to_owned()),
                    ForeignType::Struct("Slot".to_owned()),
                    ForeignType::Pointer(Box::new(scalar("uint8_t"))),
                ],
            ),
            ForeignLang::C,
            &structs,
        )
        .expect("lowers");
        assert_eq!(
            sig.params,
            vec![
                Ty::Prim(PrimitiveType::Int32),
                Ty::Struct(StructRef::Local(LocalStructId::new(0))),
                Ty::Struct(StructRef::System(StructId::new(0))),
                Ty::Addr(None),
            ]
        );
        assert_eq!(sig.ret, None);
        // A struct fic does not know, or a scalar it cannot represent,
        // says which.
        assert_eq!(
            fn_sig(
                &f(
                    ForeignType::Void,
                    vec![ForeignType::Struct("Nope".to_owned())]
                ),
                ForeignLang::C,
                &structs
            ),
            Err("parameter 1 has type 'struct Nope', which has no fic type".to_owned())
        );
        assert_eq!(
            fn_sig(&f(scalar("float"), vec![]), ForeignLang::C, &structs),
            Err("it returns 'float', which has no fic type".to_owned())
        );
        // A Pancake word.
        let word = fn_sig(
            &f(ForeignType::Word, vec![ForeignType::Word]),
            ForeignLang::Pancake,
            &structs,
        )
        .expect("lowers");
        assert_eq!(word.ret, Some(Ty::Prim(PrimitiveType::UInt64)));
        drop(tast);
    }
}
