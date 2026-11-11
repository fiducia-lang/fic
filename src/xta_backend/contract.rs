//! The contracts of the foreign functions a PD calls, as XTA: each
//! contracted function a declared UPPAAL function, `requires` as `assert`s
//! and the deterministic `ensures` as its `return`, and a ranged result a
//! choice of the firing edge. The one place a contract becomes XTA.

use crate::foreign::contract::{BinOp as TermBinOp, FnContract, Term, UnaryOp as TermUnOp};

use super::xta::{BinOp, Expr, FnDecl, Param, Stmt, Type, TypeExpr, UnOp};

/// One template-local UPPAAL function for a contracted export: each `requires`
/// clause an `assert` (one each, so a violation's `file:line` names the
/// clause), then the deterministic `ensures` as the `return`; `void` when
/// there is none and the function is called only for its `assert`s. A
/// `Term::Param` prints as its own name, which is the function's formal
/// parameter — no call-site substitution. It is named [`ffi_name`].
pub(super) fn pancake_function(contract: &FnContract) -> FnDecl {
    let params = contract
        .params
        .iter()
        .map(|p| Param::value(TypeExpr::plain(Type::Int), p))
        .collect();
    let mut body: Vec<Stmt> = contract
        .requires
        .iter()
        .map(|clause| Stmt::Assert(term(clause)))
        .collect();
    let ret = match &contract.retval {
        Some(e) => {
            body.push(Stmt::Return(Some(term(e))));
            Type::Int
        }
        None => Type::Void,
    };
    FnDecl {
        ret: TypeExpr::plain(ret),
        name: ffi_name(&contract.name),
        params,
        body_vars: Vec::new(),
        body,
    }
}

/// The model's name for the foreign function `name`: `ffi_<name>`, apart
/// from the event functions, which take their events' names.
pub(super) fn ffi_name(name: &str) -> String {
    format!("ffi_{name}")
}

/// A contract term as an XTA expression — the one place a contract becomes
/// UPPAAL syntax.
fn term(t: &Term) -> Expr {
    term_with(t, "retval")
}

/// [`term`], the return value named `result`.
pub(super) fn term_with(t: &Term, result: &str) -> Expr {
    let sub = |t| term_with(t, result);
    match t {
        Term::Int(n) => Expr::Int(*n),
        Term::Bool(b) => Expr::Bool(*b),
        Term::Param(name) => Expr::ident(name),
        Term::RetVal => Expr::ident(result),
        Term::Field { base, name } => Expr::Field {
            base: Box::new(sub(base)),
            name: name.clone(),
        },
        Term::Old(inner) => sub(inner),
        Term::Unary { op, operand } => Expr::unary((*op).into(), sub(operand)),
        Term::Binary { op, lhs, rhs } => Expr::binary((*op).into(), sub(lhs), sub(rhs)),
        Term::Ternary { cond, then, els } => Expr::Ternary {
            cond: Box::new(sub(cond)),
            then: Box::new(sub(then)),
            els: Box::new(sub(els)),
        },
    }
}

/// `t` at a call: each parameter its argument.
pub(super) fn term_args(t: &Term, args: &[(&str, Expr)]) -> Expr {
    let sub = |t| term_args(t, args);
    match t {
        Term::Param(name) => args
            .iter()
            .find(|(p, _)| p == name)
            .map_or_else(|| Expr::ident(name), |(_, a)| a.clone()),
        Term::Old(inner) => sub(inner),
        Term::Unary { op, operand } => Expr::unary((*op).into(), sub(operand)),
        Term::Binary { op, lhs, rhs } => Expr::binary((*op).into(), sub(lhs), sub(rhs)),
        Term::Ternary { cond, then, els } => Expr::Ternary {
            cond: Box::new(sub(cond)),
            then: Box::new(sub(then)),
            els: Box::new(sub(els)),
        },
        t => term(t),
    }
}

/// The `k`-th result an event's edge chooses: its function's parameter.
pub(super) fn chosen(k: usize) -> String {
    format!("fic_r{k}")
}

/// A result the edge firing an event chooses, for a call whose contract
/// bounds its return to an interval: `name : int[lo, hi]`, constrained by
/// the `ensures`.
pub(super) struct Choice {
    /// The edge's `select` binding, and the event function's parameter.
    pub(super) name: String,
    /// The interval.
    pub(super) range: (i128, i128),
    /// The `ensures` over the return value, `name` for it.
    pub(super) guard: Vec<String>,
}

impl From<TermUnOp> for UnOp {
    fn from(op: TermUnOp) -> Self {
        match op {
            TermUnOp::Not => UnOp::Not,
            TermUnOp::Neg => UnOp::Neg,
        }
    }
}

