//! Foreign surface types → fic types: one [`ForeignTypes`] implementation
//! per [`ForeignLang`], chosen through [`lowering`]. The mirror of the
//! backend's per-target ABI (#338): that maps a fic type to a machine
//! type, this maps a language's spelling to a fic type: each language
//! supplies its scalar table and its machine word; what every language
//! shares at a C-ABI boundary (a pointer is an address, a struct is
//! nominal) is [`signature`]'s, which `rast` lowers a called function's
//! signature with.
//!
//! Widths are `AArch64` LP64 (AAPCS64): C `int` is 32 bits, `long` and
//! pointers 64, plain `char` **unsigned**. A shared per-target data model
//! is #360.

use crate::ast::PrimitiveType;
use crate::base::{StructId, TypeRef};
use crate::foreign::{ForeignFn, ForeignLang, ForeignType};

/// How one foreign language's types lower to fic types.
pub trait ForeignTypes {
    /// The language this lowering is for (named in diagnostics).
    fn lang(&self) -> ForeignLang;

    /// A scalar spelling → fic scalar; `None` when fic has no representation
    /// for it in this language (`float`, an opaque typedef).
    fn scalar(&self, spelling: &str) -> Option<PrimitiveType>;

    /// The language's bare machine word ([`ForeignType::Word`]); `None`
    /// unless the language has one.
    fn word(&self) -> Option<PrimitiveType> {
        None
    }
}

/// C, as libclang spells types (`unsigned int`, `uint8_t`, `_Bool`).
pub struct C;
/// Pancake: every `export fun` argument and return is one machine word.
pub struct Pancake;

/// The lowering for `lang`.
pub fn lowering(lang: ForeignLang) -> &'static dyn ForeignTypes {
    match lang {
        ForeignLang::C => &C,
        ForeignLang::Pancake => &Pancake,
    }
}

