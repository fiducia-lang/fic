//! Constant evaluation: fold every `const`, size
//! every struct, and check folded values against their declared types.
//!
//! A **mandatory, closed pass** — not an optimisation. Array lengths like
//! `byte[CAP]`, `sizeof(S)`, mapping layout, and the generated C headers all
//! need these values before any later pass runs; the compiler cannot proceed
//! without them (rustc's analogue is `rustc_const_eval` for array lengths and
//! const items, not LLVM's optional folding). The pass drives the
//! `eval::fold` machinery — `eval/` holds the evaluator, `pass/` holds the
//! pass that walks declarations with it — and looks every name up in
//! [`Rast`], reading each declaration's AST node at its id (an id is the
//! AST position) until `tast` folds constants itself. Later the same
//! machinery can fold constant subexpressions in event bodies as an
//! optimisation behind a flag.
//!
//! Runs after `rast::build`, which guarantees that every named struct
//! exists and that no struct is recursive: an unresolved or cyclic struct
//! reached during sizing is skipped here, never re-reported.
//!
//! # Order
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

use crate::ast::{ConstDecl, Fiducia, PrimitiveType, StructDecl, System, Type};
use crate::error::{Diagnostic, Diagnostics};
use crate::eval::fold::{array_len, fold_const, ConstValue};
use crate::rast::{Idx, Rast};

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

/// Fold the `.fis` data layer from its AST alone, before `rast` exists: the values the C types header carries when a C import's ACSL is
/// read against it, at load time. Diagnostics are dropped — [`eval`]
/// reports them; a constant that does not fold is absent.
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

