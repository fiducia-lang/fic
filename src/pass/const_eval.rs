//! The project's compile-time constants by name, [`ConstEnv`]: folded
//! `const` values and packed struct sizes.
//!
//! [`project`] reads them off `tast`, which folds and lays them out, for the
//! backends that read `ConstEnv` until they read `tast`. [`data_layer`]
//! folds the `.fis` data layer from the AST alone, at parse time, before
//! `rast` exists: `foreign::export` writes the C types header from it,
//! which a C import's ACSL is read against.
//!
//! # Order (`data_layer`)
//!
//! 1. Constants fold in declaration order (a forward reference is an error),
//!    with `sizeof` resolving struct sizes on demand against the constants
//!    folded so far — that is what lets an array length name an earlier
//!    const and a later const take `sizeof` of the array-bearing struct.
//! 2. The authoritative struct-size sweep runs with the complete constant
//!    environment; every sizing diagnostic originates here.
//! 3. Each program's local structs size against local ∪ system (a local
//!    struct may contain a system struct, never the reverse — `rast`
//!    enforces the direction), with system consts in scope for array lengths.
//!
//! Sizes are recomputed rather than memoised: struct counts are tiny, and it
//! keeps sizing a pure read over immutable inputs, callable from folding.

use std::collections::HashMap;

use crate::ast::{ConstDecl, StructDecl, System, Type};
use crate::error::Diagnostic;
use crate::eval::fold::{array_len, fold_const, ConstValue};
use crate::tast::Tast;

/// Every compile-time constant of a project: folded `const` values and
/// packed struct sizes.
#[derive(Debug, Default)]
pub struct ConstEnv {
    /// Byte size of each system struct, fields packed in declaration
    /// order with no alignment padding.
    pub struct_sizes: HashMap<String, u64>,
    /// Folded value of each declared constant.
    pub const_values: HashMap<String, ConstValue>,
    /// Byte sizes of program-local structs, keyed by PD name then
    /// struct name. PDs whose programs declare no structs have no entry.
    pub local_struct_sizes: HashMap<String, HashMap<String, u64>>,
}

/// Fold the `.fis` data layer from its AST alone, before `rast` exists:
/// the values the C types header carries when a C import's ACSL is read
/// against it, at load time. Diagnostics are dropped — `tast` reports
/// them; a constant that does not fold is absent.
#[must_use]
pub fn data_layer(system: &System) -> ConstEnv {
    let mut errors = Vec::new();
    let in_system = |name: &str| system.structs.iter().find(|s| s.name == name);
    let const_values = fold_consts(
        system.consts.iter(),
        &in_system,
        &system.filename,
        &mut errors,
    );
    let struct_sizes = size_all(
        system.structs.iter(),
        &in_system,
        &const_values,
        &system.filename,
        &mut errors,
    );
    ConstEnv {
        struct_sizes,
        const_values,
        local_struct_sizes: HashMap::new(),
    }
}

/// The constants and struct sizes `tast` folded and laid out, by name, for
/// the backends that read them until they read `tast`.
#[must_use]
pub fn project(tast: &Tast) -> ConstEnv {
    let local_struct_sizes = tast
        .programs
        .iter()
        .filter(|p| !p.structs.is_empty())
        .map(|p| {
            let sizes = p.structs.iter().map(|s| (s.name.clone(), s.size)).collect();
            (tast.pds[p.pd].name.clone(), sizes)
        })
        .collect();
    ConstEnv {
        struct_sizes: tast
            .structs
            .iter()
            .map(|s| (s.name.clone(), s.size))
            .collect(),
        const_values: tast
            .consts
            .iter()
            .map(|c| (c.name.clone(), c.value))
            .collect(),
        local_struct_sizes,
    }
}

/// Fold constants in declaration order and check each against its declared
/// type. `sizeof` resolves struct sizes on demand, best-effort — precise size
/// diagnostics come from [`size_all`].
fn fold_consts<'s>(
    consts: impl Iterator<Item = &'s ConstDecl>,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) -> HashMap<String, ConstValue> {
    let mut values: HashMap<String, ConstValue> = HashMap::new();
    for c in consts {
        if values.contains_key(&c.name) {
            continue; // a duplicate: `rast`'s diagnostic, never reached
        }
        let sizeof = |name: &str| size_struct(name, lookup, &values).ok();
        // The value folds in the declared type: a literal enters its width
        // or is out of range, every operation is checked in it.
        let folded = match &c.ty {
            Type::Primitive(p) => fold_const(&c.value, *p, &values, &sizeof),
            ty => Err(format!("a constant's type is a primitive, not '{ty}'")),
        };
        match folded {
            Ok(v) => {
                values.insert(c.name.clone(), v);
            }
            Err(msg) => {
                errors.push(Diagnostic::at(
                    format!("constant '{}': {msg}", c.name),
                    c.span.clone(),
                    file.to_owned(),
                ));
            }
        }
    }
    values
}