/// `f`'s parameter and return types as fic writes them, `f` declared in
/// `lang`, or why fic cannot express it (a parameter or a non-`void`
/// return with no fic type). `structs` resolves a struct name against the
/// `.fis`'s.
///
/// # Errors
///
/// Which parameter, or the return, has no fic type.
pub fn signature(
    f: &ForeignFn,
    lang: ForeignLang,
    structs: &dyn Fn(&str) -> Option<StructId>,
) -> Result<(Vec<TypeRef>, Option<TypeRef>), String> {
    let mut params = Vec::with_capacity(f.params.len());
    for (i, p) in f.params.iter().enumerate() {
        let ty = type_ref(&p.ty, lang, structs).ok_or_else(|| {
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
            type_ref(t, lang, structs)
                .ok_or_else(|| format!("it returns '{}', which has no fic type", spell(t)))?,
        ),
    };
    Ok((params, ret))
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
fn type_ref(
    t: &ForeignType,
    lang: ForeignLang,
    structs: &dyn Fn(&str) -> Option<StructId>,
) -> Option<TypeRef> {
    match t {
        ForeignType::Void => None,
        ForeignType::Pointer(_) => Some(TypeRef::Prim(PrimitiveType::Address)),
        ForeignType::Struct(name) => structs(name).map(TypeRef::Struct),
        ForeignType::Word => lowering(lang).word().map(TypeRef::Prim),
        ForeignType::Scalar(s) => lowering(lang).scalar(s).map(TypeRef::Prim),
    }
}

impl ForeignTypes for C {
    fn lang(&self) -> ForeignLang {
        ForeignLang::C
    }

    fn scalar(&self, spelling: &str) -> Option<PrimitiveType> {
        use PrimitiveType as P;
        Some(match spelling {
            // AAPCS64 §8.1: plain `char` is unsigned on AArch64.
            "uint8_t" | "unsigned char" | "char" => P::UInt8,
            "uint16_t" | "unsigned short" | "unsigned short int" => P::UInt16,
            "uint32_t" | "unsigned" | "unsigned int" => P::UInt32,
            "uint64_t"
            | "unsigned long"
            | "unsigned long int"
            | "unsigned long long"
            | "unsigned long long int"
            | "size_t" => P::UInt64,
            "int8_t" | "signed char" => P::Int8,
            "int16_t" | "short" | "short int" | "signed short" | "signed short int" => P::Int16,
            "int32_t" | "int" | "signed" | "signed int" => P::Int32,
            "int64_t" | "long" | "long int" | "signed long" | "long long" | "long long int"
            | "ssize_t" | "ptrdiff_t" => P::Int64,
            "bool" | "_Bool" => P::Bool,
            "uintptr_t" | "intptr_t" => P::Address,
            _ => return None,
        })
    }
}

impl ForeignTypes for Pancake {
    fn lang(&self) -> ForeignLang {
        ForeignLang::Pancake
    }

    fn scalar(&self, _spelling: &str) -> Option<PrimitiveType> {
        None
    }

    fn word(&self) -> Option<PrimitiveType> {
        Some(PrimitiveType::UInt64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Idx;
    use crate::foreign::ForeignParam;

    #[test]
    fn c_spellings_follow_aapcs64() {
        for (spelling, expected) in [
            ("uint8_t", PrimitiveType::UInt8),
            ("unsigned char", PrimitiveType::UInt8),
            ("char", PrimitiveType::UInt8), // unsigned on AArch64
            ("signed char", PrimitiveType::Int8),
            ("uint16_t", PrimitiveType::UInt16),
            ("unsigned", PrimitiveType::UInt32),
            ("unsigned int", PrimitiveType::UInt32),
            ("size_t", PrimitiveType::UInt64),
            ("unsigned long long", PrimitiveType::UInt64),
            ("int", PrimitiveType::Int32),
            ("long", PrimitiveType::Int64),
            ("bool", PrimitiveType::Bool),
            ("_Bool", PrimitiveType::Bool),
            ("uintptr_t", PrimitiveType::Address),
        ] {
            assert_eq!(C.scalar(spelling), Some(expected), "{spelling}");
        }
        for bad in ["float", "cb_t"] {
            assert_eq!(C.scalar(bad), None, "{bad}");
        }
        assert_eq!(C.word(), None);
    }

    #[test]
    fn pancake_has_only_words() {
        assert_eq!(Pancake.word(), Some(PrimitiveType::UInt64));
        assert_eq!(Pancake.scalar("int"), None);
    }

    #[test]
    fn lowering_dispatches_on_the_language() {
        assert_eq!(lowering(ForeignLang::C).lang(), ForeignLang::C);
        assert_eq!(lowering(ForeignLang::Pancake).lang(), ForeignLang::Pancake);
    }

    #[test]
    fn a_signature_lowers_its_structs() {
        let structs = |name: &str| match name {
            "Slot" => Some(StructId::new(0)),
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
        let (params, ret) = signature(
            &f(
                ForeignType::Void,
                vec![
                    scalar("int"),
                    ForeignType::Struct("Slot".to_owned()),
                    ForeignType::Pointer(Box::new(scalar("uint8_t"))),
                ],
            ),
            ForeignLang::C,
            &structs,
        )
        .expect("lowers");
        assert_eq!(
            params,
            vec![
                TypeRef::Prim(PrimitiveType::Int32),
                TypeRef::Struct(StructId::new(0)),
                TypeRef::Prim(PrimitiveType::Address),
            ]
        );
        assert_eq!(ret, None);
        // A struct fic does not know, or a scalar it cannot represent,
        // says which.
        assert_eq!(
            signature(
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
            signature(&f(scalar("float"), vec![]), ForeignLang::C, &structs),
            Err("it returns 'float', which has no fic type".to_owned())
        );
        // A Pancake word.
        let (_, ret) = signature(
            &f(ForeignType::Word, vec![ForeignType::Word]),
            ForeignLang::Pancake,
            &structs,
        )
        .expect("lowers");
        assert_eq!(ret, Some(TypeRef::Prim(PrimitiveType::UInt64)));
    }
}