/// Fold the constants and size the structs of the project `rast` resolves,
/// `fiducia` being the AST it was built from.
///
/// # Errors
///
/// A constant that does not fold in the const subset, whose folded value is
/// out of range for or of the wrong kind for its declared type; a struct
/// field with no fixed size (`int` rather than `int32`) or with an array
/// length that does not resolve or overflows.
pub fn eval(rast: &Rast, fiducia: &Fiducia) -> Result<ConstEnv, Diagnostics> {
    let mut errors = Vec::new();
    let system = &fiducia.system;
    let in_system = |name: &str| {
        let (id, _) = rast
            .structs
            .iter_enumerated()
            .find(|(_, s)| s.name == name)?;
        Some(&system.structs[id.index()])
    };
    let consts = rast
        .consts
        .iter_enumerated()
        .map(|(id, _)| &system.consts[id.index()]);
    let const_values = fold_consts(consts, &in_system, &rast.file, &mut errors);
    let structs = rast
        .structs
        .iter_enumerated()
        .map(|(id, _)| &system.structs[id.index()]);
    let struct_sizes = size_all(structs, &in_system, &const_values, &rast.file, &mut errors);

    let mut local_struct_sizes = HashMap::new();
    for (prog, program) in rast.programs.iter_enumerated() {
        if program.structs.is_empty() {
            continue;
        }
        let ast = &fiducia.programs[prog.index()].program;
        let in_scope = |name: &str| match program
            .structs
            .iter_enumerated()
            .find(|(_, s)| s.name == name)
        {
            Some((id, _)) => Some(&ast.structs[id.index()]),
            None => in_system(name),
        };
        let structs = program
            .structs
            .iter_enumerated()
            .map(|(id, _)| &ast.structs[id.index()]);
        let sizes = size_all(
            structs,
            &in_scope,
            &const_values,
            &program.file,
            &mut errors,
        );
        if !sizes.is_empty() {
            local_struct_sizes.insert(rast.pds[program.pd].name.clone(), sizes);
        }
    }

    Diagnostics::finish(
        errors,
        ConstEnv {
            struct_sizes,
            const_values,
            local_struct_sizes,
        },
    )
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
        match fold_const(&c.value, &values, &sizeof) {
            Ok(v) => {
                // The folded value — negation included — is checked against
                // the declared type: kind (bool vs integer-family) and, for
                // integers, the declared width's value range. Literals are
                // unsigned at the lexical level; the declared type is what
                // bounds the final value (`const X: int8 = -128;` ✓, -129 ✗).
                match (&c.ty, v) {
                    (Type::Primitive(PrimitiveType::Bool), ConstValue::Bool(_)) => {
                        values.insert(c.name.clone(), v);
                    }
                    (Type::Primitive(p), ConstValue::Int(n)) => match p.value_range() {
                        Some((lo, hi)) if (lo..=hi).contains(&n) => {
                            values.insert(c.name.clone(), v);
                        }
                        Some((lo, hi)) => {
                            errors.push(Diagnostic::at(
                                format!(
                                    "constant '{}': value {n} is out of range for {p} ({lo}..={hi})",
                                    c.name
                                ),
                                c.span.clone(),
                                file.to_owned(),
                            ));
                        }
                        None => {
                            errors.push(Diagnostic::at(
                                format!(
                                    "constant '{}': integer value {n} does not match declared type '{}'",
                                    c.name, c.ty
                                ),
                                c.span.clone(),
                                file.to_owned(),
                            ));
                        }
                    },
                    _ => {
                        errors.push(Diagnostic::at(
                            format!(
                                "constant '{}': value {v:?} does not match declared type '{}'",
                                c.name, c.ty
                            ),
                            c.span.clone(),
                            file.to_owned(),
                        ));
                    }
                }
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
    use crate::ast::{Fiducia, PdProgram};
    use crate::foreign::ForeignModules;
    use crate::parser::{parse_program, parse_system};
    use crate::rast::build;

    fn sys(src: &str) -> Fiducia {
        let mut s = parse_system(src).unwrap();
        s.filename = "test.fis".into();
        Fiducia {
            system: s,
            programs: Vec::new(),
        }
    }

    /// A project with one PD program, for program-local struct tests.
    fn with_prog(fis: &str, fi: &str) -> Fiducia {
        let mut fiducia = sys(fis);
        let mut program = parse_program(fi).unwrap();
        program.filename = "pd1.fi".into();
        fiducia.programs.push(PdProgram {
            pd_name: "pd1".into(),
            program,
        });
        fiducia
    }

    /// `rast` → `const_eval`, as `front_end` runs them.
    fn consts(f: &Fiducia) -> Result<ConstEnv, Diagnostics> {
        let (rast, _) = build(f, ForeignModules::none()).expect("resolves");
        eval(&rast, f)
    }

    #[test]
    fn sizes_and_consts_resolve() {
        let env = consts(&sys(r"
struct Packet { id: uint32; length: uint16; flag: uint8; }
struct Header { packet: Packet; kind: uint8; }
const RBD_COUNT: int = 64;
const RING_BYTES: int = RBD_COUNT * sizeof(Header);
"))
        .unwrap();
        assert_eq!(env.struct_sizes["Packet"], 7);
        assert_eq!(env.struct_sizes["Header"], 8);
        assert_eq!(env.const_values["RING_BYTES"], ConstValue::Int(512));
    }

    #[test]
    fn data_layer_folds_from_the_ast() {
        let f = sys(r"
struct Header { id: uint32; kind: uint8; }
const RBD_COUNT: int = 64;
const RING_BYTES: int = RBD_COUNT * sizeof(Header);
const BAD: int8 = 300;
");
        let env = data_layer(&f.system);
        assert_eq!(env.struct_sizes["Header"], 5);
        assert_eq!(env.const_values["RING_BYTES"], ConstValue::Int(320));
        // Out of range: `eval` reports it; here it is only absent.
        assert!(!env.const_values.contains_key("BAD"));
    }

    #[test]
    fn unsized_field_rejected() {
        let err = consts(&sys("struct A { n: int; }")).unwrap_err();
        assert!(err.0[0].to_string().contains("no fixed size"));
    }

    #[test]
    fn forward_const_reference_rejected() {
        let err = consts(&sys("const A: int = B + 1;\nconst B: int = 2;")).unwrap_err();
        assert!(err.0[0].to_string().contains("not a declared constant"));
    }

    #[test]
    fn const_type_mismatch_rejected() {
        let err = consts(&sys("const FLAG: bool = 42;")).unwrap_err();
        assert!(err.0[0]
            .to_string()
            .contains("does not match declared type"));
    }

    #[test]
    fn negation_checked_against_declared_width() {
        // -128 fits int8; -129 does not. Literals are unsigned; the
        // declared type bounds the folded (possibly negated) value.
        let ok = consts(&sys("const MIN: int8 = -128;")).unwrap();
        assert_eq!(ok.const_values["MIN"], ConstValue::Int(-128));

        let err = consts(&sys("const TOO_SMALL: int8 = -129;")).unwrap_err();
        assert!(err.0[0].to_string().contains("out of range for int8"));
    }

    #[test]
    fn unsigned_width_checked() {
        let err = consts(&sys("const BIG: uint8 = 300;")).unwrap_err();
        assert!(err.0[0].to_string().contains("out of range for uint8"));

        let err = consts(&sys("const NEG: uint = -1;")).unwrap_err();
        assert!(err.0[0].to_string().contains("out of range for uint"));
    }

    #[test]
    fn bool_const_ok() {
        let env = consts(&sys("const ON: bool = true;")).unwrap();
        assert_eq!(env.const_values["ON"], ConstValue::Bool(true));
    }

    #[test]
    fn array_field_literal_size() {
        let env = consts(&sys("struct Buf { tag: uint16; data: byte[4]; }")).unwrap();
        assert_eq!(env.struct_sizes["Buf"], 2 + 4);
    }

    #[test]
    fn array_field_const_size() {
        // Array length references a const declared earlier; a later const can
        // take `sizeof` of the array-bearing struct.
        let env = consts(&sys(r"
const PACKET_BUFFER_SIZE: int = 2 * 1024;
struct Packet { length: uint16; payload: byte[PACKET_BUFFER_SIZE]; }
const RING_BYTES: int = 4 * sizeof(Packet);
"))
        .unwrap();
        assert_eq!(env.struct_sizes["Packet"], 2 + 2048);
        assert_eq!(env.const_values["RING_BYTES"], ConstValue::Int(4 * 2050));
    }

    #[test]
    fn array_of_struct_size() {
        let env = consts(&sys(
            "struct Cell { v: uint32; }\nstruct Grid { cells: Cell[3]; }",
        ))
        .unwrap();
        assert_eq!(env.struct_sizes["Grid"], 3 * 4);
    }

    #[test]
    fn local_struct_sized_and_may_reference_system_struct() {
        let env = consts(&with_prog(
            "struct Packet { id: uint32; }\nProtectionDomain pd1(1);",
            "struct Rbd { flags: uint16; pkt: Packet; }",
        ))
        .unwrap();
        assert_eq!(env.local_struct_sizes["pd1"]["Rbd"], 2 + 4);
        assert!(!env.struct_sizes.contains_key("Rbd"));
    }

    #[test]
    fn local_array_length_may_reference_system_const() {
        let env = consts(&with_prog(
            "const RBD_COUNT: int = 4;\nProtectionDomain pd1(1);",
            "struct Ring { slots: uint32[RBD_COUNT]; }",
        ))
        .unwrap();
        assert_eq!(env.local_struct_sizes["pd1"]["Ring"], 4 * 4);
    }

    #[test]
    fn array_bool_size_const_rejected() {
        let err = consts(&sys(
            "const NOPE: bool = true;\nstruct Buf { data: byte[NOPE]; }",
        ))
        .unwrap_err();
        assert!(err.0[0].to_string().contains("is a bool, not an integer"));
    }
}
