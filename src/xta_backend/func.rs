//! A PD's own code as XTA: its event bodies as template-local functions,
//! and the expressions of its guards and updates. A call into a contracted
//! import calls its declared function (`contract`); any other is opaque.

use std::cell::{Cell, RefCell};
use std::iter::once;

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::base::{BodyVarId, EventId, FfnId, IdVec, ProcId};
use crate::foreign::contract::ContractTable;
use crate::tast::{self, BodyVar, EventBody, ProgramView, Ty};

use super::contract::{chosen, ffi_name, term_args, term_with, Choice};
use super::types::var_decl;
use super::xta::{
    AssignOp, BinOp, BlockLocalDecl, Expr, FnDecl, Param, Stmt, Type, TypeExpr, UnOp,
};
use super::{queue, steps};

/// Expression context. UPPAAL wants booleans in guards and as operands of
/// `&&`/`||`/`!`, and integers elsewhere; a call in boolean position
/// becomes `(call) != 0` (see [`Func::call`]), the declared function
/// returning `int`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cx {
    Bool,
    Int,
}

/// Renders expressions and event bodies, calling the declared function
/// (see `contract::pancake_function`) for every call into a contracted import.
pub(super) struct Func<'a> {
    pub(super) contracts: &'a ContractTable,
    /// While an event's function is printed: the ranged calls met so far,
    /// each a parameter the firing edge chooses.
    chosen: RefCell<Option<Vec<FfnId>>>,
    /// While a guard is printed whose rings were looked at first
    /// ([`Self::seen_guard`]).
    looked: Cell<bool>,
}

impl<'a> Func<'a> {
    pub(super) fn new(contracts: &'a ContractTable) -> Self {
        Self {
            contracts,
            chosen: RefCell::new(None),
            looked: Cell::new(false),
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

    /// A guard written in `process`, as label text. `c.ready` reads the
    /// ring where the guard stands.
    pub(super) fn guard(&self, names: ProgramView<'_>, process: ProcId, e: &tast::Expr) -> String {
        let body_vars = &names.body().processes[process].body_vars;
        self.expr(names, body_vars, e, Cx::Bool).to_string()
    }

    /// [`Self::guard`], after a look at each ring a Pancake file works that
    /// the guard reads: `c.ready` of such a ring is what the look saw
    /// (`steps`), since reading its words takes steps.
    pub(super) fn seen_guard(
        &self,
        names: ProgramView<'_>,
        process: ProcId,
        e: &tast::Expr,
    ) -> String {
        self.looked.set(true);
        let guard = self.guard(names, process, e);
        self.looked.set(false);
        guard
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
            tast::ExprKind::Ready(c) => {
                let name = &names.tenv.chans[*c].name;
                if self.looked.get() && steps::worked(names, *c) {
                    Expr::ident(steps::seen(name))
                } else {
                    Expr::Verbatim(queue::ready(name))
                }
            }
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
    /// declared function (see `contract::pancake_function`), else opaque (`0`).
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
    use super::Func;
    use crate::base::{EventId, Idx, PdId};
    use crate::foreign::contract::ContractTable;
    use crate::tast::env::built;
    use crate::tast::ProgramView;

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
        let func = Func::new(&no_contracts);
        let body = func.event_function(names, EventId::new(0)).to_string();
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
        let func = Func::new(&no_contracts);
        let body = func.event_function(names, EventId::new(0)).to_string();
        assert!(body.contains("x = /* m.paddr */ 0;"), "{body}");
    }
}
