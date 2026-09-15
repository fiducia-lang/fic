//! Fiducia AST → UPPAAL NTA lowering.
//!
//! Two passes:
//! 1. Collect channels and emit global declarations.
//! 2. Walk each PD's `Process:` declarations into a template subgraph.
//!
//! Translation scheme summary (see #102 for the full table):
//! - Bidirectional unbuffered `Chan` → native UPPAAL `chan c;`
//! - Buffered `Async Chan via N` → `int[0,N] c_buf;` counter
//! - Each PD → one `Template`
//! - Computation events → template-local UPPAAL functions; edges that
//!   prefix on the event carry update label `ev();`
//! - Calls to Pancake imports → their contract summary (`ensures retval ==
//!   E`, see `crate::pancake`): `x = io.f(a)` becomes `x = E[a/param];`
//!   and a guard `[io.p(a)]` becomes the predicate's condition. Calls to
//!   C imports stay opaque (a comment, or `0` in a guard — #262).
//! - Process algebra (`Skip` / `Div` / `Prefix` / `Seq` / `Choice` /
//!   `Guard` / `ProcessRef`) → location/transition graph; every location
//!   is urgent, so the untimed LTS cannot idle and liveness queries
//!   (`p --> q`) range over interleavings, not over time divergence

use std::collections::HashMap;
use std::fmt::Write as _;

use anyhow::Result;

use crate::ast::{
    BinaryOp, CExpr, ChannelDecl, ChannelKind, CommKind, Event, EvtDecl, Expr, ExprKind, Fiducia,
    Lit, PdProgram, PrimitiveType, Process, ProcessDecl, ProtectionDomainDecl, Statement, Type,
    UnaryOp, VarDecl,
};
use crate::eval::fold::ConstValue;
use crate::pancake::ContractTable;
use crate::pass::data::check_data;
use crate::platform::microkit::EntryPoints;

use super::ir::{Location, Nta, Template, Transition};

/// Lower a validated Fiducia project to a UPPAAL NTA.
///
/// # Errors
///
/// If a protection domain with a program does not bind both mandatory
/// Microkit entry points (`microkit.init`, `microkit.notified`) — the same
/// conformance the C backend enforces.
///
/// `contracts` supplies the summaries substituted for calls into Pancake
/// imports; pass an empty table for a project without them.
pub fn lower(fiducia: &Fiducia, contracts: &ContractTable) -> Result<Nta> {
    let mut nta = Nta::default();
    let mut ch_template = lower_channel_template();
    let ch_instance = "ChannelAutogen".to_owned();
    let mut channels: HashMap<String, ChannelDecl> = HashMap::default();

    // Pass 0: data-layer constants → global declarations, folded to
    // their values (guard expressions reference them by name).
    if let Ok(env) = check_data(fiducia) {
        for c in &fiducia.system.consts {
            match env.const_values.get(&c.name) {
                Some(ConstValue::Int(v)) => nta
                    .global_declarations
                    .push(format!("const int {} = {v};", c.name)),
                Some(ConstValue::Bool(b)) => nta
                    .global_declarations
                    .push(format!("const bool {} = {b};", c.name)),
                None => {}
            }
        }
    }
    // Shared-memory ghost fields (`gv.<field>` in Pancake contracts) are
    // globals: the one thing every template can see, like the word itself.
    for field in contracts.ghost_fields() {
        nta.global_declarations
            .push(format!("int {field} = 0; // shared-memory ghost field"));
    }

    // Pass 1: channels → global declarations.
    for ch in &fiducia.system.channels {
        lower_channel(&mut nta, ch, &mut ch_template);
        channels.insert(ch.name.clone(), ch.clone());
    }

    // Pass 2: PDs → templates.
    for pd in &fiducia.system.protection_domains {
        let program = fiducia.programs.iter().find(|p| p.pd_name == pd.name);
        let template = lower_pd(pd, program, &channels, contracts)?;
        // Sanitize: avoid UPPAAL 5 reserved words as instance names.
        let instance = uppaal_safe_name(&pd.name);
        nta.instances
            .push(format!("{instance} = {}();", template.name));
        nta.system_processes.push(instance);
        nta.templates.push(template);
    }

    nta.system_processes.push(ch_instance);
    nta.templates.push(ch_template);

    Ok(nta)
}