/// Authoritative sizes for `structs`, with array lengths resolved against
/// `consts`; sizing failures are reported against `file`.
fn size_all<'s>(
    structs: impl Iterator<Item = &'s StructDecl>,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    consts: &HashMap<String, ConstValue>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) -> HashMap<String, u64> {
    let mut sizes: HashMap<String, u64> = HashMap::new();
    for s in structs {
        match size_struct(&s.name, lookup, consts) {
            Ok(n) => {
                sizes.entry(s.name.clone()).or_insert(n);
            }
            // Recursion and unknown field types are `rast`'s diagnostics.
            Err(SizeError::Recursive | SizeError::Unknown) => {}
            Err(SizeError::Unsized(field, ty)) => errors.push(Diagnostic::at(
                format!(
                    "struct '{}': field '{field}' has type '{ty}' with no \
                     fixed size — use a sized type (e.g. int32, not int)",
                    s.name
                ),
                s.span.clone(),
                file.to_owned(),
            )),
            Err(SizeError::Array(msg)) => errors.push(Diagnostic::at(
                format!("struct '{}': {msg}", s.name),
                s.span.clone(),
                file.to_owned(),
            )),
        }
    }
    sizes
}

enum SizeError {
    /// A cycle through struct-typed fields; reported by `rast`.
    Recursive,
    /// A field whose primitive type has no fixed width (`int`, `uint`).
    Unsized(String, String),
    /// An array length that does not resolve, or a size that overflows.
    Array(String),
    /// A struct name `lookup` does not know; reported by `rast`.
    Unknown,
}

/// Packed byte size of a named struct, with cycle detection.
fn size_struct<'s>(
    name: &str,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    consts: &HashMap<String, ConstValue>,
) -> Result<u64, SizeError> {
    let s = lookup(name).ok_or(SizeError::Unknown)?;
    size_rec(s, lookup, consts, &mut Vec::new())
}

fn size_rec<'s>(
    s: &'s StructDecl,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    consts: &HashMap<String, ConstValue>,
    visiting: &mut Vec<String>,
) -> Result<u64, SizeError> {
    if visiting.iter().any(|v| v == &s.name) {
        return Err(SizeError::Recursive);
    }
    visiting.push(s.name.clone());
    let mut total = 0u64;
    for f in &s.fields {
        let field = field_size(&f.ty, &f.name, lookup, consts, visiting)?;
        total = total
            .checked_add(field)
            .ok_or_else(|| SizeError::Array(format!("size of '{}' overflows", s.name)))?;
    }
    visiting.pop();
    Ok(total)
}

/// Byte size of one field type: primitive width, nested struct, or
/// `len * sizeof(element)` for a fixed-size array.
fn field_size<'s>(
    ty: &Type,
    field: &str,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    consts: &HashMap<String, ConstValue>,
    visiting: &mut Vec<String>,
) -> Result<u64, SizeError> {
    match ty {
        Type::Primitive(p) => p
            .size_bytes()
            .map(|n| n as u64)
            .ok_or_else(|| SizeError::Unsized(field.to_string(), p.to_string())),
        Type::Struct(name) => {
            let inner = lookup(name).ok_or(SizeError::Unknown)?;
            size_rec(inner, lookup, consts, visiting)
        }
        Type::Array { elem, size } => {
            let len = array_len(size, consts)
                .map_err(|msg| SizeError::Array(format!("field '{field}': {msg}")))?;
            let elem = field_size(elem, field, lookup, consts, visiting)?;
            len.checked_mul(elem)
                .ok_or_else(|| SizeError::Array(format!("field '{field}': array size overflows")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_system;
    use crate::tast::tree::built;

    #[test]
    fn data_layer_folds_from_the_ast() {
        let system = parse_system(
            r"
struct Header { id: uint32; kind: uint8; }
const RBD_COUNT: uint = 64;
const RING_BYTES: uint = RBD_COUNT * sizeof(Header);
const BAD: int8 = 300;
",
        )
        .unwrap();
        let env = data_layer(&system);
        assert_eq!(env.struct_sizes["Header"], 5);
        assert_eq!(env.const_values["RING_BYTES"], ConstValue::UInt64(320));
        // Out of range: `tast` reports it; here it is only absent.
        assert!(!env.const_values.contains_key("BAD"));
    }

    #[test]
    fn the_projection_names_what_tast_folded() {
        let (tast, _) = built(
            "struct Packet { id: uint32; }\nconst N: int = 4;\nProtectionDomain pd1(1);\nProtectionDomain pd2(2);",
            &[("pd1", "struct Rbd { flags: uint16; pkt: Packet; }"), ("pd2", "")],
        )
        .expect("builds");
        let env = project(&tast);
        assert_eq!(env.struct_sizes["Packet"], 4);
        assert_eq!(env.const_values["N"], ConstValue::Int64(4));
        assert_eq!(env.local_struct_sizes["pd1"]["Rbd"], 2 + 4);
        // A program with no structs has no entry.
        assert!(!env.local_struct_sizes.contains_key("pd2"));
    }
}