impl From<TermBinOp> for BinOp {
    fn from(op: TermBinOp) -> Self {
        match op {
            TermBinOp::Add => BinOp::Add,
            TermBinOp::Sub => BinOp::Sub,
            TermBinOp::Mul => BinOp::Mul,
            TermBinOp::Div => BinOp::Div,
            TermBinOp::Mod => BinOp::Mod,
            TermBinOp::Eq => BinOp::Eq,
            TermBinOp::Ne => BinOp::Ne,
            TermBinOp::Lt => BinOp::Lt,
            TermBinOp::Le => BinOp::Le,
            TermBinOp::Gt => BinOp::Gt,
            TermBinOp::Ge => BinOp::Ge,
            TermBinOp::And => BinOp::And,
            TermBinOp::Or => BinOp::Or,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use crate::ast::RawAst;
    use crate::ccfg::build as build_ccfg;
    use crate::foreign::contract::ContractTable;
    use crate::foreign::extract;
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::frontend::{data_layer, front_end};
    use crate::parser::parse_foreign;
    use crate::rast::env::ast_of;
    use crate::xta_backend::model::transpile;
    use crate::xta_backend::xta::ProcLocalDecl;
    use crate::xta_backend::xta::Template;

    /// A system with one written program, that of `pd`; the other
    /// protection domains run nothing.
    fn project(fis: &str, pd: &str, fi: &str) -> RawAst {
        ast_of(fis, &[(pd, fi)])
    }

    /// A template's declarations as one block of text, for assertions to match
    /// against.
    fn decl_text(decls: &[ProcLocalDecl]) -> String {
        decls
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The demo's Pancake module, with its contracts.
    const SOURCE: &str = "\
export fun 1 say_ping() { @dbg(0, 0, 0, 1); return 0; }
export fun 1 tally(1 r) {
    /@ requires 0 <= r && r < ROUNDS @/
    /@ ensures retval == r + 1 @/
    return r + 1;
}
export fun 1 keep_playing(1 r) {
    /@ requires 0 <= r @/
    /@ ensures retval == (r < ROUNDS ? 1 : 0) @/
    return r < ROUNDS;
}
";

    /// The store holding `pingpong.pnk`, read by the Pancake reader.
    fn pancake_module() -> ForeignModules {
        let mut foreign = ForeignModules::new();
        foreign.insert(
            parse_foreign(
                SOURCE,
                Path::new("pingpong.pnk"),
                PathBuf::from("pingpong.pnk"),
                ForeignLang::Pancake,
                &[],
            )
            .unwrap(),
        );
        foreign
    }

    const PING_FIS: &str = "
        const ROUNDS: int = 5;
        ProtectionDomain ping(100);
        ProtectionDomain pong(101);
        Chan ball = ping <-> pong;
        System = ping ||| pong;
    ";

    /// The `Ping` template of a program importing `pingpong.pnk`, transpiled
    /// with its contracts or with none.
    fn ping_template(fi: &str, with_contracts: bool) -> Template {
        let rawast = project(PING_FIS, "ping", fi);
        let mut foreign = pancake_module();
        foreign.bind(&rawast);
        let (env, tenv) = data_layer(&rawast).expect("data layer");
        let front = front_end(&rawast, &mut foreign, env, tenv).expect("front end");
        let contracts = if with_contracts {
            extract(&front, &foreign).unwrap()
        } else {
            ContractTable::default()
        };
        let ccfg = build_ccfg(&front).expect("builds the ccfg");
        let nta = transpile(&front, &ccfg, &contracts);
        nta.templates
            .into_iter()
            .find(|t| t.name == "Ping")
            .unwrap()
    }

    #[test]
    fn pancake_contracts_become_declared_functions() {
        const FI: &str = r#"
import "pingpong.pnk" as io;
rounds: uint;
evt say_ping: io.say_ping();
evt tally:    rounds = io.tally(rounds);
@bind(microkit.init)
proc Init() { ball! -> Skip; }
@bind(microkit.notified)
proc Notified() {
    ball? -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds) != 0] ball! -> Notified()
 default Skip;
}
"#;
        let ping = ping_template(FI, true);
        let decls = decl_text(&ping.declarations);
        // The declared function: requires as assert(s), ensures as the return.
        assert!(
            decls.contains("int ffi_tally(int r) {\n    assert(((0) <= (r)) && ((r) < (ROUNDS)));\n    return (r) + (1);\n}"),
            "{decls}"
        );
        // The event calls it, real arguments, no textual substitution.
        assert!(decls.contains("rounds = ffi_tally(rounds);"), "{decls}");
        assert!(
            decls.contains("void say_ping() {\n    ffi_say_ping();\n}"),
            "{decls}"
        );
        let guards: Vec<&str> = ping
            .transitions
            .iter()
            .filter_map(|t| t.guard.as_deref())
            .collect();
        // The predicate's condition guards the send, `!= 0` since the
        // declared function returns a word; the Ccfg's negated default guard
        // (`default Skip`) is its complement, in the Lean shape
        // `!((b₁ && true) || false)`.
        assert!(
            guards.contains(&"(ffi_keep_playing(rounds)) != (0)"),
            "{guards:?}"
        );
        assert!(
            guards
                .iter()
                .any(|g| g.starts_with("!(") && g.contains("(ffi_keep_playing(rounds)) != (0)")),
            "{guards:?}"
        );

        // Without contracts the same calls are opaque, as for C imports.
        let ping = ping_template(FI, false);
        assert!(decl_text(&ping.declarations).contains("rounds = /* tally() */ 0;"));
    }

    /// A contracted call whose value is discarded still runs, for its
    /// `assert`s, and is not repeated as a comment.
    #[test]
    fn effect_only_contracted_call_is_still_a_call() {
        let ping = ping_template(
            r#"
import "pingpong.pnk" as io;
evt bump: io.tally(1);
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ball? -> bump -> Skip; }
"#,
            true,
        );
        let decls = decl_text(&ping.declarations);
        // The literal `1` is passed, not a substituted term.
        assert!(
            decls.contains("void bump() {\n    ffi_tally(1);\n}"),
            "{decls}"
        );
        assert!(!decls.contains("// tally"), "{decls}");
    }

    /// The model has no output: an event keeps only its work.
    #[test]
    fn dbg_is_erased() {
        let ping = ping_template(
            r#"
import "pingpong.pnk" as io;
rounds: uint;
evt tally: { dbg("ping ", rounds); rounds = io.tally(rounds); }
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ball? -> tally -> Skip; }
"#,
            true,
        );
        let decls = decl_text(&ping.declarations);
        assert!(
            decls.contains("void tally() {\n    rounds = ffi_tally(rounds);\n}"),
            "{decls}"
        );
    }
}