/// Add the global declaration line(s) for one Fiducia channel.
fn lower_channel(nta: &mut Nta, ch: &ChannelDecl, ch_b: &mut Template) {
    let id = ch_b.init.clone();
    match &ch.buffer {
        None => {
            // Unbuffered channel — pure rendezvous in UPPAAL.
            match &ch.kind {
                /*
                Add channels to the Channel template
                for each channel:
                    that has no _c prefix or suffix : ignore (synchronous, no channel needed)
                    that ends in _c : Add a boolean <chan>_c_rx to the Channel local decls
                        Add a transition to the Channel template, with synchronization <chan>_c?
                        and update <chan>_rx = 1.
                    that begins with c_ : Add a transition to the Channel template with sync c_<chan>! and
                    guard <chan>_rx, and update <chan>_rx = 0.
                */
                ChannelKind::SyncUni => {
                    nta.global_declarations.push(format!("chan {};", ch.name));
                }
                ChannelKind::AsyncUni | ChannelKind::AsyncBi => {
                    nta.global_declarations.push(format!("chan {}_c;", ch.name));
                    ch_b.declarations.push(format!("bool {}_c_rx;", ch.name));
                    ch_b.transitions.push(Transition {
                        source: id.clone(),
                        target: id.clone(),
                        guard: None,
                        sync: Some(format!("{}_c?", ch.name).to_owned()),
                        update: Some(format!("{}_c_rx := 1", ch.name).to_owned()),
                        select: None,
                    });
                    nta.global_declarations.push(format!("chan c_{};", ch.name));
                    ch_b.transitions.push(Transition {
                        source: id.clone(),
                        target: id.clone(),
                        guard: Some(format!("{}_c_rx", ch.name).to_owned()),
                        sync: Some(format!("c_{}!", ch.name).to_owned()),
                        update: Some(format!("{}_c_rx := 0", ch.name).to_owned()),
                        select: None,
                    });
                } // ChannelKind::AsyncBi => {
                  //     nta.global_declarations.push(format!("chan {}_{}_{}_c;", ch.name, ch.sender, ch.receiver));
                  //     ch_b.declarations.push(format!("bool {}_{}_{}_c_rx;", ch.name, ch.sender, ch.receiver));
                  //     ch_b.transitions.push(Transition {
                  //         source: id.clone(),
                  //         target: id.clone(),
                  //         guard: None,
                  //         sync: Some(format!("{}_{}_{}_c?", ch.name, ch.sender, ch.receiver)),
                  //         update: Some(format!("{}_{}_{}_c_rx := 1", ch.name, ch.sender, ch.receiver))
                  //     });

                  //     nta.global_declarations.push(format!("chan {}_{}_{}_c;", ch.name, ch.receiver, ch.sender));
                  //     ch_b.declarations.push(format!("bool {}_{}_{}_c_rx;", ch.name, ch.receiver, ch.sender));
                  //     ch_b.transitions.push(Transition {
                  //         source: id.clone(),
                  //         target: id.clone(),
                  //         guard: None,
                  //         sync: Some(format!("{}_{}_{}_c?", ch.name, ch.receiver, ch.sender)),
                  //         update: Some(format!("{}_{}_{}_c_rx := 1", ch.name, ch.receiver, ch.sender))
                  //     });

                  //     nta.global_declarations.push(format!("chan c_{}_{}_{};", ch.name, ch.sender, ch.receiver));
                  //     ch_b.transitions.push(Transition {
                  //         source: id.clone(),
                  //         target: id.clone(),
                  //         guard: Some(format!("{}_{}_{}_c_rx", ch.name,  ch.sender, ch.receiver)),
                  //         sync: Some(format!("c_{}_{}_{}!", ch.name, ch.sender, ch.receiver)),
                  //         update: Some(format!("{}_{}_{}_c_rx := 0", ch.name, ch.sender, ch.receiver))
                  //     });

                  //     nta.global_declarations.push(format!("chan c_{}_{}_{};", ch.name, ch.receiver, ch.sender));
                  //     ch_b.transitions.push(Transition {
                  //         source: id.clone(),
                  //         target: id.clone(),
                  //         guard: Some(format!("{}_{}_{}_c_rx", ch.name, ch.receiver, ch.sender)),
                  //         sync: Some(format!("c_{}_{}_{}!", ch.name, ch.receiver, ch.sender)),
                  //         update: Some(format!("{}_{}_{}_c_rx := 0", ch.name, ch.receiver, ch.sender))
                  //     });
                  // }
            }
        }
        Some(_) => {
            // Buffered channels (Async ... via N) need a counter
            // encoding. The capacity is not yet surfaced through the
            // AST in a form usable here; defer until the first demo
            // exercises this path. Until then, leave a placeholder
            // comment so the omission is visible in the generated XML.
            nta.global_declarations.push(format!(
                "// TODO: buffered chan `{}` not yet translated",
                ch.name
            ));
        }
    }
}

/// Collect all `Process::Decl` nodes reachable from `p`, walking
/// recursively into `Seq`, `Choice`, `Guard`, and `Prefix`.
fn collect_proc_decls(p: &Process) -> Vec<&VarDecl> {
    let mut out = Vec::new();
    collect_proc_decls_inner(p, &mut out);
    out
}

fn collect_proc_decls_inner<'a>(p: &'a Process, out: &mut Vec<&'a VarDecl>) {
    match p {
        Process::Decl(v) => out.push(v),
        Process::Seq(items) => {
            for i in items {
                collect_proc_decls_inner(i, out);
            }
        }
        Process::Choice { branches, default } => {
            for b in branches {
                collect_proc_decls_inner(b, out);
            }
            if let Some(d) = default {
                collect_proc_decls_inner(d, out);
            }
        }
        Process::Guard(_, inner) | Process::Prefix(_, inner) => {
            collect_proc_decls_inner(inner, out);
        }
        Process::Skip | Process::Div | Process::ProcessRef { .. } => {}
    }
}

