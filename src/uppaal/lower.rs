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
//! - Process algebra (`Skip` / `Div` / `Prefix` / `Seq` / `Choice` /
//!   `Guard` / `ProcessRef`) → location/transition graph

use std::collections::HashMap;

use anyhow::Result;

use crate::ast::{
    ChannelDecl, ChannelKind, CommKind, Event, EvtDecl, Expr, ExprKind, Fiducia, Lit, PdProgram,
    PrimitiveType, Process, ProcessDecl, ProtectionDomainDecl, Statement, Type, VarDecl,
};
use crate::eval::fold::ConstValue;
use crate::pass::const_eval::eval as eval_consts;
use crate::pass::symtab::build as build_symtab;
use crate::platform::microkit::EntryPoints;

use super::ir::{Location, Nta, Template, Transition};

/// Lower a validated Fiducia project to a UPPAAL NTA.
///
/// # Errors
///
/// If a protection domain with a program does not bind both mandatory
/// Microkit entry points (`microkit.init`, `microkit.notified`) — the same
/// conformance the C backend enforces.
pub fn lower(fiducia: &Fiducia) -> Result<Nta> {
    let mut nta = Nta::default();
    let mut ch_template = lower_channel_template();
    let ch_instance = "ChannelAutogen".to_owned();
    let mut channels: HashMap<String, ChannelDecl> = HashMap::default();

    // Pass 0: data-layer constants → global declarations, folded to
    // their values (guard expressions reference them by name).
    if let Ok(env) = build_symtab(fiducia).and_then(|table| eval_consts(&table)) {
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

    // Pass 1: channels → global declarations.
    for ch in &fiducia.system.channels {
        lower_channel(&mut nta, ch, &mut ch_template);
        channels.insert(ch.name.clone(), ch.clone());
    }

    // Pass 2: PDs → templates.
    for pd in &fiducia.system.protection_domains {
        let program = fiducia.programs.iter().find(|p| p.pd_name == pd.name);
        let template = lower_pd(pd, program, &channels)?;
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
                    });
                    nta.global_declarations.push(format!("chan c_{};", ch.name));
                    ch_b.transitions.push(Transition {
                        source: id.clone(),
                        target: id.clone(),
                        guard: Some(format!("{}_c_rx", ch.name).to_owned()),
                        sync: Some(format!("c_{}!", ch.name).to_owned()),
                        update: Some(format!("{}_c_rx := 0", ch.name).to_owned()),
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
fn lower_pd(
    pd: &ProtectionDomainDecl,
    program: Option<&PdProgram>,
    channels: &HashMap<String, ChannelDecl>,
) -> Result<Template> {
    let template_name = upper_camel(&pd.name);
    let mut builder = TemplateBuilder::new(template_name, &pd.name);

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
    // `lower_event`). Body statements translate per `translate_stmt`.
    for ev in events {
        builder.declarations.push(translate_event_function(ev));
    }

    // First pass: register a head location for every named process so
    // that ProcessRef edges can refer to it.
    for decl in processes {
        let head_id = format!("{}_{}", pd.name, decl.name);
        builder.locations.push(Location {
            id: head_id.clone(),
            name: uppaal_safe_location(&decl.name),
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
    let mut ch: TemplateBuilder<'_> =
        TemplateBuilder::new("ChannelAutogen".to_owned(), "channel_autogen");

    let init = "InitChannel".to_owned();

    ch.locations.push(Location {
        id: init.clone(),
        name: "Init".to_string(),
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
    declarations: Vec<String>,
    locations: Vec<Location>,
    transitions: Vec<Transition>,
    process_heads: HashMap<String, String>,
    div_loc_id: Option<String>,
    counter: u32,
}

impl<'a> TemplateBuilder<'a> {
    fn new(template_name: String, pd_name: &'a str) -> Self {
        Self {
            template_name,
            pd_name,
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
                let (sync, update) = lower_event(event, channels);
                self.transitions.push(Transition {
                    source: current.to_string(),
                    target: next.clone(),
                    guard: pending,
                    sync,
                    update,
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
                    let neg = default_guard(branches);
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
                let g = translate_expr(expr);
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

/// Compute the "default" guard for a `Choice`: the negation of the
/// disjunction of each branch's head guard. Returns `None` if the
/// resulting guard is the trivial `true` (no branches), or
/// `Some("false".into())` (or equivalent) if any branch has no head
/// guard (since an unguarded branch is always enabled, making the
/// default unreachable).
fn default_guard(branches: &[Process]) -> Option<String> {
    let mut guards: Vec<String> = Vec::new();
    for b in branches {
        match head_guard(b) {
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
fn head_guard(p: &Process) -> Option<String> {
    match p {
        Process::Guard(expr, _) => Some(translate_expr(expr)),
        _ => None,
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

/// Translate one `Events:` declaration into a template-local UPPAAL
/// function. Pure assignments (`var = true|false;`) translate
/// directly; opaque statements (external calls, Decl statements)
/// land as comments inside the function body so the algebra still
/// records that the event fired but UPPAAL exhibits no semantic
/// effect.
fn translate_event_function(ev: &EvtDecl) -> String {
    let mut body = String::new();
    for stmt in &ev.body {
        body.push_str("    ");
        body.push_str(&translate_stmt(stmt));
        body.push('\n');
    }
    format!("void {}() {{\n{}}}", ev.name, body)
}

fn translate_stmt(s: &Statement) -> String {
    match s {
        Statement::Decl(d) => format!(
            "{} {}{};",
            uppaal_type(&d.type_name),
            d.var_name,
            array_suffix(&d.type_name)
        ),
        Statement::Assign(a) => format!("{} = {};", a.var_name, translate_expr(&a.rhs)),
        Statement::Call(c) => format!("// {}.{}();", c.alias, c.fn_name),
    }
}

fn translate_expr(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Lit(Lit::Bool(b)) => b.to_string(),
        ExprKind::Lit(Lit::Int(n)) => n.to_string(),
        ExprKind::Lit(Lit::Hex(n)) => format!("{n:#x}"),
        ExprKind::Var(name) => name.clone(),
        ExprKind::Call(c) => format!("/* {}.{}() */ 0", c.alias, c.fn_name),
        ExprKind::Sizeof(_) => "/* sizeof */ 0".to_string(),
        ExprKind::Unary { op, operand } => {
            use crate::ast::UnaryOp;
            let sym = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
                UnaryOp::BitNot => "~",
            };
            format!("{sym}({})", translate_expr(operand))
        }
        ExprKind::Field { expr, field } => format!("({}).{}", translate_expr(expr), field),
        ExprKind::Binary { op, lhs, rhs } => {
            use crate::ast::BinaryOp;
            let sym = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::Eq => "==",
                BinaryOp::Ne => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::Le => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Ge => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
                BinaryOp::BitAnd => "&",
                BinaryOp::BitOr => "|",
                BinaryOp::BitXor => "^",
                BinaryOp::Shl => "<<",
                BinaryOp::Shr => ">>",
            };
            format!(
                "({}) {} ({})",
                translate_expr(lhs),
                sym,
                translate_expr(rhs)
            )
        }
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
