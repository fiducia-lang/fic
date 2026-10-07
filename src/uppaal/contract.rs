//! The contract side of the lowering: a PD's own code — event bodies,
//! guards, updates — and the contracts of the Pancake functions it calls,
//! as XTA declarations. The one place a foreign call becomes XTA.

use crate::ast::{BinaryOp, CExpr, EvtDecl, Expr as AstExpr, ExprKind, Lit, Statement, UnaryOp};
use crate::foreign::contract::{
    BinOp as TermBinOp, ContractTable, FnContract, Term, UnaryOp as TermUnOp,
};

use super::lower::var_decl;
use super::xta::{
    AssignOp, BinOp, BlockLocalDecl, Expr, FnDecl, Param, Stmt, Type, TypeExpr, UnOp,
};

/// One PD-template-local UPPAAL function for a Pancake export: `requires`
/// clauses become `assert`s (one each, so a violation's `file:line` names
/// the specific clause), then the deterministic `ensures` becomes the
/// `return` — a `Term::Param` prints as its own name, exactly the
/// function's formal parameter, no call-site substitution needed. `void`
/// when there is no deterministic retval (called only for its `assert`s,
/// in statement position).
pub(super) fn pancake_function(alias: &str, contract: &FnContract) -> FnDecl {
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
        name: format!("{alias}_{}", contract.name),
        params,
        locals: Vec::new(),
        body,
    }
}

/// A contract term as a UPPAAL expression — the one place a contract
/// becomes UPPAAL syntax.
///
/// A parameter prints as its own name, which is also the declared
/// function's formal parameter, so no call-site substitution is needed.
/// `old(t)` is `t`: a parameter is immutable from the caller's point of
/// view, so its entry value is its value.
fn term(t: &Term) -> Expr {
    match t {
        Term::Int(n) => Expr::Int(*n),
        Term::Bool(b) => Expr::Bool(*b),
        Term::Param(name) => Expr::ident(name),
        Term::RetVal => Expr::ident("retval"),
        Term::Old(inner) => term(inner),
        Term::Unary { op, operand } => Expr::unary((*op).into(), term(operand)),
        Term::Binary { op, lhs, rhs } => Expr::binary((*op).into(), term(lhs), term(rhs)),
        Term::Ternary { cond, then, els } => Expr::Ternary {
            cond: Box::new(term(cond)),
            then: Box::new(term(then)),
            els: Box::new(term(els)),
        },
    }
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

/// Expression context. UPPAAL wants booleans in guards and as operands of
/// `&&`/`||`/`!`, and integers elsewhere; a Pancake call in boolean
/// position becomes `(call) != 0` (see [`Contracts::call`]) since the
/// declared function always returns the Pancake word ABI's `int`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cx {
    Bool,
    Int,
}

/// Renders expressions and event bodies for one PD, calling the declared
/// function (see [`pancake_function`]) for every call into a Pancake import
/// (`crate::foreign::pnk`). Every guard string — a branch guard and the
/// negated default the Ccfg carries alike — passes through here, so this is
/// the one place a Pancake call ever gets rendered.
pub(super) struct Contracts<'a> {
    pub(super) pd: &'a str,
    pub(super) contracts: &'a ContractTable,
}