/// Lower one Fiducia `ProtectionDomain` into a UPPAAL template,
/// walking the matching `Process:` declarations to populate locations
/// and transitions.
fn lower_pd<'a>(
    pd: &'a ProtectionDomainDecl,
    program: Option<&PdProgram>,
    channels: &HashMap<String, ChannelDecl>,
    contracts: &'a ContractTable,
) -> Result<Template> {
    let template_name = upper_camel(&pd.name);
    let mut builder = TemplateBuilder::new(template_name, &pd.name, contracts);

    let processes: &[ProcessDecl] = match program {
        Some(p) => &p.program.processes,
        None => &[],
    };
    let vars: &[VarDecl] = match program {
        Some(p) => &p.program.vars,
        None => &[],
    };
    let events: &[EvtDecl] = match program {
        Some(p) => &p.program.events,
        None => &[],
    };

    // Top-level vars become template-local declarations.
    // Process-body Decl nodes (e.g. `rx1: bool;` inside a proc) are also
    // hoisted here — they have no control-flow impact but are referenced
    // by guard expressions on transitions.
    let mut seen_vars: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let fmt_var = |v: &VarDecl| match &v.type_name {
        // Arrays declare without a scalar initialiser: `int buf[16];`.
        Type::Array { .. } => format!(
            "{} {}{};",
            uppaal_type(&v.type_name),
            v.var_name,
            array_suffix(&v.type_name)
        ),
        _ => format!(
            "{} {} = {};",
            uppaal_type(&v.type_name),
            v.var_name,
            uppaal_default(&v.type_name)
        ),
    };

    for v in vars {
        if seen_vars.insert(v.var_name.as_str()) {
            builder.declarations.push(fmt_var(v));
        }
    }
    for proc in processes {
        for v in collect_proc_decls(&proc.body) {
            if seen_vars.insert(v.var_name.as_str()) {
                builder.declarations.push(fmt_var(v));
            }
        }
    }

    // Computation events become template-local functions; transitions
    // that fire the event carry update label `name();` (see
    // `lower_event`). Body statements translate per `Summaries::stmt`,
    // which substitutes Pancake contract summaries for calls.
    for ev in events {
        let (function, selects) = builder.summaries.event_function(ev);
        builder.declarations.push(function);
        builder.event_selects.insert(ev.name.clone(), selects);
    }

    // First pass: register a head location for every named process so
    // that ProcessRef edges can refer to it.
    for decl in processes {
        let head_id = format!("{}_{}", pd.name, decl.name);
        builder.locations.push(Location {
            id: head_id.clone(),
            name: uppaal_safe_location(&decl.name),
            urgent: true,
        });
        builder.process_heads.insert(decl.name.clone(), head_id);
    }

    // A PD with no processes (declared in the `.fis` without a `.fi`, or a
    // pure-mapping PD) has no entry points — emit a stub `Init` location so
    // the template still loads, and stop.
    if processes.is_empty() {
        let id = format!("{}_init", pd.name);
        builder.locations.push(Location {
            id: id.clone(),
            name: "Init".to_string(),
            urgent: true,
        });
        return Ok(Template {
            name: builder.template_name,
            declarations: builder.declarations,
            locations: builder.locations,
            init: id,
            transitions: builder.transitions,
        });
    }

    // Entry points are resolved strictly — the same conformance the C backend
    // requires: a PD with a program must bind both `microkit.init` and
    // `microkit.notified`. (Non-empty `processes` come from a program.)
    let prog = &program
        .expect("non-empty processes imply a program")
        .program;
    let entries = EntryPoints::resolve(&pd.name, prog)?;

    // Second pass: walk each body from its head. Composing init → notified:
    // when the `microkit.init` process terminates (√), wire its tail location
    // to the `microkit.notified` head so boot falls through into the event
    // loop — mirroring the C backend, whose `init()` arms `notified()`.
    // Without this edge the init branch dead-ends and the system deadlocks
    // once the peer replies.
    for decl in processes {
        let head = builder.process_heads[&decl.name].clone();
        let result = builder.walk(&head, &decl.body, None, channels);
        if decl.name == entries.init.name {
            if let WalkResult::Ended(tail) = result {
                let notified_head = builder.process_heads[&entries.notified.name].clone();
                builder.transitions.push(Transition {
                    source: tail,
                    target: notified_head,
                    ..Transition::default()
                });
            }
        }
    }

    // The template's initial location is the `microkit.init` process head.
    let init = builder.process_heads[&entries.init.name].clone();

    Ok(Template {
        name: builder.template_name,
        declarations: builder.declarations,
        locations: builder.locations,
        init,
        transitions: builder.transitions,
    })
}

fn lower_channel_template() -> Template {
    let no_contracts = ContractTable::default();
    let mut ch: TemplateBuilder<'_> = TemplateBuilder::new(
        "ChannelAutogen".to_owned(),
        "channel_autogen",
        &no_contracts,
    );

    let init = "InitChannel".to_owned();

    ch.locations.push(Location {
        id: init.clone(),
        name: "Init".to_string(),
        urgent: true,
    });

    // Ok(
    Template {
        name: ch.template_name,
        declarations: ch.declarations,
        locations: ch.locations,
        init,
        transitions: ch.transitions,
    }
    // )
}

/// Outcome of walking a sub-process from a given location.
#[derive(Debug, Clone)]
enum WalkResult {
    /// Walk fell through to a tail location (e.g. after a `Prefix`,
    /// or a `Skip` that just stays at the current location).
    Ended(String),
    /// Walk transferred control via a `ProcessRef` — there is no
    /// continuation in the local sub-graph.
    Returned,
    /// Walk entered a `Div` divergence loop — no continuation.
    Diverged,
}

struct TemplateBuilder<'a> {
    template_name: String,
    pd_name: &'a str,
    /// Expression translator for this PD (substitutes Pancake summaries).
    summaries: Summaries<'a>,
    /// Per event: the `select` variables its function takes, one per
    /// non-deterministic Pancake call in its body (see [`SelectVar`]).
    event_selects: HashMap<String, Vec<SelectVar>>,
    declarations: Vec<String>,
    locations: Vec<Location>,
    transitions: Vec<Transition>,
    process_heads: HashMap<String, String>,
    div_loc_id: Option<String>,
    counter: u32,
}

impl<'a> TemplateBuilder<'a> {
    fn new(template_name: String, pd_name: &'a str, contracts: &'a ContractTable) -> Self {
        Self {
            template_name,
            pd_name,
            summaries: Summaries {
                pd: pd_name,
                contracts,
            },
            event_selects: HashMap::new(),
            declarations: Vec::new(),
            locations: Vec::new(),
            transitions: Vec::new(),
            process_heads: HashMap::new(),
            div_loc_id: None,
            counter: 0,
        }
    }

    /// Reserve a fresh, deterministic location id (deterministic so
    /// snapshot tests are stable across runs).
    fn fresh_id(&mut self, hint: &str) -> String {
        let id = format!("{}_{}_{}", self.pd_name, hint, self.counter);
        self.counter += 1;
        id
    }

    /// Lazily create the (single) `Div` location for this template
    /// and return its id.
    fn ensure_div(&mut self) -> String {
        if let Some(id) = &self.div_loc_id {
            return id.clone();
        }
        let id = format!("{}_div", self.pd_name);
        self.locations.push(Location {
            id: id.clone(),
            name: "Div".to_string(),
            urgent: true,
        });
        // Self-loop: divergence is exactly the inability to make
        // observable progress.
        self.transitions.push(Transition {
            source: id.clone(),
            target: id.clone(),
            ..Transition::default()
        });
        self.div_loc_id = Some(id.clone());
        id
    }

