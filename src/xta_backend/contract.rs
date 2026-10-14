//! The contract side of the transpilation: a PD's own code — event bodies,
//! guards, updates — and the contracts of the Pancake functions it calls,
//! as XTA declarations. The one place a foreign call becomes XTA.

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::foreign::contract::{
    BinOp as TermBinOp, ContractTable, FnContract, Term, UnaryOp as TermUnOp,
};
use crate::rast::{IdVec, LocalId, ProcId};
use crate::tast::{self, EventDecl, Local, ProgramView};

use super::model::var_decl;
use super::xta::{
    AssignOp, BinOp, BlockLocalDecl, Expr, FnDecl, Param, Stmt, Type, TypeExpr, UnOp,
};

/// One template-local UPPAAL function for a Pancake export: each `requires`
/// clause an `assert` (one each, so a violation's `file:line` names the
/// clause), then the deterministic `ensures` as the `return`; `void` when
/// there is none and the function is called only for its `assert`s. A
/// `Term::Param` prints as its own name, which is the function's formal
/// parameter — no call-site substitution.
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

/// A contract term as an XTA expression — the one place a contract becomes
/// UPPAAL syntax.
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
/// function (see [`pancake_function`]) for every call into a Pancake import.
pub(super) struct Contracts<'a> {
    pub(super) pd: &'a str,
    pub(super) contracts: &'a ContractTable,
}

