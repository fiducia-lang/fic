//! Expressions, typed: every node carries its type, a field is its index
//! and offset in the struct, `sizeof` its value.
//!
//! Typing is bidirectional: a form with a type of its own (a variable, an
//! operator, a field, a call) is typed and then checked against what its
//! context expects ([`expr`], then [`check`]); a literal takes the
//! expected type, `sizeof(T)` an expected unsigned type it fits, `uint`
//! otherwise. Widths are strict, `int` being `int64`. The operators'
//! rules are `ops.rs`, the statements' `body.rs`.

use std::ops::Range;

use serde::Serialize;

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::base::{ChanId, Endpoint, FfnId, MappingId, VarRef};
use crate::error::Diagnostic;
use crate::rast;

use super::ops::{binary, unary};
use super::scope::Scope;
use super::ty::{lower, size_of, Ty};

/// An expression.
#[derive(Debug, Clone, Serialize)]
pub struct Expr {
    /// What it is.
    pub kind: ExprKind,
    /// Its type.
    pub ty: Ty,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// The expression forms.
#[derive(Debug, Clone, Serialize)]
pub enum ExprKind {
    /// A literal, of the node's type.
    Lit(Lit),
    /// A variable or const.
    Var(VarRef),
    /// `m.vaddr`: a mapping's virtual address, `Addr(its region)`.
    Vaddr(MappingId),
    /// `m.paddr`: the physical address of a mapping's region, `Address`.
    Paddr(MappingId),
    /// `c.ready`: buffered channel `c`'s ring holds a value, `bool`, read by
    /// its receiver (`rast::ExprKind::Ready`).
    Ready(ChanId),
    /// `alias.f(args)` with a value: `ret` is the node's type.
    Call(Call),
    /// `expr as T`: the value in another integer type, with Rust's
    /// semantics (widening lossless, narrowing modulo 2ⁿ).
    Cast {
        /// The value converted.
        expr: Box<Expr>,
        /// The type it becomes.
        ty: Ty,
    },
    /// `sizeof(T)`, folded.
    Sizeof {
        /// The type measured.
        ty: Ty,
        /// Its size in bytes.
        size: u64,
    },
    /// `-e`, `!e`, `~e`.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// Operand.
        operand: Box<Expr>,
    },
    /// `lhs op rhs`.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// Left-hand side.
        lhs: Box<Expr>,
        /// Right-hand side.
        rhs: Box<Expr>,
    },
    /// `base.f` on a struct value.
    Field {
        /// The struct value.
        base: Box<Expr>,
        /// The field's index in the struct's `fields`.
        field: u32,
        /// The field's byte offset in the struct.
        offset: u64,
    },
}

/// `alias.f(args)`.
#[derive(Debug, Clone, Serialize)]
pub struct Call {
    /// What is called.
    pub callee: FfnId,
    /// Arguments, in order.
    pub args: Vec<Expr>,
    /// The result type; `None` for a call in statement position of a
    /// procedure, or of a function fic has no signature for.
    pub ret: Option<Ty>,
    /// Byte span of the call.
    pub span: Range<usize>,
}