    fn add_step(&mut self) -> String {
        let id = self.fresh_id("step");
        self.locations.push(Location {
            id: id.clone(),
            name: format!("L{}", self.counter - 1),
            urgent: true,
        });
        id
    }

    /// Walk one process expression, threading a "current location"
    /// and an optional pending guard onto the next emitted edge.
    fn walk(
        &mut self,
        current: &str,
        p: &Process,
        pending: Option<String>,
        channels: &HashMap<String, ChannelDecl>,
    ) -> WalkResult {
        match p {
            Process::Skip => WalkResult::Ended(current.to_string()),
            Process::Div => {
                let div = self.ensure_div();
                self.transitions.push(Transition {
                    source: current.to_string(),
                    target: div,
                    guard: pending,
                    ..Transition::default()
                });
                WalkResult::Diverged
            }
            Process::Prefix(event, rest) => {
                let next = self.add_step();
                let (sync, mut update) = lower_event(event, channels);
                let mut guard = pending;
                let mut select = None;
                // A computation event with non-deterministic Pancake calls
                // takes their values as parameters, bound by a `select` on
                // this edge: the environment's choice, made before the
                // guard and the update are evaluated.
                if let Event::CPEvent { name, .. } = event {
                    if let Some(vars) = self.event_selects.get(name).filter(|v| !v.is_empty()) {
                        let decls: Vec<String> = vars
                            .iter()
                            .map(|v| format!("{} : int[{},{}]", v.name, v.lo, v.hi))
                            .collect();
                        let names: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
                        select = Some(decls.join(", "));
                        update = Some(format!("{name}({})", names.join(", ")));
                        for v in vars {
                            if let Some(g) = &v.guard {
                                guard = combine_guards(guard, Some(g.clone()));
                            }
                        }
                    }
                }
                self.transitions.push(Transition {
                    source: current.to_string(),
                    target: next.clone(),
                    guard,
                    sync,
                    update,
                    select,
                });
                self.walk(&next, rest, None, channels)
            }
            Process::Seq(parts) => {
                let mut cur = current.to_string();
                let mut pending = pending;
                for piece in parts {
                    match self.walk(&cur, piece, pending.take(), channels) {
                        WalkResult::Ended(next) => cur = next,
                        non_falling => return non_falling,
                    }
                }
                WalkResult::Ended(cur)
            }
            Process::ProcessRef { name, .. } => {
                if let Some(head) = self.process_heads.get(name).cloned() {
                    self.transitions.push(Transition {
                        source: current.to_string(),
                        target: head,
                        guard: pending,
                        ..Transition::default()
                    });
                    WalkResult::Returned
                } else {
                    // Unknown process name — emit a divergence so the
                    // model is still well-formed; validation should
                    // have caught this earlier.
                    let div = self.ensure_div();
                    self.transitions.push(Transition {
                        source: current.to_string(),
                        target: div,
                        guard: pending,
                        ..Transition::default()
                    });
                    WalkResult::Diverged
                }
            }
            Process::Choice { branches, default } => {
                for b in branches {
                    self.walk(current, b, pending.clone(), channels);
                }
                if let Some(d) = default {
                    let neg = self.summaries.default_guard(branches);
                    let combined = combine_guards(pending, neg);
                    self.walk(current, d, combined, channels);
                }
                // Branches generally end via ProcessRef back to a head
                // location (the philosophers shape) or via Skip on a
                // dead-end leaf. There is no single "post-Choice"
                // location to fall through to — callers in `Seq` will
                // hit `Returned` and stop.
                WalkResult::Returned
            }
            Process::Guard(expr, inner) => {
                let g = self.summaries.guard(expr);
                let combined = combine_guards(pending, Some(g));
                self.walk(current, inner, combined, channels)
            }
            Process::Decl(_) => {
                // Variable declarations have no control-flow impact in the LTS.
                WalkResult::Ended(current.to_string())
            }
        }
    }
}

/// Combine two optional guards with logical AND.
fn combine_guards(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (None, None) => None,
        (Some(x), None) | (None, Some(x)) => Some(x),
        (Some(a), Some(b)) => Some(format!("({a}) && ({b})")),
    }
}

/// Lower one event use-site to its UPPAAL transition labels:
/// `(synchronisation, update)`.
fn lower_event(
    event: &Event,
    channels: &HashMap<String, ChannelDecl>,
) -> (Option<String>, Option<String>) {
    match event {
        Event::CMEvent {
            channel,
            kind: CommKind::Send { .. },
        } => {
            let ch: &ChannelDecl = channels.get(channel).expect("Unknown channel type");
            let ch_kind = ch.kind;
            // let ch_tx = ch.sender.clone();
            // let ch_rx = ch.receiver.clone();
            match ch_kind {
                ChannelKind::SyncUni => (Some(format!("{channel}!")), None),
                ChannelKind::AsyncUni | ChannelKind::AsyncBi => {
                    (Some(format!("{channel}_c!")), None)
                } // ChannelKind::AsyncBi => (Some(format!("{channel}_{ch_tx}_{ch_rx}_c!")), None),
            }
        }
        Event::CMEvent {
            channel,
            kind: CommKind::Recv { .. },
        } => {
            let ch: &ChannelDecl = channels.get(channel).expect("Unknown channel type");
            let ch_kind = ch.kind;
            // let ch_tx = ch.sender.clone();
            // let ch_rx = ch.receiver.clone();
            match ch_kind {
                ChannelKind::SyncUni => (Some(format!("{channel}?")), None),
                ChannelKind::AsyncUni | ChannelKind::AsyncBi => {
                    (Some(format!("c_{channel}?")), None)
                } // ChannelKind::AsyncBi => (Some(format!("c_{channel}_{ch_rx}_{ch_tx}?")), None),
            }
        }
        Event::CPEvent { name, .. } => {
            // Computation events translate to a call into the
            // template-local function declared from the matching
            // CompEventDecl. The function body carries the assignments
            // from the Fiducia event body. UPPAAL assignment labels
            // are expressions (not statements), so no trailing `;`.
            (None, Some(format!("{name}()")))
        }
        Event::IEVENT { .. } => {
            // Not exercised by either philosophers variant; the
            // counter encoding lands alongside buffered channels.
            (None, None)
        }
    }
}