impl Contracts<'_> {
    /// One `evt` declaration as a template-local UPPAAL function.
    pub(super) fn event_function(&self, names: ProgramView<'_>, evt: &EventDecl) -> FnDecl {
        FnDecl {
            ret: TypeExpr::plain(Type::Void),
            name: evt.name.clone(),
            params: Vec::new(),
            locals: Vec::new(),
            body: evt.body.iter().map(|s| self.stmt(names, evt, s)).collect(),
        }
    }

    /// One Fiducia statement as a UPPAAL statement: a contracted call stays
    /// a call, for its `assert`s; an opaque one is a comment.
    fn stmt(&self, names: ProgramView<'_>, evt: &EventDecl, s: &tast::Stmt) -> Stmt {
        let locals = &evt.locals;
        match s {
            tast::Stmt::Decl(id) => {
                let local = &locals[*id];
                Stmt::Decl(BlockLocalDecl::Var(var_decl(
                    names,
                    &local.ty,
                    &local.name,
                    false,
                )))
            }
            tast::Stmt::Assign { target, rhs, .. } => Stmt::Expr(Expr::assign(
                Expr::ident(names.var_in(locals, *target)),
                AssignOp::Assign,
                self.expr(names, locals, rhs, Cx::Int),
            )),
            tast::Stmt::Call(call) => {
                let (alias, name) = names.callee(&call.callee);
                match self.contracts.contract(self.pd, alias, name) {
                    Some(_) => Stmt::Expr(Expr::Call {
                        name: format!("{alias}_{name}"),
                        args: call
                            .args
                            .iter()
                            .map(|a| self.expr(names, locals, a, Cx::Int))
                            .collect(),
                    }),
                    None => Stmt::Comment(format!("{alias}.{name}();")),
                }
            }
        }
    }

    /// A guard written in `process`, as label text.
    pub(super) fn guard(&self, names: ProgramView<'_>, process: ProcId, e: &tast::Expr) -> String {
        let locals = &names.program.processes[process].locals;
        self.expr(names, locals, e, Cx::Bool).to_string()
    }

    /// An expression in a body whose locals are `locals`.
    fn expr(
        &self,
        names: ProgramView<'_>,
        locals: &IdVec<LocalId, Local>,
        e: &tast::Expr,
        cx: Cx,
    ) -> Expr {
        let sub = |e: &tast::Expr, cx| self.expr(names, locals, e, cx);
        match &e.kind {
            tast::ExprKind::Lit(Lit::Bool(b)) => Expr::Bool(*b),
            tast::ExprKind::Lit(Lit::Int(n)) => Expr::Int(i128::from(*n)),
            // UPPAAL reads decimal only.
            tast::ExprKind::Lit(Lit::Hex(n)) => Expr::Int(i128::from(*n)),
            tast::ExprKind::Var(v) => Expr::ident(names.var_in(locals, *v)),
            // The address the layout chose; UPPAAL has no mapping to name.
            tast::ExprKind::Vaddr(m) => Expr::Int(i128::from(names.program.mappings[*m].vaddr)),
            // Patched in at load time; opaque to the model, like an
            // uncontracted call.
            tast::ExprKind::Paddr(m) => {
                Expr::Verbatim(format!("/* {}.paddr */ 0", names.program.mappings[*m].name))
            }
            tast::ExprKind::Call(call) => {
                let (alias, name) = names.callee(&call.callee);
                self.call(
                    alias,
                    name,
                    || call.args.iter().map(|a| sub(a, Cx::Int)).collect(),
                    cx,
                )
            }
            tast::ExprKind::Sizeof { .. } => Expr::Verbatim("/* sizeof */ 0".to_string()),
            // The model's integers are one unbounded int: a cast is its operand.
            tast::ExprKind::Cast { expr, .. } => sub(expr, Cx::Int),
            tast::ExprKind::Unary { op, operand } => match op {
                UnaryOp::Neg => Expr::unary(UnOp::Neg, sub(operand, Cx::Int)),
                UnaryOp::Not => Expr::unary(UnOp::Not, sub(operand, Cx::Bool)),
                // UPPAAL has no `~`: the complement as `-x - 1`.
                UnaryOp::BitNot => Expr::binary(
                    BinOp::Sub,
                    Expr::unary(UnOp::Neg, sub(operand, Cx::Int)),
                    Expr::Int(1),
                ),
            },
            tast::ExprKind::Field { base, field, .. } => Expr::Field {
                base: Box::new(sub(base, Cx::Int)),
                name: names.field(&base.ty, *field).name.clone(),
            },
            tast::ExprKind::Binary { op, lhs, rhs } => {
                let cx = operand_cx(*op);
                Expr::binary((*op).into(), sub(lhs, cx), sub(rhs, cx))
            }
        }
    }

    /// A call to `alias.name` in expression position: a contracted import's
    /// declared function (see [`pancake_function`]), else opaque (`0`).
    fn call(&self, alias: &str, name: &str, args: impl FnOnce() -> Vec<Expr>, cx: Cx) -> Expr {
        let Some(contract) = self.contracts.contract(self.pd, alias, name) else {
            return Expr::Verbatim(format!("/* {alias}.{name}() */ 0"));
        };
        if contract.retval.is_none() {
            return Expr::Verbatim(format!(
                "/* {alias}.{name}(): no deterministic contract */ 0"
            ));
        }
        let call = Expr::Call {
            name: format!("{alias}_{name}"),
            args: args(),
        };
        match cx {
            Cx::Bool => Expr::binary(BinOp::Ne, call, Expr::Int(0)),
            Cx::Int => call,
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

    use crate::ast::{Fiducia, PdProgram};
    use crate::ccfg::build as build_ccfg;
    use crate::foreign::contract::ContractTable;
    use crate::foreign::extract;
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::frontend::front_end;
    use crate::parser::parse_foreign;
    use crate::parser::{parse_program, parse_system};
    use crate::xta_backend::model::transpile;
    use crate::xta_backend::xta::ProcLocalDecl;
    use crate::xta_backend::xta::Template;

    /// A system with one program, that of `pd`.
    fn project(fis: &str, pd: &str, fi: &str) -> Fiducia {
        let mut system = parse_system(fis).expect("fis parses");
        system.filename = "test.fis".to_owned();
        let mut program = parse_program(fi).expect("fi parses");
        program.filename = format!("{pd}.fi");
        program.resolve_imports_as_written();
        Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: pd.to_owned(),
                program,
            }],
        }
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
        let fiducia = project(PING_FIS, "ping", fi);
        let foreign = pancake_module();
        let front = front_end(&fiducia, foreign).expect("front end");
        let contracts = if with_contracts {
            extract(&front.rast, &front.tast).unwrap()
        } else {
            ContractTable::default()
        };
        let ccfg = build_ccfg(&front.tast).expect("builds the ccfg");
        let nta = transpile(&front.tast, &ccfg, &contracts);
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
proc Init() { ball!0 -> Skip; }
@bind(microkit.notified)
proc Notified() {
    ball?x -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds) != 0] ball!0 -> Notified()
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
            decls.contains("void say_ping() {\n    io_say_ping();\n}"),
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
proc Notified() { ball?x -> bump -> Skip; }
"#,
            true,
        );
        let decls = decl_text(&ping.declarations);
        // The literal `1` is passed, not a substituted term.
        assert!(
            decls.contains("void bump() {\n    io_tally(1);\n}"),
            "{decls}"
        );
        assert!(!decls.contains("// io.tally"), "{decls}");
    }
}
