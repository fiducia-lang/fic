//! Fiducia → UPPAAL NTA transpilation.
//!
//! Three passes over `tast`, beside the Ccfg:
//! 1. data-layer constants → global declarations;
//! 2. channels → global declarations (async ones relayed by the
//!    `ChannelAutogen` template, a bidirectional one as two unidirectional
//!    ones);
//! 3. each PD → one template: its `Orchestration` (one graph per entry
//!    point) is printed by [`handler`]
//!    under the platform's two rules — `init` once, committed (MK-Init), then
//!    `notified`, its exit wired back to its head (MK-Restart). Interleaving
//!    between PDs is UPPAAL's parallel composition, as it is the glts's.
//!    Every `notified` location is urgent: the model does not count time, so
//!    no PD waits while it can move. Progress, not fairness. A `protected`
//!    graph is entered by a `Sync` channel's call, answers the waiting
//!    caller, and goes back to where the callee was (`call`).
//!
//! The model is a slight over-approximation of the application, not a
//! bisimulation of it: constructors run in any order rather than by
//! priority, and PDs interleave freely, without the scheduler's priorities
//! or run to completion. An invariant verified on it holds of the
//! application; a counterexample may be one the platform cannot produce.
//!
//! But for the boot: `init` is committed, so every constructor finishes
//! before any `notified` runs. On Microkit a PD of higher priority is
//! notified, and runs, while one of lower priority is still in its `init`.
//! Those runs are not in the model, and an invariant verified on it says
//! nothing of them.
//!
//! Translation scheme summary:
//! - A struct → a global `typedef struct { … } Name;` of the same fields,
//!   after the structs its fields are of; a variable's type is `bool`,
//!   the struct's name, or `int` (UPPAAL has no widths), an array's length
//!   on its declarator, and a local's default fills every field
//! - Unbuffered `Chan` → native UPPAAL `chan c;`; a `Sync` send is `c!`,
//!   its value, if any, in `c_val`, then a wait for the callee's `ret_<pd>?`
//! - Computation events → template-local functions; an edge firing the
//!   event carries update label `name()`
//! - Calls to contracted foreign functions (Viper or ACSL) → a declared
//!   UPPAAL function per function a PD calls, `ffi_<name>`: `requires` as
//!   `assert`s, never a guard, so the enabled edges are the Ccfg's;
//!   `ensures retval == E` as its `return`. `x = io.f(a)` becomes
//!   `x = ffi_f(a);`, a guard `[io.p(a)]` becomes `(ffi_p(a)) != (0)`, a
//!   discarded value is still a call. An uncontracted call stays opaque (a
//!   comment, or `0` in a guard).
//! - Ccfg edge → transition: the guard printed as is, the event as
//!   `(synchronisation, update)`; a silent edge is unlabelled and `hang`
//!   is an unlabelled self-loop

use std::collections::{BTreeSet, HashSet};

use crate::ast::ProtectionDomainDecl;
use crate::base::{BodyVarKind, ChanId, IdVec};
use crate::ccfg::system::{Orchestration, System};
use crate::ccfg::Ring;
use crate::foreign::calls::call_sites;
use crate::foreign::contract::ContractTable;
use crate::tast::{ProgramView, Tast, TyEnv};

use super::automaton::handler;
use super::channel::{transpile_channel, transpile_channel_template};
use super::contract::pancake_function;
use super::func::Func;
use super::types::{const_decl, struct_order, struct_typedef, typedef_name, var_decl};
use super::xta::{
    Expr, Instantiation, Nta, ProcLocalDecl, Template, Type, TypeExpr, VarDecl, KEYWORDS,
};
use super::{call, irq, queue, steps};

/// Transpile a typed Fiducia project and its graphs to a UPPAAL NTA.
///
/// `contracts` are declared as functions; an empty table leaves every
/// foreign call opaque. No I/O.
#[must_use]
pub fn transpile(tast: &Tast, ccfg: &System, contracts: &ContractTable) -> Nta {
    let tenv = &tast.tenv;
    let mut nta = Nta::default();
    let mut ch_template = transpile_channel_template();
    let ch_instance = "ChannelAutogen".to_owned();

    // Pass 0: structs → global typedefs, a struct after the ones its
    // fields are of; then data-layer constants → global declarations,
    // folded to their values (guard expressions reference them by name).
    for id in struct_order(tenv) {
        nta.global_declarations.push(struct_typedef(tenv, id));
    }
    for c in tenv.consts.iter() {
        nta.global_declarations.push(const_decl(&c.name, &c.value));
    }
    nta.global_declarations
        .extend(queue::decls(tenv, &ccfg.rings));
    nta.global_declarations.extend(call::value_decls(tenv));
    nta.global_declarations.extend(call::return_decls(tenv));
    let irqs = irq::awaited(ccfg);
    nta.global_declarations.extend(irq::decls(&irqs));

    // Pass 1: channels → global declarations.
    for ch in tenv.chans.iter() {
        transpile_channel(&mut nta, tenv, ch, &mut ch_template);
    }

    // Pass 2: PDs → templates.
    for (id, pd) in tenv.pds.iter_enumerated() {
        let names = ProgramView::new(tast, id);
        let template = transpile_pd(pd, names, &ccfg.programs[id], contracts, &ccfg.rings);
        // Sanitize: avoid UPPAAL 5 reserved words as instance names.
        let instance = uppaal_safe_name(&pd.name);
        nta.instances.push(Instantiation {
            name: instance.clone(),
            params: Vec::new(),
            template: template.name.clone(),
            args: Vec::new(),
        });
        nta.system_processes.push(instance);
        nta.templates.push(template);
    }

    nta.system_processes.push(ch_instance);
    nta.templates.push(ch_template);
    if let Some(environment) = irq::environment(&irqs) {
        nta.instances.push(Instantiation {
            name: "environment".to_owned(),
            params: Vec::new(),
            template: environment.name.clone(),
            args: Vec::new(),
        });
        nta.system_processes.push("environment".to_owned());
        nta.templates.push(environment);
    }

    nta
}