impl Contracts<'_> {
    /// Translate one `evt` declaration into a template-local UPPAAL
    /// function. Assignments translate directly; a call whose value is
    /// discarded has no model effect and lands as a comment (with its
    /// contract, for traceability, when it is a Pancake call), so the
    /// algebra still records that the event fired.
    pub(super) fn event_function(&self, ev: &EvtDecl) -> FnDecl {
        FnDecl {
            ret: TypeExpr::plain(Type::Void),
            name: ev.name.clone(),
            params: Vec::new(),
            locals: Vec::new(),
            body: ev.body.iter().flat_map(|s| self.stmt(s)).collect(),
        }
    }

    /// One Fiducia statement as UPPAAL statements. A call whose value is
    /// discarded expands to several: its traceability comment, one line per
    /// contract clause, then the call itself.
    fn stmt(&self, s: &Statement) -> Vec<Stmt> {
        match s {
            Statement::Decl(d) => vec![Stmt::Decl(BlockLocalDecl::Var(var_decl(d, false)))],
            Statement::Assign(a) => vec![Stmt::Expr(Expr::assign(
                Expr::ident(&a.var_name),
                AssignOp::Assign,
                self.expr(&a.rhs, Cx::Int),
            ))],
            Statement::Call(c) => match self.contracts.contract(self.pd, &c.alias, &c.fn_name) {
                Some(contract) => {
                    let mut out = vec![Stmt::Comment(format!(
                        "{}.{}(): Pancake call",
                        c.alias, c.fn_name
                    ))];
                    for clause in &contract.clause_texts {
                        out.push(Stmt::Comment(format!("  {clause}")));
                    }
                    out.push(Stmt::Expr(self.declared_call(c)));
                    out
                }
                None => vec![Stmt::Comment(format!("{}.{}();", c.alias, c.fn_name))],
            },
        }
    }

    /// A transition guard: boolean context. Guards are transition *labels*,
    /// so they leave this module as text.
    pub(super) fn guard(&self, e: &AstExpr) -> String {
        self.expr(e, Cx::Bool).to_string()
    }

    fn expr(&self, e: &AstExpr, cx: Cx) -> Expr {
        match &e.kind {
            ExprKind::Lit(Lit::Bool(b)) => Expr::Bool(*b),
            ExprKind::Lit(Lit::Int(n)) => Expr::Int(i128::from(*n)),
            // UPPAAL reads decimal only.
            ExprKind::Lit(Lit::Hex(n)) => Expr::Int(i128::from(*n)),
            ExprKind::Var(name) => Expr::ident(name),
            ExprKind::Call(c) => self.call(c, cx),
            ExprKind::Sizeof(_) => Expr::Verbatim("/* sizeof */ 0".to_string()),
            ExprKind::Unary { op, operand } => match op {
                UnaryOp::Neg => Expr::unary(UnOp::Neg, self.expr(operand, Cx::Int)),
                UnaryOp::Not => Expr::unary(UnOp::Not, self.expr(operand, Cx::Bool)),
                // UPPAAL has no `~`: the complement as `-x - 1`.
                UnaryOp::BitNot => Expr::binary(
                    BinOp::Sub,
                    Expr::unary(UnOp::Neg, self.expr(operand, Cx::Int)),
                    Expr::Int(1),
                ),
            },
            ExprKind::Field { expr, field } => Expr::Field {
                base: Box::new(self.expr(expr, Cx::Int)),
                name: field.clone(),
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let cx = operand_cx(*op);
                Expr::binary((*op).into(), self.expr(lhs, cx), self.expr(rhs, cx))
            }
        }
    }

    /// A call in expression position. A Pancake import's call becomes a
    /// call to its declared function (see [`pancake_function`]) — `assert`s
    /// and all — with the rendered arguments passed as real UPPAAL call
    /// arguments; any other import stays opaque (`0`, as before — #262).
    /// The contract checks in `crate::foreign::pnk` guarantee a retval
    /// exists for every value-position call, so the fallback below is
    /// unreachable for validated projects.
    fn call(&self, c: &CExpr, cx: Cx) -> Expr {
        let Some(contract) = self.contracts.contract(self.pd, &c.alias, &c.fn_name) else {
            return Expr::Verbatim(format!("/* {}.{}() */ 0", c.alias, c.fn_name));
        };
        if contract.retval.is_none() {
            return Expr::Verbatim(format!(
                "/* {}.{}(): no deterministic contract */ 0",
                c.alias, c.fn_name
            ));
        }
        let call = self.declared_call(c);
        match cx {
            Cx::Bool => Expr::binary(BinOp::Ne, call, Expr::Int(0)),
            Cx::Int => call,
        }
    }

    /// The call to a Pancake export's declared function (see
    /// [`pancake_function`]), its arguments rendered.
    fn declared_call(&self, c: &CExpr) -> Expr {
        Expr::Call {
            name: format!("{}_{}", c.alias, c.fn_name),
            args: c.args.iter().map(|a| self.expr(a, Cx::Int)).collect(),
        }
    }
}

/// The context the operands of `op` are read in: boolean for the logical
/// operators, integer for every other.
fn operand_cx(op: BinaryOp) -> Cx {
    match op {
        BinaryOp::And | BinaryOp::Or => Cx::Bool,
        _ => Cx::Int,
    }
}