/// Expression context. UPPAAL wants booleans in guards and as operands of
/// `&&`/`||`/`!`, and integers elsewhere; it decides how a Pancake call's
/// summary is rendered (a `c ? 1 : 0` predicate becomes plain `c` in
/// boolean position, see [`crate::pancake::contract::Term::to_uppaal_bool`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cx {
    Bool,
    Int,
}

/// What translating one event body accumulates besides its statements: the
/// `select` variables its edge must bind, and the ghost-field updates the
/// calls in the statement being translated perform (emitted before it).
#[derive(Default)]
struct EventCx {
    selects: Vec<SelectVar>,
    effects: Vec<String>,
}

impl EventCx {
    /// The pending effect lines, one per line at statement indentation.
    fn take_effects(&mut self) -> String {
        let mut out = String::new();
        for line in self.effects.drain(..) {
            out.push_str(&line);
            out.push_str("\n    ");
        }
        out
    }
}

/// One UPPAAL `select` variable: the value of a non-deterministic Pancake
/// call inside an event, chosen by the environment on the event's edge and
/// passed into the event function as a parameter.
#[derive(Debug, Clone)]
struct SelectVar {
    /// Variable (and parameter) name, `sel_<n>`.
    name: String,
    /// Inclusive lower bound of the `int[lo,hi]` range.
    lo: i128,
    /// Inclusive upper bound.
    hi: i128,
    /// Extra edge guard narrowing a non-contiguous set, if needed.
    guard: Option<String>,
}

/// Renders expressions and event bodies for one PD, substituting the
/// contract summary of every call into a Pancake import (`crate::pancake`).
/// Every guard string — branch guards and the negated default — passes
/// through here, so substitution happens in exactly one place.
struct Summaries<'a> {
    pd: &'a str,
    contracts: &'a ContractTable,
}

