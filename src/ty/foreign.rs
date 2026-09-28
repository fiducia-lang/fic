//! Foreign surface types → fic types: the type system's side of the FFI
//! boundary, one implementation per [`ForeignLang`].
//!
//! The mirror image of the backend's ABI layer (#338: one `abi::ABI`
//! implementation per target, `Aarch64ABI`, mapping a fic type to a machine
//! type). Here one [`ForeignTypes`] implementation per language maps that
//! language's spellings to a fic [`Ty`]; what every language shares at a
//! C-ABI boundary (a pointer is an address, a struct is nominal, a signature
//! lowers only if each part does) is the trait's provided methods.
//! `pass::tyctx` picks the implementation from the module's [`ForeignLang`]
//! through [`lowering`] and never matches on the language itself.
//!
//! Widths follow the one target fic compiles for, `AArch64` LP64 (AAPCS64):
//! C `int` is 32 bits, `long` and pointers are 64, and plain `char` is
//! **unsigned**. A second target would make this per (language, target),
//! exactly as the ABI is per target.

use crate::ast::{ForeignFn, ForeignLang, ForeignType, PrimitiveType};
use crate::ty::{FnTy, Ty};

/// How one foreign language's types lower to fic types.
///
/// An implementation supplies the language's scalar table (and its machine
/// word, if it has one); the provided methods are the shared shape.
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

    /// Lower a surface type to a fic value type.
    ///
    /// # Errors
    ///
    /// A message naming what fic cannot represent: `void` in value position,
    /// a word in a language without one, or a spelling
    /// [`scalar`](Self::scalar) rejects.
    fn lower(&self, t: &ForeignType) -> Result<Ty, String> {
        match t {
            ForeignType::Void => Err("void is not a value type".to_owned()),
            ForeignType::Pointer(_) => Ok(Ty::Prim(PrimitiveType::Address)),
            ForeignType::Struct(name) => Ok(Ty::Struct(name.clone())),
            ForeignType::Word => self
                .word()
                .map(Ty::Prim)
                .ok_or_else(|| format!("{} has no machine-word type", self.lang())),
            ForeignType::Scalar(spelling) => self.scalar(spelling).map(Ty::Prim).ok_or_else(|| {
                format!(
                    "{} type '{spelling}' has no fic representation",
                    self.lang()
                )
            }),
        }
    }

    /// Φ's entry for `f`: its function type, or `None` when a parameter or a
    /// non-`void` return does not lower — the function is then not callable
    /// from fic and absent from Φ.
    fn fn_ty(&self, f: &ForeignFn) -> Option<FnTy> {
        let params = f
            .params
            .iter()
            .map(|p| self.lower(&p.ty).ok())
            .collect::<Option<Vec<Ty>>>()?;
        let ret = match &f.ret {
            ForeignType::Void => None,
            other => Some(self.lower(other).ok()?),
        };
        Some(FnTy {
            params,
            ret,
            variadic: f.variadic,
        })
    }
}

/// C, as libclang spells types (`unsigned int`, `uint8_t`, `_Bool`).
pub struct C;
/// Rust at an `extern "C"` boundary (`u32`, `usize`, `#[repr(C)]` structs).
pub struct Rust;
/// Pancake: every `export fun` argument and return is one machine word.
pub struct Pancake;

/// The lowering for `lang`.
pub fn lowering(lang: ForeignLang) -> &'static dyn ForeignTypes {
    match lang {
        ForeignLang::C => &C,
        ForeignLang::Rust => &Rust,
        ForeignLang::Pancake => &Pancake,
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

impl ForeignTypes for Rust {
    fn lang(&self) -> ForeignLang {
        ForeignLang::Rust
    }

    fn scalar(&self, spelling: &str) -> Option<PrimitiveType> {
        use PrimitiveType as P;
        Some(match spelling {
            "u8" => P::UInt8,
            "u16" => P::UInt16,
            "u32" => P::UInt32,
            "u64" | "usize" => P::UInt64,
            "i8" => P::Int8,
            "i16" => P::Int16,
            "i32" => P::Int32,
            "i64" | "isize" => P::Int64,
            "bool" => P::Bool,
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
    use crate::ast::ForeignParam;

    fn scalar(s: &str) -> ForeignType {
        ForeignType::Scalar(s.to_owned())
    }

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
            assert_eq!(
                C.lower(&scalar(spelling)),
                Ok(Ty::Prim(expected)),
                "{spelling}"
            );
        }
        assert_eq!(
            C.lower(&ForeignType::Pointer(Box::new(scalar("uint8_t")))),
            Ok(Ty::Prim(PrimitiveType::Address))
        );
        assert_eq!(
            C.lower(&ForeignType::Struct("Slot".to_owned())),
            Ok(Ty::Struct("Slot".to_owned()))
        );
        for bad in [
            scalar("float"),
            scalar("cb_t"),
            ForeignType::Void,
            ForeignType::Word,
        ] {
            assert!(C.lower(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rust_spellings_are_fixed_width() {
        for (spelling, expected) in [
            ("u8", PrimitiveType::UInt8),
            ("u32", PrimitiveType::UInt32),
            ("usize", PrimitiveType::UInt64),
            ("i16", PrimitiveType::Int16),
            ("isize", PrimitiveType::Int64),
            ("bool", PrimitiveType::Bool),
        ] {
            assert_eq!(
                Rust.lower(&scalar(spelling)),
                Ok(Ty::Prim(expected)),
                "{spelling}"
            );
        }
        // C's spellings are not Rust's, and Rust's `char` is not a byte.
        assert!(Rust.lower(&scalar("unsigned int")).is_err());
        assert!(Rust.lower(&scalar("char")).is_err());
    }

    #[test]
    fn pancake_has_only_words() {
        assert_eq!(
            Pancake.lower(&ForeignType::Word),
            Ok(Ty::Prim(PrimitiveType::UInt64))
        );
        assert!(Pancake.lower(&scalar("int")).is_err());
    }

    #[test]
    fn lowering_dispatches_on_the_language() {
        assert_eq!(lowering(ForeignLang::C).lang(), ForeignLang::C);
        assert_eq!(lowering(ForeignLang::Rust).lang(), ForeignLang::Rust);
        assert_eq!(lowering(ForeignLang::Pancake).lang(), ForeignLang::Pancake);
    }

    #[test]
    fn fn_ty_needs_every_part_to_lower() {
        let f = |ret: ForeignType, params: Vec<ForeignType>| ForeignFn {
            name: "f".to_owned(),
            params: params
                .into_iter()
                .map(|ty| ForeignParam { name: None, ty })
                .collect(),
            ret,
            variadic: true,
            span: 0..0,
        };
        let ok = C
            .fn_ty(&f(ForeignType::Void, vec![scalar("int")]))
            .expect("lowers");
        assert_eq!(ok.params, vec![Ty::Prim(PrimitiveType::Int32)]);
        assert_eq!(ok.ret, None);
        assert!(ok.variadic);

        assert!(C.fn_ty(&f(scalar("float"), vec![])).is_none());
        assert!(C
            .fn_ty(&f(ForeignType::Void, vec![scalar("float")]))
            .is_none());
    }
}