impl From<BinaryOp> for BinOp {
    fn from(op: BinaryOp) -> Self {
        match op {
            BinaryOp::Add => BinOp::Add,
            BinaryOp::Sub => BinOp::Sub,
            BinaryOp::Mul => BinOp::Mul,
            BinaryOp::Div => BinOp::Div,
            BinaryOp::Mod => BinOp::Mod,
            BinaryOp::Eq => BinOp::Eq,
            BinaryOp::Ne => BinOp::Ne,
            BinaryOp::Lt => BinOp::Lt,
            BinaryOp::Le => BinOp::Le,
            BinaryOp::Gt => BinOp::Gt,
            BinaryOp::Ge => BinOp::Ge,
            BinaryOp::And => BinOp::And,
            BinaryOp::Or => BinOp::Or,
            BinaryOp::BitAnd => BinOp::BitAnd,
            BinaryOp::BitOr => BinOp::BitOr,
            BinaryOp::BitXor => BinOp::BitXor,
            BinaryOp::Shl => BinOp::Shl,
            BinaryOp::Shr => BinOp::Shr,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use crate::foreign::contract::ContractTable;
    use crate::foreign::pnk::contracts as pnk_contracts;
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::parser::parse_foreign;
    use crate::pass::const_eval::eval;
    use crate::pass::symtab::build as build_symtab;
    use crate::uppaal::lower::lower;
    use crate::uppaal::testing::{decl_text, project};
    use crate::uppaal::xta::Template;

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

    /// The `Ping` template of a program importing `pingpong.pnk`, lowered
    /// with its contracts or with none.
    fn ping_template(fi: &str, with_contracts: bool) -> Template {
        let fiducia = project(PING_FIS, "ping", fi);
        let foreign = pancake_module();
        let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
        let env = eval(&table).expect("constants fold");
        let contracts = if with_contracts {
            pnk_contracts(&table).unwrap()
        } else {
            ContractTable::default()
        };
        let nta = lower(&table, &env, &contracts).unwrap();
        nta.templates
            .into_iter()
            .find(|t| t.name == "Ping")
            .unwrap()
    }

    #[test]
    fn pancake_contracts_become_declared_functions() {
        const FI: &str = r#"
import "pingpong.pnk" as io;
rounds: int;
evt say_ping: io.say_ping();
evt tally:    rounds = io.tally(rounds);
@bind(microkit.init)
proc Init() { ball!0 -> Skip; }
@bind(microkit.notified)
proc Notified() {
    ball?x -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds)] ball!0 -> Notified()
 default Skip;
}
"#;
        let ping = ping_template(FI, true);
        let decls = decl_text(&ping.declarations);
        // The declared function: requires as assert(s), ensures as the return.
        assert!(
            decls.contains("int io_tally(int r) {\n    assert(((0) <= (r)) && ((r) < (ROUNDS)));\n    return (r) + (1);\n}"),
            "{decls}"
        );
        // The event calls it, real arguments, no textual substitution.
        assert!(decls.contains("rounds = io_tally(rounds);"), "{decls}");
        assert!(
            decls.contains("// io.say_ping(): Pancake call\n    io_say_ping();"),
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
            guards.contains(&"(io_keep_playing(rounds)) != (0)"),
            "{guards:?}"
        );
        assert!(
            guards
                .iter()
                .any(|g| g.starts_with("!(") && g.contains("(io_keep_playing(rounds)) != (0)")),
            "{guards:?}"
        );

        // Without contracts the same calls are opaque, as for C imports.
        let ping = ping_template(FI, false);
        assert!(decl_text(&ping.declarations).contains("rounds = /* io.tally() */ 0;"));
    }

    /// A Pancake call whose value is discarded still runs, for its
    /// `assert`s, and the event function keeps its contract as a comment so
    /// a reader can see what the model is (and is not) assuming.
    #[test]
    fn effect_only_pancake_call_keeps_its_contract_as_a_comment() {
        let ping = ping_template(
            r#"
import "pingpong.pnk" as io;
evt bump: io.tally(1);
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ball?x -> bump -> Skip; }
"#,
            true,
        );
        let decls = decl_text(&ping.declarations);
        assert!(decls.contains("// io.tally(): Pancake call"), "{decls}");
        assert!(
            decls.contains("//   requires 0 <= r && r < ROUNDS"),
            "{decls}"
        );
        assert!(decls.contains("//   ensures retval == r + 1"), "{decls}");
        // The call itself still runs, for its assert — with the literal `1`
        // argument, not a substituted term.
        assert!(decls.contains("io_tally(1);"), "{decls}");
    }
}
