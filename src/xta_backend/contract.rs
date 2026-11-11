//! A PD's own code (event bodies, guards, updates) and the contracts of the
//! functions it calls, as XTA. The one place a foreign call becomes XTA.

use std::cell::RefCell;
use std::iter::once;

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::base::{BodyVarId, EventId, FfnId, IdVec, ProcId};
use crate::foreign::contract::{
    BinOp as TermBinOp, ContractTable, FnContract, Term, UnaryOp as TermUnOp,
};
use crate::tast::{self, BodyVar, EventBody, ProgramView, Ty};

use super::queue;
use super::types::var_decl;
use super::xta::{
    AssignOp, BinOp, BlockLocalDecl, Expr, FnDecl, Param, Stmt, Type, TypeExpr, UnOp,
};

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
fn term_with(t: &Term, result: &str) -> Expr {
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
fn term_args(t: &Term, args: &[(&str, Expr)]) -> Expr {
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
fn chosen(k: usize) -> String {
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

/// Expression context. UPPAAL wants booleans in guards and as operands of
/// `&&`/`||`/`!`, and integers elsewhere; a call in boolean position
/// becomes `(call) != 0` (see [`Contracts::call`]), the declared function
/// returning `int`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cx {
    Bool,
    Int,
}

/// Renders expressions and event bodies, calling the declared function
/// (see [`pancake_function`]) for every call into a contracted import.
pub(super) struct Contracts<'a> {
    pub(super) contracts: &'a ContractTable,
    /// While an event's function is printed: the ranged calls met so far,
    /// each a parameter the firing edge chooses.
    chosen: RefCell<Option<Vec<FfnId>>>,
}

impl<'a> Contracts<'a> {
    pub(super) fn new(contracts: &'a ContractTable) -> Self {
        Self {
            contracts,
            chosen: RefCell::new(None),
        }
    }

    /// One `evt` declaration as a template-local UPPAAL function; a ranged
    /// call in it is a parameter, `fic_r<k>`, which the firing edge chooses
    /// ([`Self::choices`]).
    pub(super) fn event_function(&self, names: ProgramView<'_>, id: EventId) -> FnDecl {
        self.event(names, id).0
    }

    /// The results the edge firing event `id` chooses, in parameter order.
    pub(super) fn choices(&self, names: ProgramView<'_>, id: EventId) -> Vec<Choice> {
        self.event(names, id)
            .1
            .iter()
            .enumerate()
            .map(|(k, callee)| {
                let contract = self.contracts.contract(*callee).expect("ranged");
                let name = chosen(k);
                Choice {
                    range: contract.result_range().expect("ranged"),
                    guard: contract
                        .ensures
                        .iter()
                        .filter(|c| c.mentions_retval())
                        .map(|c| term_with(c, &name).to_string())
                        .collect(),
                    name,
                }
            })
            .collect()
    }

    /// The event's function, and the ranged calls it chooses.
    fn event(&self, names: ProgramView<'_>, id: EventId) -> (FnDecl, Vec<FfnId>) {
        let evt = &names.body().events[id];
        *self.chosen.borrow_mut() = Some(Vec::new());
        let body = evt
            .body
            .iter()
            .filter_map(|s| self.stmt(names, evt, s))
            .collect();
        let calls = self.chosen.borrow_mut().take().unwrap_or_default();
        // The carriers, in order, then one `int` per ranged call it chooses.
        let carriers = evt.body_vars.iter().take(evt.sig.carriers.len()).map(|v| {
            let decl = var_decl(names, &v.ty, &v.name, false);
            Param {
                ty: decl.ty,
                by_ref: false,
                decl: decl.ids[0].decl.clone(),
            }
        });
        let params = carriers
            .chain((0..calls.len()).map(|k| Param::value(TypeExpr::plain(Type::Int), chosen(k))))
            .collect();
        let function = FnDecl {
            ret: TypeExpr::plain(Type::Void),
            name: evt.sig.name.clone(),
            params,
            body_vars: Vec::new(),
            body,
        };
        (function, calls)
    }

    /// One Fiducia statement as a UPPAAL statement: a contracted call stays
    /// a call, for its `assert`s; an opaque one is a comment; a `dbg` is
    /// none.
    fn stmt(&self, names: ProgramView<'_>, evt: &EventBody, s: &tast::Stmt) -> Option<Stmt> {
        let body_vars = &evt.body_vars;
        Some(match s {
            tast::Stmt::Decl(id) => {
                let local = &body_vars[*id];
                Stmt::Decl(BlockLocalDecl::Var(var_decl(
                    names,
                    &local.ty,
                    &local.name,
                    false,
                )))
            }
            // An opaque struct or array has no value to give: the target is
            // left as it was, but for the fields its contract fixes.
            tast::Stmt::Assign { target, rhs, .. } if self.opaque_aggregate(rhs) => {
                let tast::ExprKind::Call(call) = &rhs.kind else {
                    unreachable!("opaque_aggregate holds of a call")
                };
                let target = names.var_in(body_vars, *target);
                let note = Stmt::Comment(format!(
                    "{target} = {}(): opaque, left unchanged but for its contract's fields",
                    names.tenv.ffis[call.callee].name
                ));
                let Some(contract) = self.contracts.contract(call.callee) else {
                    return Some(note);
                };
                if contract.fields.is_empty() {
                    return Some(note);
                }
                let args: Vec<(&str, Expr)> = contract
                    .params
                    .iter()
                    .map(String::as_str)
                    .zip(
                        call.args
                            .iter()
                            .map(|a| self.expr(names, body_vars, a, Cx::Int)),
                    )
                    .collect();
                let body = once(note)
                    .chain(contract.fields.iter().map(|(field, value)| {
                        Stmt::Expr(Expr::assign(
                            Expr::Field {
                                base: Box::new(Expr::ident(target)),
                                name: field.clone(),
                            },
                            AssignOp::Assign,
                            term_args(value, &args),
                        ))
                    }))
                    .collect();
                Stmt::Block {
                    decls: Vec::new(),
                    body,
                }
            }
            tast::Stmt::Assign { target, rhs, .. } => Stmt::Expr(Expr::assign(
                Expr::ident(names.var_in(body_vars, *target)),
                AssignOp::Assign,
                self.expr(names, body_vars, rhs, Cx::Int),
            )),
            tast::Stmt::Call(call) => {
                let name = &names.tenv.ffis[call.callee].name;
                match self.contracts.contract(call.callee) {
                    Some(_) => Stmt::Expr(Expr::Call {
                        name: ffi_name(name),
                        args: call
                            .args
                            .iter()
                            .map(|a| self.expr(names, body_vars, a, Cx::Int))
                            .collect(),
                    }),
                    None => Stmt::Comment(format!("{name}();")),
                }
            }
            tast::Stmt::Dbg { .. } => return None,
        })
    }

    /// `e` is a call the model does not know, of a struct or array type.
    fn opaque_aggregate(&self, e: &tast::Expr) -> bool {
        let tast::ExprKind::Call(call) = &e.kind else {
            return false;
        };
        let known = self
            .contracts
            .contract(call.callee)
            .is_some_and(|c| c.retval.is_some());
        !known && matches!(e.ty, Ty::Struct(_) | Ty::Array { .. })
    }

    /// A value written in `process`, as label text.
    pub(super) fn value(&self, names: ProgramView<'_>, process: ProcId, e: &tast::Expr) -> String {
        let body_vars = &names.body().processes[process].body_vars;
        self.expr(names, body_vars, e, Cx::Int).to_string()
    }

    /// A guard written in `process`, as label text.
    pub(super) fn guard(&self, names: ProgramView<'_>, process: ProcId, e: &tast::Expr) -> String {
        let body_vars = &names.body().processes[process].body_vars;
        self.expr(names, body_vars, e, Cx::Bool).to_string()
    }

    /// An expression in a body whose variables are `body_vars`.
    fn expr(
        &self,
        names: ProgramView<'_>,
        body_vars: &IdVec<BodyVarId, BodyVar>,
        e: &tast::Expr,
        cx: Cx,
    ) -> Expr {
        let sub = |e: &tast::Expr, cx| self.expr(names, body_vars, e, cx);
        match &e.kind {
            tast::ExprKind::Lit(Lit::Bool(b)) => Expr::Bool(*b),
            tast::ExprKind::Lit(Lit::Int(n)) => Expr::Int(i128::from(*n)),
            // UPPAAL reads decimal only.
            tast::ExprKind::Lit(Lit::Hex(n)) => Expr::Int(i128::from(*n)),
            tast::ExprKind::Var(v) => Expr::ident(names.var_in(body_vars, *v)),
            // The address the layout chose; UPPAAL has no mapping to name.
            tast::ExprKind::Vaddr(m) => Expr::Int(i128::from(names.tenv.mappings[*m].vaddr)),
            // Patched in at load time; opaque to the model, like an
            // uncontracted call.
            tast::ExprKind::Paddr(m) => {
                Expr::Verbatim(format!("/* {}.paddr */ 0", names.tenv.mappings[*m].name))
            }
            tast::ExprKind::Call(call) => self.call(
                names,
                call.callee,
                || call.args.iter().map(|a| sub(a, Cx::Int)).collect(),
                cx,
            ),
            tast::ExprKind::Sizeof { .. } => Expr::Verbatim("/* sizeof */ 0".to_string()),
            tast::ExprKind::Ready(c) => Expr::Verbatim(queue::ready(&names.tenv.chans[*c].name)),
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

    /// A call in expression position: a contracted function's
    /// declared function (see [`pancake_function`]), else opaque (`0`).
    fn call(
        &self,
        names: ProgramView<'_>,
        callee: FfnId,
        args: impl FnOnce() -> Vec<Expr>,
        cx: Cx,
    ) -> Expr {
        let name = &names.tenv.ffis[callee].name;
        let Some(contract) = self.contracts.contract(callee) else {
            return Expr::Verbatim(format!("/* {name}() */ 0"));
        };
        if contract.result_range().is_some() {
            if let Some(calls) = self.chosen.borrow_mut().as_mut() {
                calls.push(callee);
                return Expr::ident(chosen(calls.len() - 1));
            }
        }
        if contract.retval.is_none() {
            return Expr::Verbatim(format!("/* {name}(): no deterministic contract */ 0"));
        }
        let call = Expr::Call {
            name: ffi_name(name),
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

    use super::Contracts;
    use crate::ast::RawAst;
    use crate::base::{EventId, Idx, PdId};
    use crate::ccfg::build as build_ccfg;
    use crate::foreign::contract::ContractTable;
    use crate::foreign::extract;
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::frontend::{data_layer, front_end};
    use crate::parser::parse_foreign;
    use crate::rast::env::ast_of;
    use crate::tast::env::built;
    use crate::tast::ProgramView;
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

    /// The event function reads a mapping's laid-out vaddr; its paddr is
    /// opaque.
    #[test]
    fn a_mapping_vaddr_is_its_laid_out_address() {
        let fis = "MemoryRegion mr(0x1000);\nProtectionDomain pd(100);";
        let fi = "Mapping m(mr, \"rw\");\n\
                  x: Address;\n\
                  evt a: x = m.vaddr;";
        let (tast, _) = built(fis, &[("pd", fi)]).expect("builds");
        let names = ProgramView::new(&tast, PdId::new(0));
        let no_contracts = ContractTable::default();
        let contracts = Contracts::new(&no_contracts);
        let body = contracts.event_function(names, EventId::new(0)).to_string();
        let vaddr = tast.tenv.mappings.iter().next().expect("one mapping").vaddr;
        assert!(body.contains(&format!("x = {vaddr};")), "{body}");
        assert!(!body.contains(".vaddr"), "{body}");
    }

    #[test]
    fn a_mapping_paddr_is_opaque_to_the_model() {
        let fis = "MemoryRegion mr(0x1000);\nProtectionDomain pd(100);";
        let fi = "Mapping m(mr, \"rw\");\n\
                  x: Address;\n\
                  evt a: x = m.paddr;";
        let (tast, _) = built(fis, &[("pd", fi)]).expect("builds");
        let names = ProgramView::new(&tast, PdId::new(0));
        let no_contracts = ContractTable::default();
        let contracts = Contracts::new(&no_contracts);
        let body = contracts.event_function(names, EventId::new(0)).to_string();
        assert!(body.contains("x = /* m.paddr */ 0;"), "{body}");
    }
}