impl Summaries<'_> {
    /// Translate one `evt` declaration into a template-local UPPAAL
    /// function. Assignments translate directly; a call whose value is
    /// discarded has no model effect and lands as a comment (with its
    /// contract, for traceability, when it is a Pancake call), so the
    /// algebra still records that the event fired.
    ///
    /// Returns the function and the `select` variables it takes as
    /// parameters, one per non-deterministic Pancake call whose value the
    /// body uses; the edge firing the event binds them (see
    /// `TemplateBuilder::walk`).
    fn event_function(&self, ev: &EvtDecl) -> (String, Vec<SelectVar>) {
        let mut ecx = EventCx::default();
        let mut body = String::new();
        for stmt in &ev.body {
            body.push_str("    ");
            body.push_str(&self.stmt(stmt, &mut ecx));
            body.push('\n');
        }
        let params = ecx
            .selects
            .iter()
            .map(|v| format!("int {}", v.name))
            .collect::<Vec<_>>()
            .join(", ");
        (
            format!("void {}({params}) {{\n{body}}}", ev.name),
            ecx.selects,
        )
    }

    /// One statement. Ghost-field updates performed by the calls it
    /// contains come first, so `x = io.f(a)` where `f` also writes `gv.g`
    /// becomes `g = …; x = …;`.
    fn stmt(&self, s: &Statement, ecx: &mut EventCx) -> String {
        match s {
            Statement::Decl(d) => format!(
                "{} {}{};",
                uppaal_type(&d.type_name),
                d.var_name,
                array_suffix(&d.type_name)
            ),
            Statement::Assign(a) => {
                let rhs = self.expr(&a.rhs, Cx::Int, ecx);
                format!("{}{} = {rhs};", ecx.take_effects(), a.var_name)
            }
            Statement::Call(c) => {
                let Some(contract) = self.contracts.contract(self.pd, &c.alias, &c.fn_name) else {
                    return format!("// {}.{}();", c.alias, c.fn_name);
                };
                // Bind the arguments so the effects can be rendered; the
                // return value is discarded.
                let args: Vec<String> = c.args.iter().map(|a| self.expr(a, Cx::Int, ecx)).collect();
                if let Ok(bound) = contract.bind(&args) {
                    Self::push_effects(contract, &bound, c, ecx);
                }
                let mut out = ecx.take_effects();
                if contract.effects.is_empty() {
                    let _ = write!(
                        out,
                        "// {}.{}(): Pancake call, no model state",
                        c.alias, c.fn_name
                    );
                    for clause in &contract.clause_texts {
                        out.push_str("\n    //   ");
                        out.push_str(clause);
                    }
                } else {
                    let _ = write!(
                        out,
                        "// {}.{}(): effects above are its contract's",
                        c.alias, c.fn_name
                    );
                }
                out
            }
        }
    }

    /// Queue a call's ghost-field updates (`ensures gv.f == E`) as
    /// assignments over the bound arguments.
    fn push_effects(
        contract: &crate::pancake::contract::FnContract,
        bound: &HashMap<&str, String>,
        c: &CExpr,
        ecx: &mut EventCx,
    ) {
        for effect in &contract.effects {
            ecx.effects.push(format!(
                "{} = {}; // {}.{}(): {}",
                effect.field,
                effect.value.to_uppaal(bound),
                c.alias,
                c.fn_name,
                effect.clause
            ));
        }
    }

    /// A process guard: boolean context. Guards cannot bind `select`
    /// variables or carry effects (both are rejected by the contract
    /// checks), so anything that slipped through renders as the opaque stub
    /// and any queued effect is dropped.
    fn guard(&self, e: &Expr) -> String {
        let mut none = EventCx::default();
        self.expr(e, Cx::Bool, &mut none)
    }

    /// Compute the "default" guard for a `Choice`: the negation of the
    /// disjunction of each branch's head guard. Returns `None` if the
    /// resulting guard is the trivial `true` (no branches), or
    /// `Some("false".into())` (or equivalent) if any branch has no head
    /// guard (since an unguarded branch is always enabled, making the
    /// default unreachable).
    fn default_guard(&self, branches: &[Process]) -> Option<String> {
        let mut guards: Vec<String> = Vec::new();
        for b in branches {
            match self.head_guard(b) {
                Some(g) => guards.push(g),
                None => return Some("false".to_string()),
            }
        }
        if guards.is_empty() {
            None
        } else {
            Some(format!("!({})", guards.join(" || ")))
        }
    }

    /// Extract the head guard of a process (the guard that gates entering
    /// it), or `None` if the process is unguarded at its head.
    fn head_guard(&self, p: &Process) -> Option<String> {
        match p {
            Process::Guard(expr, _) => Some(self.guard(expr)),
            _ => None,
        }
    }

    fn expr(&self, e: &Expr, cx: Cx, ecx: &mut EventCx) -> String {
        match &e.kind {
            ExprKind::Lit(Lit::Bool(b)) => b.to_string(),
            ExprKind::Lit(Lit::Int(n)) => n.to_string(),
            ExprKind::Lit(Lit::Hex(n)) => format!("{n:#x}"),
            ExprKind::Var(name) => name.clone(),
            ExprKind::Call(c) => self.call(c, cx, ecx),
            ExprKind::Sizeof(_) => "/* sizeof */ 0".to_string(),
            ExprKind::Unary { op, operand } => {
                let (sym, inner) = match op {
                    UnaryOp::Neg => ("-", Cx::Int),
                    UnaryOp::Not => ("!", Cx::Bool),
                    UnaryOp::BitNot => ("~", Cx::Int),
                };
                format!("{sym}({})", self.expr(operand, inner, ecx))
            }
            ExprKind::Field { expr, field } => {
                format!("({}).{}", self.expr(expr, Cx::Int, ecx), field)
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let (sym, inner) = match op {
                    BinaryOp::Add => ("+", Cx::Int),
                    BinaryOp::Sub => ("-", Cx::Int),
                    BinaryOp::Mul => ("*", Cx::Int),
                    BinaryOp::Div => ("/", Cx::Int),
                    BinaryOp::Mod => ("%", Cx::Int),
                    BinaryOp::Eq => ("==", Cx::Int),
                    BinaryOp::Ne => ("!=", Cx::Int),
                    BinaryOp::Lt => ("<", Cx::Int),
                    BinaryOp::Le => ("<=", Cx::Int),
                    BinaryOp::Gt => (">", Cx::Int),
                    BinaryOp::Ge => (">=", Cx::Int),
                    BinaryOp::And => ("&&", Cx::Bool),
                    BinaryOp::Or => ("||", Cx::Bool),
                    BinaryOp::BitAnd => ("&", Cx::Int),
                    BinaryOp::BitOr => ("|", Cx::Int),
                    BinaryOp::BitXor => ("^", Cx::Int),
                    BinaryOp::Shl => ("<<", Cx::Int),
                    BinaryOp::Shr => (">>", Cx::Int),
                };
                format!(
                    "({}) {} ({})",
                    self.expr(lhs, inner, ecx),
                    sym,
                    self.expr(rhs, inner, ecx)
                )
            }
        }
    }

    /// A call in expression position. A Pancake import's call is replaced by
    /// its contract summary with the rendered arguments substituted for the
    /// parameters; any other import stays opaque (`0`, as before — #262).
    /// The contract checks in `crate::pancake` guarantee a summary exists and
    /// the arity matches for every value-position call, so the fallbacks
    /// below are unreachable for validated projects.
    ///
    /// A call whose contract only bounds `retval` to a finite set becomes a
    /// fresh `select` variable (in value position — the checks reject it in
    /// a guard): the model lets the environment pick any admitted value.
    fn call(&self, c: &CExpr, cx: Cx, ecx: &mut EventCx) -> String {
        let Some(contract) = self.contracts.contract(self.pd, &c.alias, &c.fn_name) else {
            return format!("/* {}.{}() */ 0", c.alias, c.fn_name);
        };
        let args: Vec<String> = c.args.iter().map(|a| self.expr(a, Cx::Int, ecx)).collect();
        let Ok(bound) = contract.bind(&args) else {
            return format!("/* {}.{}(): arity mismatch */ 0", c.alias, c.fn_name);
        };
        Self::push_effects(contract, &bound, c, ecx);
        if let Some(summary) = &contract.summary {
            return match cx {
                Cx::Bool => summary.to_uppaal_bool(&bound),
                Cx::Int => summary.to_uppaal(&bound),
            };
        }
        if let (Some(nondet), Cx::Int) = (&contract.nondet, cx) {
            let name = format!("sel_{}", ecx.selects.len());
            let (lo, hi) = nondet.bounds();
            let guard = nondet.select_guard(&name);
            ecx.selects.push(SelectVar {
                name: name.clone(),
                lo,
                hi,
                guard,
            });
            return name;
        }
        format!(
            "/* {}.{}(): no deterministic contract */ 0",
            c.alias, c.fn_name
        )
    }
}

/// Map a Fiducia type to a UPPAAL scalar type. UPPAAL has only
/// `bool` and `int` (with optional ranges), so all integer widths
/// collapse to `int`.
fn uppaal_type(t: &Type) -> &'static str {
    match t {
        Type::Primitive(PrimitiveType::Bool) => "bool",
        Type::Primitive(_) | Type::Struct(_) => "int",
        // UPPAAL has arrays (`int a[N]`); the element type is the scalar here
        // and the `[N]` dimension is emitted on the declarator (`array_suffix`).
        Type::Array { elem, .. } => uppaal_type(elem),
    }
}

/// UPPAAL array dimension suffix for the declarator (`[N]`), or empty for a
/// scalar. `byte buf[16]` in Fiducia becomes `int buf[16];` in UPPAAL.
fn array_suffix(t: &Type) -> String {
    match t {
        Type::Array { size, .. } => format!("[{size}]"),
        _ => String::new(),
    }
}

