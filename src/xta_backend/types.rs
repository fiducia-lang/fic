//! fic's types and values as UPPAAL declarations: a struct is a global
//! typedef of its fields but its arrays, a variable's type is `bool`, a
//! struct's name or `int` (UPPAAL has no widths), an array's length is on its
//! declarator, and a default fills every field.

use crate::ast::PrimitiveType;
use crate::base::StructId;
use crate::tast::{Field as StructField, ProgramView, Ty, TyEnv};
use crate::ty::value::ConstValue;

use super::xta::{
    ArrayDim, DeclId, Declarator, Expr, Field, FieldInit, GlobalDecl, Initializer, Type, TypeDef,
    TypeExpr, VarDecl, KEYWORDS,
};

/// `const int N = 5;` — a folded data-layer constant.
pub(super) fn const_decl(name: &str, value: &ConstValue) -> GlobalDecl {
    // The model's integers are UPPAAL's (`Expr::Int`); a fic value of any
    // width is one of them.
    let int = |n: i128| (Type::Int, Expr::Int(n));
    let (ty, init) = match *value {
        ConstValue::Int8(v) => int(v.into()),
        ConstValue::Int16(v) => int(v.into()),
        ConstValue::Int32(v) => int(v.into()),
        ConstValue::Int64(v) => int(v.into()),
        ConstValue::UInt8(v) => int(v.into()),
        ConstValue::UInt16(v) => int(v.into()),
        ConstValue::UInt32(v) => int(v.into()),
        ConstValue::UInt64(v) => int(v.into()),
        ConstValue::Bool(b) => (Type::Bool, Expr::Bool(b)),
    };
    GlobalDecl::Var(VarDecl::single(TypeExpr::constant(ty), name, Some(init)))
}

/// One Fiducia variable as a UPPAAL declaration. A template-local scalar
/// is `initialised` to its default (`int x = 0;`); an array (`int buf[16];`)
/// and a block-local declaration are not.
pub(super) fn var_decl(names: ProgramView<'_>, ty: &Ty, name: &str, initialised: bool) -> VarDecl {
    let array = array_dims(names.tenv, ty);
    let init = if initialised && array.is_empty() {
        Some(uppaal_default(names.tenv, ty))
    } else {
        None
    };
    VarDecl {
        ty: TypeExpr::plain(uppaal_type(names.tenv, ty)),
        ids: vec![DeclId {
            decl: Declarator {
                name: name.to_owned(),
                array,
            },
            init,
        }],
    }
}

/// The UPPAAL scalar type of a Fiducia type: `bool`, a struct's typedef,
/// else `int` — UPPAAL has no widths. An array's dimension belongs to the
/// declarator (`array_dims`), so its element type is the scalar here.
pub(super) fn uppaal_type(tenv: &TyEnv, t: &Ty) -> Type {
    match t {
        Ty::Prim(PrimitiveType::Bool) => Type::Bool,
        Ty::Prim(_) | Ty::Addr(_) => Type::Int,
        Ty::Struct(id) => Type::Named(typedef_name(tenv, *id)),
        Ty::Array { elem, .. } => uppaal_type(tenv, elem),
    }
}

/// A struct's typedef name: its own, `_t` appended when that is one of
/// UTAP's keywords.
pub(super) fn typedef_name(tenv: &TyEnv, id: StructId) -> String {
    let name = &tenv.structs[id].name;
    if KEYWORDS.contains(&name.as_str()) {
        format!("{name}_t")
    } else {
        name.clone()
    }
}

/// `typedef struct { … } Name;` for one Fiducia struct, a field per field.
/// The fields of struct `id` the model keeps: not an array, whose contents a
/// program cannot index, so they never reach a guard; a frame's bytes stay
/// in the C.
fn modelled_fields(tenv: &TyEnv, id: StructId) -> impl Iterator<Item = &StructField> {
    tenv.structs[id]
        .fields
        .iter()
        .filter(|f| !matches!(f.ty, Ty::Array { .. }))
}

pub(super) fn struct_typedef(tenv: &TyEnv, id: StructId) -> GlobalDecl {
    let fields = modelled_fields(tenv, id)
        .map(|f| Field {
            ty: TypeExpr::plain(uppaal_type(tenv, &f.ty)),
            ids: vec![Declarator {
                name: f.name.clone(),
                array: array_dims(tenv, &f.ty),
            }],
        })
        .collect();
    GlobalDecl::Type(TypeDef {
        ty: TypeExpr::plain(Type::Struct(fields)),
        ids: vec![Declarator::scalar(typedef_name(tenv, id))],
    })
}

/// The structs in an order UPPAAL declares them in: each after the structs
/// its fields are of, else in declaration order. Layouts are acyclic, so
/// the walk ends.
pub(super) fn struct_order(tenv: &TyEnv) -> Vec<StructId> {
    fn visit(tenv: &TyEnv, id: StructId, done: &mut Vec<StructId>) {
        if done.contains(&id) {
            return;
        }
        for f in &tenv.structs[id].fields {
            if let Some(dep) = struct_of(&f.ty) {
                visit(tenv, dep, done);
            }
        }
        done.push(id);
    }
    let mut done = Vec::with_capacity(tenv.structs.len());
    for (id, _) in tenv.structs.iter_enumerated() {
        visit(tenv, id, &mut done);
    }
    done
}

/// The struct a type is, or is an array of.
fn struct_of(t: &Ty) -> Option<StructId> {
    match t {
        Ty::Struct(id) => Some(*id),
        Ty::Array { elem, .. } => struct_of(elem),
        Ty::Prim(_) | Ty::Addr(_) => None,
    }
}

/// The declarator's array dimensions, empty for a scalar: the length as
/// written, a const by its name. `byte buf[16]` in Fiducia becomes
/// `int buf[16];` in UPPAAL.
fn array_dims(tenv: &TyEnv, t: &Ty) -> Vec<ArrayDim> {
    match t {
        Ty::Array { len, .. } => vec![ArrayDim::Size(match len.written {
            Some(c) => Expr::ident(&tenv.consts[c].name),
            None => Expr::Int(i128::from(len.len)),
        })],
        _ => Vec::new(),
    }
}

/// Default initialiser for a Fiducia type when emitting a UPPAAL
/// global / template-local variable. `bool` → `false`; a struct → a brace
/// list of its fields' defaults, in order; an array → a brace list of its
/// length; everything else → `0`.
fn uppaal_default(tenv: &TyEnv, t: &Ty) -> Initializer {
    let list = |values: Vec<Initializer>| {
        Initializer::List(
            values
                .into_iter()
                .map(|value| FieldInit { name: None, value })
                .collect(),
        )
    };
    match t {
        Ty::Prim(PrimitiveType::Bool) => Initializer::Expr(Expr::Bool(false)),
        Ty::Prim(_) | Ty::Addr(_) => Initializer::Expr(Expr::Int(0)),
        Ty::Struct(id) => list(
            modelled_fields(tenv, *id)
                .map(|f| uppaal_default(tenv, &f.ty))
                .collect(),
        ),
        Ty::Array { elem, len } => {
            let n = usize::try_from(len.len).unwrap_or_default();
            list(vec![uppaal_default(tenv, elem); n])
        }
    }
}
