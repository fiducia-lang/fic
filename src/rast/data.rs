//! Resolving the project's data layer, the `.fis`'s structs and consts, into
//! the environment it starts. It names nothing but itself: a struct's fields name primitives, structs and consts, a const
//! names other consts. Each struct is validated as it resolves, and once
//! they are in, none may contain itself.

use crate::ast::{self, Type};
use crate::base::{FfnId, MappingId, TypeRef, VarRef};
use crate::error::Diagnostic;

use super::env::{type_ref, Names};
use super::expr::{lower, Scope};
use super::system::{report, Fault};
use super::validation;
use super::{Const, Env, Field, Struct};

/// Resolve `system`'s structs and consts into `env`.
pub(super) fn resolve_data(
    system: &ast::System,
    names: &Names<'_>,
    env: &mut Env,
    errors: &mut Vec<Diagnostic>,
) {
    let file = system.filename.as_str();
    for s in &system.structs {
        report(validation::distinct_fields(s), file, errors);
        match structure(s, names) {
            Ok(s) => {
                env.structs.push(s);
            }
            Err(faults) => report(faults, file, errors),
        }
    }
    // The cycle walk follows struct ids, which are AST positions: only when
    // every struct resolved does each id index its own struct.
    if env.structs.len() == system.structs.len() {
        validation::recursive_structs(env, errors);
    }
    for c in &system.consts {
        if c.name.chars().any(|ch| ch.is_ascii_lowercase()) {
            errors.push(Diagnostic::warn_at(
                format!(
                    "constant '{}' should have an upper-case name: '{}'",
                    c.name,
                    c.name.to_ascii_uppercase()
                ),
                c.span.clone(),
                file,
            ));
        }
        let ty = type_ref(&c.ty, names);
        let value = lower(&c.value, &ConstScope(names, file), errors);
        match (ty, value) {
            (Ok(ty), Some(value)) => {
                env.consts.push(Const {
                    name: c.name.clone(),
                    ty,
                    value,
                    span: c.span.clone(),
                });
            }
            (Err(message), _) => {
                errors.push(Diagnostic::at(message, c.span.clone(), file));
            }
            (Ok(_), None) => {}
        }
    }
}

/// A struct; each field whose type does not resolve is reported at the
/// field.
fn structure(s: &ast::StructDecl, names: &Names<'_>) -> Result<Struct, Vec<Fault>> {
    let fields: Vec<_> = s
        .fields
        .iter()
        .map(|f| {
            let ty = type_ref(&f.ty, names).map_err(|m| (m, f.span.clone()))?;
            Ok(Field {
                name: f.name.clone(),
                ty,
                span: f.span.clone(),
            })
        })
        .collect();
    if fields.iter().any(Result::is_err) {
        return Err(fields.into_iter().filter_map(Result::err).collect());
    }
    let fields = fields.into_iter().flatten().collect();
    Ok(Struct {
        name: s.name.clone(),
        packed: s.packed,
        fields,
        span: s.span.clone(),
    })
}

/// A const's value sees the system consts and nothing else.
struct ConstScope<'a, 's>(&'a Names<'s>, &'a str);

impl Scope for ConstScope<'_, '_> {
    fn var(&self, name: &str) -> Option<VarRef> {
        self.0.consts.get(name).map(|&c| VarRef::Const(c))
    }
    fn mapping(&self, _: &str) -> Option<MappingId> {
        None
    }
    fn callee(&self, alias: &str, name: &str) -> Result<FfnId, String> {
        Err(format!("a constant cannot call '{alias}.{name}'"))
    }
    fn type_ref(&self, ty: &Type) -> Result<TypeRef, String> {
        type_ref(ty, self.0)
    }
    fn file(&self) -> &str {
        self.1
    }
    fn context(&self) -> &'static str {
        ""
    }
}