/// Default initialiser for a Fiducia type when emitting a UPPAAL
/// global / template-local variable. `bool` → `false`; everything
/// else → `0`.
fn uppaal_default(t: &Type) -> &'static str {
    match t {
        Type::Primitive(PrimitiveType::Bool) => "false",
        _ => "0",
    }
}

/// UPPAAL 5 keywords that are illegal as process/instance/location
/// identifiers.
const UPPAAL_KEYWORDS: &[&str] = &[
    "simulate",
    "system",
    "process",
    "state",
    "init",
    "trans",
    "guard",
    "sync",
    "assign",
    "urgent",
    "committed",
    "broadcast",
    "chan",
    "clock",
    "int",
    "bool",
    "void",
    "const",
    "meta",
    "for",
    "while",
    "do",
    "if",
    "else",
    "return",
    "true",
    "false",
    "deadlock",
    "not",
    "and",
    "or",
    "imply",
];

/// Return a UPPAAL-safe instance name for a PD, appending `_pd` when
/// the raw name is a UPPAAL 5 reserved keyword (e.g. `simulate`).
fn uppaal_safe_name(pd_name: &str) -> String {
    if UPPAAL_KEYWORDS.contains(&pd_name) {
        format!("{pd_name}_pd")
    } else {
        pd_name.to_owned()
    }
}

/// Return a UPPAAL-safe location display name: `proc init`'s head
/// location would otherwise render as the keyword `init`.
fn uppaal_safe_location(name: &str) -> String {
    if UPPAAL_KEYWORDS.contains(&name) {
        upper_camel(name)
    } else {
        name.to_owned()
    }
}

