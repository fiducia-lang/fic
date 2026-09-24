//! Data-layer validation (#69, #124, #239) — struct types and constants from
//! the `.fis` file, plus program-local structs from each `.fi` file.
//!
//! Checks, in order:
//! - duplicate fields within a struct (duplicate *names* are `pass::symtab`'s)
//! - constants: RHS folds in the const subset (literals,
//!   earlier consts, `sizeof`, arithmetic — see `eval::fold`), and the
//!   folded value matches the declared type (int-family vs bool)
//! - per program (#239): local structs size against the local ∪ system
//!   registry (reference checks, shadowing and duplicates are `pass::symtab`
//!   / `pass::resolve`'s)
//!
//! Produces a [`DataEnv`] of struct sizes and folded const values for
//! later passes (typed channel buffers #122, layout validation).

use std::collections::{HashMap, HashSet};

use crate::ast::{Fiducia, PdProgram, PrimitiveType, StructDecl, System, Type};
use crate::error::{Diagnostic, Diagnostics};
use crate::eval::fold::{array_len, fold_const, ConstValue};

/// Resolved data layer: struct sizes and folded constant values.
#[derive(Debug, Default)]
pub struct DataEnv {
    /// Byte size of each declared struct (fields packed in declaration
    /// order; alignment/padding is tracked separately under #122).
    pub struct_sizes: HashMap<String, u64>,
    /// Folded value of each declared constant.
    pub const_values: HashMap<String, ConstValue>,
    /// Byte sizes of program-local structs (#239), keyed by PD name then
    /// struct name. PDs whose programs declare no structs have no entry.
    pub local_struct_sizes: HashMap<String, HashMap<String, u64>>,
}

/// Validate the data layer and produce the resolved [`DataEnv`].
///
/// Order matters: constants fold first (so array lengths like `byte[CAP]` can
/// reference them), with `sizeof` resolving struct sizes on demand; then the
/// authoritative struct-size sweep runs with the full constant environment,
/// and finally each program's local structs are checked against the system
/// registry.
pub fn check_data(fiducia: &Fiducia) -> Result<DataEnv, Diagnostics> {
    let system = &fiducia.system;
    let mut errors = Vec::new();

    let structs = check_structs(system, &mut errors);
    let consts = check_consts(system, &structs, &mut errors);
    let sizes = check_sizes(system, &structs, &consts, &mut errors);

    let mut local_struct_sizes = HashMap::new();
    for pd in &fiducia.programs {
        let local = check_program_structs(pd, &structs, &consts, &mut errors);
        if !local.is_empty() {
            local_struct_sizes.insert(pd.pd_name.clone(), local);
        }
    }

    if errors.is_empty() {
        Ok(DataEnv {
            struct_sizes: sizes,
            const_values: consts,
            local_struct_sizes,
        })
    } else {
        let mut diags = Diagnostics(errors);
        diags.resolve_sources();
        Err(diags)
    }
}

/// Build the struct registry and report duplicate fields. Sizing is deferred
/// to [`check_sizes`] (it needs the folded constants for array lengths).
fn check_structs<'a>(
    system: &'a System,
    errors: &mut Vec<Diagnostic>,
) -> HashMap<&'a str, &'a StructDecl> {
    let src = &system.filename;

    // ── Struct registry (duplicate names are pass::symtab's; first wins) ─────
    let mut structs: HashMap<&str, &StructDecl> = HashMap::new();
    for s in &system.structs {
        structs.entry(&s.name).or_insert(s);
        let mut seen = HashSet::new();
        for f in &s.fields {
            if !seen.insert(f.name.as_str()) {
                errors.push(Diagnostic::at(
                    format!("struct '{}': duplicate field '{}'", s.name, f.name),
                    f.span.clone(),
                    src.clone(),
                ));
            }
        }
    }

    structs
}

/// Authoritative struct sizes, with array lengths resolved against `consts`.
fn check_sizes(
    system: &System,
    structs: &HashMap<&str, &StructDecl>,
    consts: &HashMap<String, ConstValue>,
    errors: &mut Vec<Diagnostic>,
) -> HashMap<String, u64> {
    let mut sizes: HashMap<String, u64> = HashMap::new();
    for s in &system.structs {
        if let Some(n) = size_decl(s, structs, consts, &system.filename, errors) {
            sizes.insert(s.name.clone(), n);
        }
    }
    sizes
}