/// Transpile one Fiducia `ProtectionDomain` into a UPPAAL template: its
/// declarations, then its `Orchestration` printed by [`handler`]. `program`
/// is its program and that program's graphs, if it has processes.
fn transpile_pd(
    pd: &ProtectionDomainDecl,
    names: ProgramView<'_>,
    orchestration: &Orchestration,
    contracts: &ContractTable,
    rings: &IdVec<ChanId, Option<Ring>>,
) -> Template {
    let name = template_name(names.tenv, &pd.name);
    let mut declarations = Vec::new();
    let func = Func::new(contracts);

    // Locals, then process `x: T;` declarations hoisted for the guards to read;
    // the first declaration of a name wins.
    let body = names.body();
    let mut seen_vars: HashSet<&str> = HashSet::new();
    let hoisted = body.processes.iter().flat_map(|p| {
        p.body_vars
            .iter()
            .filter(|v| {
                matches!(
                    v.kind,
                    BodyVarKind::Decl | BodyVarKind::Binder { .. } | BodyVarKind::Param
                )
            })
            .map(|v| (&v.name, &v.ty))
    });
    let locals = names.locals().iter().map(|v| (&v.name, &v.ty));
    for (var, ty) in locals.chain(hoisted) {
        if seen_vars.insert(var) {
            let decl = var_decl(names, ty, var, true);
            declarations.push(ProcLocalDecl::Var(decl));
        }
    }

    // One declared function per contracted function this PD calls, before
    // the event functions that call them: `requires` become `assert`s, the
    // deterministic `ensures` becomes the `return`.
    let mut called = BTreeSet::new();
    for site in call_sites(names.body()) {
        called.insert(site.callee);
    }
    let mut declared: Vec<_> = called
        .into_iter()
        .filter_map(|f| contracts.contract(f))
        .collect();
    declared.sort_by(|a, b| a.name.cmp(&b.name));
    for contract in declared {
        declarations.push(ProcLocalDecl::Fn(pancake_function(contract)));
    }

    // Computation events as template-local functions, called from the
    // update labels `transpile_event` writes.
    for (id, _) in names.body().events.iter_enumerated() {
        declarations.push(ProcLocalDecl::Fn(func.event_function(names, id)));
    }

    // `protected` receives only at its head, on `Sync` channels.
    let buffered =
        queue::Buffered::of(names, [&orchestration.init, &orchestration.notified], rings);
    if !buffered.received.is_empty() {
        declarations.push(queue::awake_decl());
    }
    let graphs: Vec<_> = [&orchestration.init, &orchestration.notified]
        .into_iter()
        .chain(&orchestration.protected)
        .collect();
    declarations.extend(steps::locals(names, &graphs, &buffered, rings));
    if orchestration.protected.is_some() {
        declarations.push(ProcLocalDecl::Var(VarDecl::single(
            TypeExpr::plain(Type::Int),
            call::FROM,
            Some(Expr::Int(0)),
        )));
    }
    let automaton = handler(&pd.name, orchestration, names, &func, &buffered);

    Template {
        name,
        params: Vec::new(),
        declarations,
        locations: automaton.locations,
        init: automaton.init,
        transitions: automaton.transitions,
    }
}

/// A PD's template name: `UpperCamelCase`, `Pd` appended when a struct's
/// typedef has that name (PD `slot`, struct `Slot`), as the two share
/// UPPAAL's global scope.
fn template_name(tenv: &TyEnv, pd_name: &str) -> String {
    let name = upper_camel(pd_name);
    let taken = tenv
        .structs
        .iter_enumerated()
        .any(|(id, _)| typedef_name(tenv, id) == name);
    if taken {
        format!("{name}Pd")
    } else {
        name
    }
}

/// A UPPAAL-safe instance name for a PD: `_pd` appended when the raw name
/// is one of UTAP's keywords (`simulate`, `system`, …).
fn uppaal_safe_name(pd_name: &str) -> String {
    if KEYWORDS.contains(&pd_name) {
        format!("{pd_name}_pd")
    } else {
        pd_name.to_owned()
    }
}

/// Map a `snake_case` identifier to `UpperCamelCase` for a UPPAAL
/// template name (e.g. `eth_outer` → `EthOuter`, `phil0` → `Phil0`).
pub(super) fn upper_camel(snake: &str) -> String {
    let mut out = String::with_capacity(snake.len());
    for segment in snake.split('_') {
        let mut chars = segment.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::upper_camel;

    #[test]
    fn upper_camel_single_segment() {
        assert_eq!(upper_camel("phil0"), "Phil0");
    }

    #[test]
    fn upper_camel_multi_segment() {
        assert_eq!(upper_camel("eth_outer"), "EthOuter");
        assert_eq!(upper_camel("eth_outer_foo"), "EthOuterFoo");
    }

    #[test]
    fn upper_camel_empty() {
        assert_eq!(upper_camel(""), "");
    }
}