/// Check that `c.ready` may be read here: `c` has a ring and this program
/// is its receiver.
fn ready(
    c: ChanId,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<ChanId> {
    let ch = &cx.typed().chans[c];
    let pd = &cx.env.pds[cx.pd()].name;
    let why = if ch.buffer.is_none() {
        format!("channel '{}' has no ring to be ready", ch.name)
    } else if !matches!(ch.end(cx.pd()), Some((Endpoint::Receiver, _))) {
        format!(
            "'{pd}' does not receive on channel '{}': only its receiver reads '{}.ready'",
            ch.name, ch.name
        )
    } else {
        return Some(c);
    };
    cx.fail(errors, &why, span);
    None
}

/// Type `e`, which must have type `expect` when one is given: a literal
/// takes an integer expectation, `sizeof` an unsigned one; every other
/// form is typed on its own and then checked. An error is reported once,
/// and the expression is then `None`.
pub(super) fn expr(
    e: &rast::Expr,
    expect: Option<&Ty>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Expr> {
    use rast::ExprKind as K;
    let (kind, ty) = match &e.kind {
        K::Lit(Lit::Int(v)) => (
            ExprKind::Lit(Lit::Int(*v)),
            integer(*v, expect, &e.span, cx, errors)?,
        ),
        K::Lit(Lit::Hex(v)) => (
            ExprKind::Lit(Lit::Hex(*v)),
            hex(*v, expect, &e.span, cx, errors)?,
        ),
        K::Lit(Lit::Bool(b)) => (ExprKind::Lit(Lit::Bool(*b)), Ty::BOOL),
        K::Var(v) => match cx.var(*v) {
            Ok(ty) => (ExprKind::Var(*v), ty.clone()),
            Err(m) => {
                cx.fail(errors, &m, &e.span);
                return None;
            }
        },
        K::Vaddr(m) => {
            let region = cx.env.mappings[*m].region;
            (ExprKind::Vaddr(*m), Ty::Addr(Some(region)))
        }
        K::Paddr(m) => (ExprKind::Paddr(*m), Ty::Addr(None)),
        K::Ready(c) => (ExprKind::Ready(ready(*c, &e.span, cx, errors)?), Ty::BOOL),
        K::Sizeof(t) => {
            let size = size_of(t, cx.values, cx.env, &|id| cx.struct_size(id));
            let (size, ty) = match (size, lower(t, cx.values, cx.env)) {
                (Ok(size), Ok(ty)) => (size, ty),
                (Err(m), _) | (_, Err(m)) => {
                    cx.fail(errors, &m, &e.span);
                    return None;
                }
            };
            (
                ExprKind::Sizeof { ty, size },
                unsigned(size, expect, &e.span, cx, errors)?,
            )
        }
        K::Cast { expr: inner, ty } => {
            let target = match lower(ty, cx.values, cx.env) {
                Ok(t) => t,
                Err(m) => {
                    cx.fail(errors, &m, &e.span);
                    return None;
                }
            };
            if target.integer().is_none() && target != Ty::Addr(None) {
                cx.fail(
                    errors,
                    &format!("cannot cast to '{}'", cx.show(&target)),
                    &e.span,
                );
                return None;
            }
            let inner = expr(inner, None, cx, errors)?;
            if inner.ty.integer().is_none() && !matches!(inner.ty, Ty::Addr(_)) {
                cx.fail(
                    errors,
                    &format!("cannot cast a value of type '{}'", cx.show(&inner.ty)),
                    &e.span,
                );
                return None;
            }
            (
                ExprKind::Cast {
                    expr: Box::new(inner),
                    ty: target.clone(),
                },
                target,
            )
        }
        K::Unary { op, operand } => unary(*op, operand, expect, &e.span, cx, errors)?,
        K::Binary { op, lhs, rhs } => binary(*op, lhs, rhs, expect, &e.span, cx, errors)?,
        K::Field { base, name } => field(base, name, &e.span, cx, errors)?,
        K::Call { callee, args } => {
            let call = call(*callee, args, true, &e.span, cx, errors)?;
            let ty = call
                .ret
                .clone()
                .expect("a call in value position has a value");
            (ExprKind::Call(call), ty)
        }
    };
    check(kind, ty, expect, &e.span, cx, errors)
}

/// The node, once its type meets the expectation: `ty <: expect`.
fn check(
    kind: ExprKind,
    ty: Ty,
    expect: Option<&Ty>,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Expr> {
    if let Some(x) = expect {
        if !ty.is_subtype(x) {
            cx.fail(
                errors,
                &format!("expected '{}', found '{}'", cx.show(x), cx.show(&ty)),
                span,
            );
            return None;
        }
    }
    Some(Expr {
        kind,
        ty,
        span: span.clone(),
    })
}

/// The type of `sizeof`, an unsigned numeral: the expected unsigned
/// integer type, which the value must fit, `uint64` otherwise.
fn unsigned(
    v: u64,
    expect: Option<&Ty>,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    let ty = match expect {
        Some(t) if t.integer().is_some_and(|p| !p.is_signed()) => t.clone(),
        _ => Ty::UINT,
    };
    match ty.fits_u64(v, cx.env) {
        Ok(()) => Some(ty),
        Err(m) => {
            cx.fail(errors, &m, span);
            None
        }
    }
}

/// How much type `e` has of its own, for which side of an operator is
/// typed first: a form with its type (2), `sizeof` (1: `uint` unless an
/// unsigned type is expected), a literal (0).
pub(super) fn rank(e: &rast::Expr) -> u8 {
    use rast::ExprKind as K;
    match &e.kind {
        K::Lit(Lit::Int(_) | Lit::Hex(_)) => 0,
        K::Sizeof(_) => 1,
        _ => 2,
    }
}

/// The type a literal takes: the expected integer or address type, `int64`
/// otherwise.
fn literal_type(expect: Option<&Ty>) -> Ty {
    match expect {
        Some(t) if t.integer().is_some() || matches!(t, Ty::Addr(_)) => t.clone(),
        _ => Ty::INT,
    }
}

/// The type of a decimal literal, which must fit it.
pub(super) fn integer(
    v: i64,
    expect: Option<&Ty>,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    let ty = literal_type(expect);
    match ty.fits_i64(v, cx.env) {
        Ok(()) => Some(ty),
        Err(m) => {
            cx.fail(errors, &m, span);
            None
        }
    }
}

/// The type of a hex literal, which must fit it.
fn hex(
    v: u64,
    expect: Option<&Ty>,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    let ty = literal_type(expect);
    match ty.fits_u64(v, cx.env) {
        Ok(()) => Some(ty),
        Err(m) => {
            cx.fail(errors, &m, span);
            None
        }
    }
}

fn field(
    base: &rast::Expr,
    name: &str,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<(ExprKind, Ty)> {
    let base = expr(base, None, cx, errors)?;
    let Ty::Struct(r) = base.ty else {
        cx.fail(
            errors,
            &format!(
                "'.{name}' on a value of type '{}', not a struct",
                cx.show(&base.ty)
            ),
            span,
        );
        return None;
    };
    let s = match cx.struct_of(r) {
        Ok(s) => s,
        Err(m) => {
            cx.fail(errors, &m, span);
            return None;
        }
    };
    let Some(index) = s.fields.iter().position(|f| f.name == name) else {
        cx.fail(
            errors,
            &format!("struct '{}' has no field '{name}'", s.name),
            span,
        );
        return None;
    };
    let f = &s.fields[index];
    Some((
        ExprKind::Field {
            base: Box::new(base),
            field: u32::try_from(index).expect("fewer than 2^32 fields"),
            offset: f.offset,
        },
        f.ty.clone(),
    ))
}

/// Type a call against its function's signature: the arity, each argument
/// by its parameter's type, and a value when `value` (a procedure has
/// none); no call is typed by what its context expects.
pub(super) fn call(
    callee: FfnId,
    args: &[rast::Expr],
    value: bool,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Call> {
    let name = cx.callee_name(callee);
    let sig = cx.signature(callee);
    let arity = if sig.variadic {
        args.len() >= sig.params.len()
    } else {
        args.len() == sig.params.len()
    };
    if !arity {
        cx.fail(
            errors,
            &format!(
                "'{name}' takes {} argument(s), found {}",
                sig.params.len(),
                args.len()
            ),
            span,
        );
        return None;
    }
    if value && sig.ret.is_none() {
        cx.fail(errors, &format!("'{name}' returns no value"), span);
        return None;
    }
    let mut typed = Vec::with_capacity(args.len());
    let mut ok = true;
    for (i, a) in args.iter().enumerate() {
        // A variadic call's extra arguments are typed on their own.
        let param = sig.params.get(i);
        let at = Scope {
            context: format!("{}argument {} of '{name}': ", cx.base, i + 1),
            ..cx.clone()
        };
        match expr(a, param, &at, errors) {
            Some(a) => typed.push(a),
            None => ok = false,
        }
    }
    if !ok {
        return None;
    }
    Some(Call {
        callee,
        args: typed,
        ret: sig.ret.clone(),
        span: span.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PrimitiveType;
    use crate::base::{EventId, Idx, LocalVarId, MrId, PdId};
    use crate::tast::env::{built, built_with};
    use crate::tast::Stmt;

    const FIS: &str = "struct Slot { len: uint16; seq: uint32; }
        const N: int = 4;
        MemoryRegion ring(0x1000);
        ProtectionDomain a(1);";

    /// Program `a` with locals of every kind and `rest` after them.
    fn src(rest: &str) -> String {
        format!(
            "Mapping m(ring, \"rw\");
             i: int; u: uint8; w: uint32; q: uint64; b: bool; s: Slot; p: Address;
             {rest}"
        )
    }

    /// The rhs of the first assignment of event `e = <rhs>;` to `target`.
    fn rhs(target: &str, value: &str) -> Expr {
        let body = format!("evt e: {target} = {value};");
        let (tast, _) = built(FIS, &[("a", &src(&body))]).expect("types");
        let event = &tast.bodies[PdId::new(0)].events[EventId::new(0)];
        let Stmt::Assign { rhs, .. } = &event.body[0] else {
            panic!("an assignment");
        };
        rhs.clone()
    }

    /// The diagnostics of `rest`'s body.
    fn errors(rest: &str) -> Vec<String> {
        built(FIS, &[("a", &src(rest))])
            .expect_err("rejected")
            .0
            .iter()
            .map(|d| d.message().to_owned())
            .collect()
    }

    fn rejects(rest: &str, needle: &str) {
        let e = errors(rest);
        assert!(
            e.iter().any(|m| m.contains(needle)),
            "missing {needle:?} in {e:?}"
        );
    }

    #[test]
    fn a_literal_takes_the_expected_type_and_must_fit_it() {
        assert_eq!(rhs("u", "200").ty, Ty::Prim(PrimitiveType::UInt8));
        assert_eq!(rhs("p", "0x4000_0000").ty, Ty::Addr(None));
        rejects(
            "evt e: u = 300;",
            "event 'e': assignment to 'u': value 300 is out of range for uint8 (0..=255)",
        );
        rejects(
            "evt e: b = 1;",
            "event 'e': assignment to 'b': expected 'bool', found 'int64'",
        );
        rejects("evt e: s = 0;", "expected 'Slot', found 'int64'");
    }

    #[test]
    fn widths_are_strict() {
        rejects(
            "evt e: i = w;",
            "assignment to 'i': expected 'int64', found 'uint32'",
        );
        rejects("evt e: w = u;", "expected 'uint32', found 'uint8'");
        assert_eq!(rhs("i", "N").ty, Ty::Prim(PrimitiveType::Int64));
    }

    #[test]
    fn an_operand_takes_the_other_sides_type() {
        // `w + 1`: the literal takes uint32; `1 + w` the same, from the right.
        let e = rhs("w", "w + 1");
        assert_eq!(e.ty, Ty::Prim(PrimitiveType::UInt32));
        let ExprKind::Binary { rhs: one, .. } = &e.kind else {
            panic!("binary");
        };
        assert_eq!(one.ty, Ty::Prim(PrimitiveType::UInt32));
        assert_eq!(rhs("w", "1 + w").ty, Ty::Prim(PrimitiveType::UInt32));
        // Comparisons are bool, typed by their operands.
        assert_eq!(rhs("b", "w == 2").ty, Ty::BOOL);
        assert_eq!(rhs("b", "i < N && !b").ty, Ty::BOOL);
        rejects(
            "evt e: b = 2 + 2 == true;",
            "expected 'int64', found 'bool'",
        );
        // The expected type reaches the self-typed left operand first.
        rejects(
            "evt e: i = w + i;",
            "assignment to 'i': expected 'int64', found 'uint32'",
        );
        rejects("evt e: b = b + b;", "'+' is not defined on 'bool'");
        // A constant part of a body expression folds in its type.
        rejects(
            "evt e: u = u + (200 + 100);",
            "event 'e': assignment to 'u': '+' overflows uint8: 200 + 100",
        );
        assert_eq!(
            rhs("u", "u + (200 + 55)").ty,
            Ty::Prim(PrimitiveType::UInt8)
        );
        rejects("evt e: b = b < b;", "'<' is not defined on 'bool'");
        rejects("evt e: b = s == s;", "cannot compare values of type 'Slot'");
        rejects("evt e: b = i && b;", "expected 'bool', found 'int64'");
    }

    /// `e as T`: the operand on its own, the result the target type; the
    /// target an integer or an address; a constant converts as Rust's `as`.
    #[test]
    fn a_cast_is_explicit_and_typed_by_its_target() {
        assert_eq!(rhs("w", "q as uint32").ty, Ty::Prim(PrimitiveType::UInt32));
        assert_eq!(rhs("i", "w as int").ty, Ty::INT);
        assert_eq!(rhs("q", "p as uint").ty, Ty::UINT);
        assert_eq!(rhs("p", "q as Address").ty, Ty::Addr(None));
        // The offset of an address, written out.
        assert_eq!(
            rhs("p", "m.vaddr + w as uint").ty,
            Ty::Addr(Some(MrId::new(0)))
        );
        // A narrowing constant cast is no overflow: the event builds.
        let (tast, _) =
            built(FIS, &[("a", &src("evt e: i = 255 as int8 as int;"))]).expect("types");
        let e = &tast.bodies[PdId::new(0)].events[EventId::new(0)];
        assert_eq!(e.body.len(), 1);
        // `300` is an int64 on its own; the cast types it as uint8.
        assert_eq!(rhs("u", "300 as uint8").ty, Ty::Prim(PrimitiveType::UInt8));
        rejects(
            "evt e: q = s as uint;",
            "cannot cast a value of type 'Slot'",
        );
        rejects("evt e: b = i as bool;", "cannot cast to 'bool'");
        rejects("evt e: i = q as Slot;", "cannot cast to 'Slot'");
        rejects("evt e: i = w as uint;", "expected 'int64', found 'uint64'");
    }

    #[test]
    fn unary_operators_need_their_kind_of_operand() {
        assert_eq!(rhs("i", "-i").ty, Ty::Prim(PrimitiveType::Int64));
        // `-5` reaches the typing as one literal (`rast` folds the sign).
        assert!(matches!(rhs("i", "-5").kind, ExprKind::Lit(Lit::Int(-5))));
        assert_eq!(rhs("u", "-0").ty, Ty::Prim(PrimitiveType::UInt8));
        assert_eq!(rhs("u", "~u").ty, Ty::Prim(PrimitiveType::UInt8));
        assert_eq!(rhs("b", "!b").ty, Ty::BOOL);
        rejects(
            "evt e: u = -u;",
            "'-' is not defined on unsigned type 'uint8'",
        );
        rejects("evt e: b = ~b;", "'~' is not defined on 'bool'");
        rejects("evt e: b = !i;", "'!' is not defined on 'int64'");
    }

    #[test]
    fn a_field_is_its_index_and_offset() {
        let e = rhs("w", "s.seq");
        assert_eq!(e.ty, Ty::Prim(PrimitiveType::UInt32));
        let ExprKind::Field { field, offset, .. } = e.kind else {
            panic!("a field");
        };
        assert_eq!((field, offset), (1, 4), "seq at uint32's alignment");
        rejects("evt e: w = s.nope;", "struct 'Slot' has no field 'nope'");
        rejects(
            "evt e: w = w.seq;",
            "'.seq' on a value of type 'uint32', not a struct",
        );
    }

    #[test]
    fn addresses_and_sizes() {
        assert_eq!(rhs("p", "m.vaddr").ty, Ty::Addr(Some(MrId::new(0))));
        assert_eq!(rhs("p", "m.paddr").ty, Ty::Addr(None));
        assert_eq!(rhs("p", "m.vaddr + 8").ty, Ty::Addr(Some(MrId::new(0))));
        // An address's offset is 64-bit, `int` or `uint`: no widening.
        assert_eq!(rhs("p", "m.vaddr + q").ty, Ty::Addr(Some(MrId::new(0))));
        assert_eq!(rhs("p", "m.vaddr - i").ty, Ty::Addr(Some(MrId::new(0))));
        rejects(
            "evt e: p = m.vaddr + w;",
            "'+' is not defined on 'Addr(ring)' and 'uint32'",
        );
        // An address compares with any address, a literal included; the
        // address is the left operand of its arithmetic.
        assert_eq!(rhs("b", "m.vaddr == 0x1000").ty, Ty::BOOL);
        assert_eq!(rhs("b", "0x1000 < m.vaddr").ty, Ty::BOOL);
        rejects(
            "evt e: p = 8 + m.vaddr;",
            "'+' is not defined on 'int64' and 'Addr(ring)'",
        );
        // A `uint64` literal takes the type's full range.
        assert_eq!(
            rhs("q", "0xFFFF_FFFF_FFFF_FFFF").ty,
            Ty::Prim(PrimitiveType::UInt64)
        );
        rejects(
            "evt e: i = 0xFFFF_FFFF_FFFF_FFFF;",
            "value 18446744073709551615 is out of range for int64",
        );
        // `sizeof` is an unsigned numeral: an expected unsigned type it
        // fits, `uint64` otherwise, never signed.
        let e = rhs("w", "sizeof(Slot)");
        assert_eq!(e.ty, Ty::Prim(PrimitiveType::UInt32));
        assert!(matches!(e.kind, ExprKind::Sizeof { size: 8, .. }));
        assert_eq!(rhs("q", "sizeof(Slot)").ty, Ty::UINT);
        assert_eq!(rhs("b", "sizeof(Slot) < 8").ty, Ty::BOOL);
        rejects(
            "evt e: i = sizeof(Slot);",
            "expected 'int64', found 'uint64'",
        );
        rejects(
            "evt e: q = -sizeof(Slot);",
            "'-' is not defined on unsigned type 'uint64'",
        );
        rejects("evt e: i = sizeof(int);", "'int' has no fixed size");
        rejects(
            "evt e: w = m.vaddr;",
            "expected 'uint32', found 'Addr(ring)'",
        );
    }

    #[test]
    fn a_call_is_typed_by_its_signature() {
        let pnk = "export fun 1 inc(1 r) { return r + 1; }\n";
        let ok = |body: &str| {
            built_with(
                FIS,
                &[("a", &format!("import \"io.pnk\" as io;\n{}", src(body)))],
                "io.pnk",
                pnk,
            )
        };
        let (tast, _) = ok("g: uint; evt e: g = io.inc(g);").expect("types");
        let event = &tast.bodies[PdId::new(0)].events[EventId::new(0)];
        let Stmt::Assign { rhs, .. } = &event.body[0] else {
            panic!("an assignment");
        };
        assert_eq!(rhs.ty, Ty::Prim(PrimitiveType::UInt64));
        let messages = |body: &str| -> Vec<String> {
            ok(body)
                .expect_err("rejected")
                .0
                .iter()
                .map(|d| d.message().to_owned())
                .collect()
        };
        let e = messages("evt e: i = io.inc(i);");
        assert!(
            e.iter()
                .any(|m| m == "event 'e': argument 1 of 'inc': expected 'uint64', found 'int64'"),
            "{e:?}"
        );
        let e = messages("g: uint; evt e: g = io.inc(g, g);");
        assert!(
            e.iter()
                .any(|m| m.contains("'inc' takes 1 argument(s), found 2")),
            "{e:?}"
        );
        assert_eq!(tast.tenv.locals[PdId::new(0)][LocalVarId::new(7)].name, "g");
    }

    #[test]
    fn a_procedure_has_no_value_but_may_be_a_statement() {
        let header = "void poke(int v);\n";
        let ok = |body: &str| {
            built_with(
                FIS,
                &[("a", &format!("import \"x.h\" as x;\n{}", src(body)))],
                "x.h",
                header,
            )
        };
        let (tast, _) = ok("v: int32; evt e: x.poke(v);").expect("a statement call types");
        let Stmt::Call(call) = &tast.bodies[PdId::new(0)].events[EventId::new(0)].body[0] else {
            panic!("a call");
        };
        assert_eq!(call.ret, None);
        let e = ok("v: int32; evt e: v = x.poke(v);").expect_err("no value");
        assert!(e.to_string().contains("'poke' returns no value"), "{e}");
    }

    /// A called function's signature fic cannot express stops the build,
    /// reported at the call; nothing is typed by guess. An uncalled one is
    /// no error.
    #[test]
    fn an_inexpressible_signature_is_an_error_when_called() {
        let header = "float scale(int v, float by);\nfloat ratio(void);\nint ok(int v);\n";
        let ok = |body: &str| {
            built_with(
                FIS,
                &[("a", &format!("import \"x.h\" as x;\n{}", src(body)))],
                "x.h",
                header,
            )
        };
        let e = ok("v: int32; evt e: x.scale(v, v);").expect_err("inexpressible");
        assert!(
            e.to_string().contains(
                "'x.scale' has a type fic cannot express: parameter 2 ('by') has type 'float', which has no fic type"
            ),
            "{e}"
        );
        let e = ok("v: int32; evt e: v = x.ratio();").expect_err("inexpressible");
        assert!(
            e.to_string().contains(
                "'x.ratio' has a type fic cannot express: it returns 'float', which has no fic type"
            ),
            "{e}"
        );
        assert_eq!(e.0[0].filename(), Some("a.fi"));
        ok("v: int32; evt e: v = x.ok(v);").expect("the uncalled float functions are no error");
    }
}