/// Size one struct declaration, reporting sizing failures (recursion,
/// unsized field, array errors) as diagnostics against `src`.
fn size_decl(
    s: &StructDecl,
    structs: &HashMap<&str, &StructDecl>,
    consts: &HashMap<String, ConstValue>,
    src: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<u64> {
    match size_struct(&s.name, structs, consts) {
        Ok(n) => return Some(n),
        // Recursion and unknown field types are `pass::resolve`'s diagnostics.
        Err(SizeError::Recursive | SizeError::Unknown) => {}
        Err(SizeError::Unsized(field, ty)) => errors.push(Diagnostic::at(
            format!(
                "struct '{}': field '{field}' has type '{ty}' with no \
                 fixed size — use a sized type (e.g. int32, not int)",
                s.name
            ),
            s.span.clone(),
            src.to_owned(),
        )),
        Err(SizeError::Array(msg)) => errors.push(Diagnostic::at(
            format!("struct '{}': {msg}", s.name),
            s.span.clone(),
            src.to_owned(),
        )),
    }
    None
}

/// Size one program's local structs (#239) against the local ∪ system
/// registry, reporting duplicate fields. Reference checks live in
/// `pass::resolve`; shadowing and duplicate names in `pass::symtab`. Returns the local struct sizes; system consts are in scope
/// for array lengths.
fn check_program_structs(
    pd: &PdProgram,
    system_structs: &HashMap<&str, &StructDecl>,
    consts: &HashMap<String, ConstValue>,
    errors: &mut Vec<Diagnostic>,
) -> HashMap<String, u64> {
    if pd.program.structs.is_empty() {
        return HashMap::new();
    }
    let src = &pd.program.filename;

    // ── Local registry (first wins; shadowing/duplicates are pass::symtab's) ─
    let mut all = system_structs.clone();
    for s in &pd.program.structs {
        all.entry(&s.name).or_insert(s);
        let mut seen = HashSet::new();
        for f in &s.fields {
            if !seen.insert(f.name.as_str()) {
                errors.push(Diagnostic::at(
                    format!("struct '{}': duplicate field '{}'", s.name, f.name),
                    f.span.clone(),
                    src.clone(),
                ));
            }
        }
    }

    // ── Sizing ───────────────────────────────────────────────────────────────
    let mut sizes: HashMap<String, u64> = HashMap::new();
    for s in &pd.program.structs {
        if let Some(n) = size_decl(s, &all, consts, src, errors) {
            sizes.insert(s.name.clone(), n);
        }
    }
    sizes
}

/// Constants: const folding, declared-type agreement. Folds in
/// declaration order (forward references error); `sizeof` resolves struct
/// sizes on demand, best-effort — precise size diagnostics come from
/// [`check_sizes`].
fn check_consts(
    system: &System,
    structs: &HashMap<&str, &StructDecl>,
    errors: &mut Vec<Diagnostic>,
) -> HashMap<String, ConstValue> {
    let src = &system.filename;
    let mut consts: HashMap<String, ConstValue> = HashMap::new();
    for c in &system.consts {
        if consts.contains_key(&c.name) {
            continue; // duplicate name: pass::symtab's diagnostic; first wins
        }
        let lookup = |name: &str| size_struct(name, structs, &consts).ok();
        match fold_const(&c.value, &consts, &lookup) {
            Ok(v) => {
                // The folded value — negation included — is checked against
                // the declared type: kind (bool vs integer-family) and, for
                // integers, the declared width's value range. Literals are
                // unsigned at the lexical level; the declared type is what
                // bounds the final value (`const X: int8 = -128;` ✓, -129 ✗).
                match (&c.ty, v) {
                    (Type::Primitive(PrimitiveType::Bool), ConstValue::Bool(_)) => {
                        consts.insert(c.name.clone(), v);
                    }
                    (Type::Primitive(p), ConstValue::Int(n)) => match p.value_range() {
                        Some((lo, hi)) if (lo..=hi).contains(&n) => {
                            consts.insert(c.name.clone(), v);
                        }
                        Some((lo, hi)) => {
                            errors.push(Diagnostic::at(
                                    format!(
                                        "constant '{}': value {n} is out of range for {p} ({lo}..={hi})",
                                        c.name
                                    ),
                                    c.span.clone(),
                                    src.clone(),
                                ));
                        }
                        None => {
                            errors.push(Diagnostic::at(
                                    format!(
                                        "constant '{}': integer value {n} does not match declared type '{}'",
                                        c.name, c.ty
                                    ),
                                    c.span.clone(),
                                    src.clone(),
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
                            src.clone(),
                        ));
                    }
                }
            }
            Err(msg) => {
                errors.push(Diagnostic::at(
                    format!("constant '{}': {msg}", c.name),
                    c.span.clone(),
                    src.clone(),
                ));
            }
        }
    }

    consts
}

enum SizeError {
    /// A cycle through struct-typed fields; reported by `pass::resolve`.
    Recursive,
    Unsized(String, String),
    Array(String),
    Unknown,
}

/// Packed byte size of a named struct, with cycle detection. Array lengths are
/// resolved against `consts`. Struct counts are tiny, so sizes are recomputed
/// rather than memoised — this keeps the function a pure read over immutable
/// inputs, callable from const folding's `sizeof`.
fn size_struct(
    name: &str,
    structs: &HashMap<&str, &StructDecl>,
    consts: &HashMap<String, ConstValue>,
) -> Result<u64, SizeError> {
    let s = structs.get(name).ok_or(SizeError::Unknown)?;
    size_rec(s, structs, consts, &mut Vec::new())
}

fn size_rec(
    s: &StructDecl,
    structs: &HashMap<&str, &StructDecl>,
    consts: &HashMap<String, ConstValue>,
    visiting: &mut Vec<String>,
) -> Result<u64, SizeError> {
    if visiting.iter().any(|v| v == &s.name) {
        return Err(SizeError::Recursive);
    }
    visiting.push(s.name.clone());
    let mut total = 0u64;
    for f in &s.fields {
        let field = field_size(&f.ty, &f.name, structs, consts, visiting)?;
        total = total
            .checked_add(field)
            .ok_or_else(|| SizeError::Array(format!("size of '{}' overflows", s.name)))?;
    }
    visiting.pop();
    Ok(total)
}

/// Byte size of one field type: primitive width, nested struct, or
/// `len * sizeof(element)` for a fixed-size array.
fn field_size(
    ty: &Type,
    field: &str,
    structs: &HashMap<&str, &StructDecl>,
    consts: &HashMap<String, ConstValue>,
    visiting: &mut Vec<String>,
) -> Result<u64, SizeError> {
    match ty {
        Type::Primitive(p) => p
            .size_bytes()
            .map(|n| n as u64)
            .ok_or_else(|| SizeError::Unsized(field.to_string(), p.to_string())),
        Type::Struct(name) => {
            let inner = structs.get(name.as_str()).ok_or(SizeError::Unknown)?;
            size_rec(inner, structs, consts, visiting)
        }
        Type::Array { elem, size } => {
            let len = array_len(size, consts)
                .map_err(|msg| SizeError::Array(format!("field '{field}': {msg}")))?;
            let elem = field_size(elem, field, structs, consts, visiting)?;
            len.checked_mul(elem)
                .ok_or_else(|| SizeError::Array(format!("field '{field}': array size overflows")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_system;

    fn sys(src: &str) -> Fiducia {
        let mut s = parse_system(src).unwrap();
        s.filename = "test.fis".into();
        Fiducia {
            system: s,
            programs: Vec::new(),
        }
    }

    /// A project with one PD program, for program-local struct tests (#239).
    fn with_prog(fis: &str, fi: &str) -> Fiducia {
        let mut fiducia = sys(fis);
        let mut program = crate::parser::parse_program(fi).unwrap();
        program.filename = "pd1.fi".into();
        fiducia.programs.push(PdProgram {
            pd_name: "pd1".into(),
            program,
        });
        fiducia
    }

    #[test]
    fn sizes_and_consts_resolve() {
        let env = check_data(&sys(r#"
struct Packet { id: uint32; length: uint16; flag: uint8; }
struct Header { packet: Packet; kind: uint8; }
const RBD_COUNT: int = 64;
const RING_BYTES: int = RBD_COUNT * sizeof(Header);
"#))
        .unwrap();
        assert_eq!(env.struct_sizes["Packet"], 7);
        assert_eq!(env.struct_sizes["Header"], 8);
        assert_eq!(env.const_values["RING_BYTES"], ConstValue::Int(512));
    }

    #[test]
    fn unsized_field_rejected() {
        let err = check_data(&sys("struct A { n: int; }")).unwrap_err();
        assert!(err.0[0].to_string().contains("no fixed size"));
    }

    #[test]
    fn duplicate_field_rejected() {
        let err = check_data(&sys("struct A { x: uint8; x: uint8; }")).unwrap_err();
        assert!(err.0[0].to_string().contains("duplicate field"));
    }

    #[test]
    fn forward_const_reference_rejected() {
        let err = check_data(&sys("const A: int = B + 1;\nconst B: int = 2;")).unwrap_err();
        assert!(err.0[0].to_string().contains("not a declared constant"));
    }

    #[test]
    fn const_type_mismatch_rejected() {
        let err = check_data(&sys("const FLAG: bool = 42;")).unwrap_err();
        assert!(err.0[0]
            .to_string()
            .contains("does not match declared type"));
    }

    #[test]
    fn negation_checked_against_declared_width() {
        // -128 fits int8; -129 does not. Literals are unsigned; the
        // declared type bounds the folded (possibly negated) value.
        let ok = check_data(&sys("const MIN: int8 = -128;")).unwrap();
        assert_eq!(ok.const_values["MIN"], ConstValue::Int(-128));

        let err = check_data(&sys("const TOO_SMALL: int8 = -129;")).unwrap_err();
        assert!(err.0[0].to_string().contains("out of range for int8"));
    }

    #[test]
    fn unsigned_width_checked() {
        let err = check_data(&sys("const BIG: uint8 = 300;")).unwrap_err();
        assert!(err.0[0].to_string().contains("out of range for uint8"));

        let err = check_data(&sys("const NEG: uint = -1;")).unwrap_err();
        assert!(err.0[0].to_string().contains("out of range for uint"));
    }

    #[test]
    fn bool_const_ok() {
        let env = check_data(&sys("const ON: bool = true;")).unwrap();
        assert_eq!(env.const_values["ON"], ConstValue::Bool(true));
    }

    #[test]
    fn array_field_literal_size() {
        let env = check_data(&sys("struct Buf { tag: uint16; data: byte[4]; }")).unwrap();
        assert_eq!(env.struct_sizes["Buf"], 2 + 4);
    }

    #[test]
    fn array_field_const_size() {
        // Array length references a const declared earlier; a later const can
        // take `sizeof` of the array-bearing struct.
        let env = check_data(&sys(r#"
const PACKET_BUFFER_SIZE: int = 2 * 1024;
struct Packet { length: uint16; payload: byte[PACKET_BUFFER_SIZE]; }
const RING_BYTES: int = 4 * sizeof(Packet);
"#))
        .unwrap();
        assert_eq!(env.struct_sizes["Packet"], 2 + 2048);
        assert_eq!(env.const_values["RING_BYTES"], ConstValue::Int(4 * 2050));
    }

    #[test]
    fn array_of_struct_size() {
        let env = check_data(&sys(
            "struct Cell { v: uint32; }\nstruct Grid { cells: Cell[3]; }",
        ))
        .unwrap();
        assert_eq!(env.struct_sizes["Grid"], 3 * 4);
    }

    #[test]
    fn local_struct_sized_and_may_reference_system_struct() {
        let env = check_data(&with_prog(
            "struct Packet { id: uint32; }",
            "struct Rbd { flags: uint16; pkt: Packet; }",
        ))
        .unwrap();
        assert_eq!(env.local_struct_sizes["pd1"]["Rbd"], 2 + 4);
        assert!(!env.struct_sizes.contains_key("Rbd"));
    }

    #[test]
    fn local_array_length_may_reference_system_const() {
        let env = check_data(&with_prog(
            "const RBD_COUNT: int = 4;",
            "struct Ring { slots: uint32[RBD_COUNT]; }",
        ))
        .unwrap();
        assert_eq!(env.local_struct_sizes["pd1"]["Ring"], 4 * 4);
    }

    #[test]
    fn array_unknown_size_const_rejected() {
        let err = check_data(&sys("struct Buf { data: byte[NOPE]; }")).unwrap_err();
        assert!(err.0[0].to_string().contains("not a declared constant"));
    }
}