/// Map a `snake_case` identifier to `UpperCamelCase` for a UPPAAL
/// template name (e.g. `eth_outer` → `EthOuter`, `phil0` → `Phil0`).
fn upper_camel(snake: &str) -> String {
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
    use super::{lower, upper_camel};
    use crate::ast::{Fiducia, PdProgram};
    use crate::pancake::contracts_from_explore;
    use crate::parser::{parse_program, parse_system};

    const LISTING: &str = r#"# initial pancake program

(1 func main () (return (Const 0x0)))

(1 func say_ping ()
   (seq
      (ext_call dbg (Const 0x0) (Const 0x0) (Const 0x0) (Const 0x1))
      (return (Const 0x0))))

(1 func tally ((r : 1))
   (seq
      (annot "@" " requires 0 <= r && r < 5 ")
      (annot "@" " ensures retval == r + 1 ")
      (return (Add (Var local r) (Const 0x1)))))

(1 func keep_playing ((r : 1))
   (seq
      (annot "@" " requires 0 <= r ")
      (annot "@" " ensures retval == (r < 5 ? 1 : 0) ")
      (return (Less (Var local r) (Const 0x5)))))
"#;

    const SOURCE: &str =
        "export fun 1 say_ping() { return 0; }\nexport fun 1 tally(1 r) { return r + 1; }\n\
                          export fun 1 keep_playing(1 r) { return r < 5; }\n";

    #[test]
    fn pancake_summaries_replace_calls_in_events_and_guards() {
        let system = parse_system(
            "const ROUNDS: int = 5;\nProtectionDomain ping(100);\nProtectionDomain pong(101);\n\
             Chan ball = ping <-> pong;\nSystem = ping ||| pong;",
        )
        .unwrap();
        let program = parse_program(
            r#"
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
"#,
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "ping".to_string(),
                program,
            }],
        };
        let table =
            contracts_from_explore(&fiducia, |_| Ok((LISTING.to_string(), SOURCE.to_string())))
                .unwrap();

        let nta = lower(&fiducia, &table).unwrap();
        let ping = nta.templates.iter().find(|t| t.name == "Ping").unwrap();
        let decls = ping.declarations.join("\n");
        assert!(decls.contains("rounds = (rounds) + (1);"), "{decls}");
        assert!(
            decls.contains("// io.say_ping(): Pancake call, no model state"),
            "{decls}"
        );
        let guards: Vec<&str> = ping
            .transitions
            .iter()
            .filter_map(|t| t.guard.as_deref())
            .collect();
        // `default Skip` adds no edge (the completed rally is the intended
        // quiescent state), so the predicate is the template's only guard.
        assert_eq!(guards, vec!["(rounds) < (5)"]);

        // Without contracts the same calls are opaque, as for C imports.
        let nta = lower(&fiducia, &Default::default()).unwrap();
        let ping = nta.templates.iter().find(|t| t.name == "Ping").unwrap();
        assert!(ping
            .declarations
            .join("\n")
            .contains("rounds = /* io.tally() */ 0;"));
    }

    /// A Pancake call whose value is discarded changes no model state, but
    /// the event function records the contract so a reader can see what the
    /// model is (and is not) assuming.
    #[test]
    fn effect_only_pancake_call_keeps_its_contract_as_a_comment() {
        let system = parse_system(
            "ProtectionDomain ping(100);\nProtectionDomain pong(101);\n\
             Chan ball = ping <-> pong;",
        )
        .unwrap();
        let program = parse_program(
            r#"
import "pingpong.pnk" as io;
evt bump: io.tally(1);
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ball?x -> bump -> Skip; }
"#,
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "ping".to_string(),
                program,
            }],
        };
        let table =
            contracts_from_explore(&fiducia, |_| Ok((LISTING.to_string(), SOURCE.to_string())))
                .unwrap();
        let nta = lower(&fiducia, &table).unwrap();
        let decls = nta
            .templates
            .iter()
            .find(|t| t.name == "Ping")
            .unwrap()
            .declarations
            .join("\n");
        assert!(
            decls.contains("// io.tally(): Pancake call, no model state"),
            "{decls}"
        );
        assert!(decls.contains("//   requires 0 <= r && r < 5"), "{decls}");
        assert!(decls.contains("//   ensures retval == r + 1"), "{decls}");
    }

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

    /// Ghost fields of the shared-memory model become globals; a contract's
    /// `ensures gv.f == E` is an update in the caller's event function and
    /// `ensures retval == gv.f` a read — the word's value flows through the
    /// model even though the word itself is not mapped into it.
    #[test]
    fn ghost_fields_are_globals_written_and_read_by_events() {
        const LISTING: &str = r#"# initial pancake program

(1 func main () (return (Const 0x0)))

(1 func write_command ((k : 1))
   (seq
      (annot "@" " requires acc(gv.cmd_val) ")
      (annot "@" " ensures acc(gv.cmd_val) ")
      (annot "@" " ensures gv.cmd_val == k ")
      (shared_mem_store word (Const 0x2002000) (Var local k))
      (return (Const 0x0))))

(1 func read_command ()
   (seq
      (annot "@" " requires acc(gv.cmd_val, 1/2) ")
      (annot "@" " ensures acc(gv.cmd_val, 1/2) ")
      (annot "@" " ensures retval == gv.cmd_val ")
      (dec (1 c := (Const 0x0))
         (seq
            (shared_mem_load word local c (Const 0x2002000))
            (return (Var local c))))))
"#;
        const SOURCE: &str = "export fun 1 write_command(1 k) { return 0; }\n\
                              export fun 1 read_command() { return 0; }\n";

        let system = parse_system(
            "ProtectionDomain keypad(100);\nProtectionDomain pump(101);\n\
             Chan ready = keypad --> pump;",
        )
        .unwrap();
        let keypad = parse_program(
            r#"
import "ivpump.pnk" as io;
key: int;
evt publish: io.write_command(key);
@bind(microkit.init)
proc Init() { publish -> ready!0 -> Skip; }
@bind(microkit.notified)
proc Notified() { ready?x -> Notified(); }
"#,
        )
        .unwrap();
        let pump = parse_program(
            r#"
import "ivpump.pnk" as io;
cmd: int;
evt take: cmd = io.read_command();
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ready?x -> take -> Notified(); }
"#,
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: vec![
                PdProgram {
                    pd_name: "keypad".to_string(),
                    program: keypad,
                },
                PdProgram {
                    pd_name: "pump".to_string(),
                    program: pump,
                },
            ],
        };
        let table =
            contracts_from_explore(&fiducia, |_| Ok((LISTING.to_string(), SOURCE.to_string())))
                .unwrap();
        let nta = lower(&fiducia, &table).unwrap();

        assert!(
            nta.global_declarations
                .contains(&"int cmd_val = 0; // shared-memory ghost field".to_string()),
            "{:?}",
            nta.global_declarations
        );
        let keypad = nta.templates.iter().find(|t| t.name == "Keypad").unwrap();
        let decls = keypad.declarations.join("\n");
        assert!(
            decls.contains("cmd_val = key; // io.write_command(): ensures gv.cmd_val == k"),
            "{decls}"
        );
        let pump = nta.templates.iter().find(|t| t.name == "Pump").unwrap();
        let decls = pump.declarations.join("\n");
        assert!(decls.contains("cmd = cmd_val;"), "{decls}");
        // No select: the read is deterministic.
        assert!(pump.transitions.iter().all(|t| t.select.is_none()));
    }

    /// A non-deterministic contract (`retval ∈ {1,2}`, or a scattered set)
    /// becomes a `select` on the event's edge and a parameter of its
    /// function; a scattered set also narrows the edge guard.
    #[test]
    fn nondeterministic_calls_become_select_edges() {
        const LISTING: &str = r#"# initial pancake program

(1 func main () (return (Const 0x0)))

(1 func next_key ((i : 1))
   (seq
      (annot "@" " ensures retval == 1 || retval == 2 ")
      (return (Add (Const 0x1) (Var local i)))))

(1 func scattered ()
   (seq
      (annot "@" " ensures retval == 4 || retval == 1 ")
      (return (Const 0x1))))
"#;
        const SOURCE: &str =
            "export fun 1 next_key(1 i) { return 1; }\nexport fun 1 scattered() { return 1; }\n";

        let system = parse_system(
            "ProtectionDomain keypad(100);\nProtectionDomain pump(101);\n\
             Chan ready = keypad --> pump;",
        )
        .unwrap();
        let program = parse_program(
            r#"
import "ivpump.pnk" as io;
key: int;
issued: int;
mode: int;
evt read_key: key = io.next_key(issued); issued = issued + 1;
evt pick:     mode = io.scattered();
@bind(microkit.init)
proc Init() { read_key -> pick -> ready!0 -> Skip; }
@bind(microkit.notified)
proc Notified() { ready?x -> Notified(); }
"#,
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "keypad".to_string(),
                program,
            }],
        };
        let table =
            contracts_from_explore(&fiducia, |_| Ok((LISTING.to_string(), SOURCE.to_string())))
                .unwrap();
        let nta = lower(&fiducia, &table).unwrap();
        let keypad = nta.templates.iter().find(|t| t.name == "Keypad").unwrap();

        let decls = keypad.declarations.join("\n");
        assert!(decls.contains("void read_key(int sel_0) {"), "{decls}");
        assert!(decls.contains("key = sel_0;"), "{decls}");
        assert!(decls.contains("void pick(int sel_0) {"), "{decls}");

        let read = keypad
            .transitions
            .iter()
            .find(|t| t.update.as_deref() == Some("read_key(sel_0)"))
            .expect("read_key edge");
        assert_eq!(read.select.as_deref(), Some("sel_0 : int[1,2]"));
        assert_eq!(read.guard, None, "a contiguous range needs no guard");

        let pick = keypad
            .transitions
            .iter()
            .find(|t| t.update.as_deref() == Some("pick(sel_0)"))
            .expect("pick edge");
        assert_eq!(pick.select.as_deref(), Some("sel_0 : int[1,4]"));
        assert_eq!(pick.guard.as_deref(), Some("(sel_0 == 1 || sel_0 == 4)"));
    }
}
