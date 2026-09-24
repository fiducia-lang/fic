//! Name resolution pass — the *define* phase: checks that every identifier
//! reference names something declared in the [`SymbolTable`].
//!
//! Runs after [`pass::symtab::build`](crate::pass::symtab::build) (the
//! *declare* phase, which owns every duplicate-name diagnostic) and before
//! materialize/typecheck. It reads the table and reports; it builds no
//! table of its own.
//!
//! # Checks performed
//!
//! - **Channel PD references**: both a channel's `sender` and `receiver`
//!   must name a declared `ProtectionDomain`.
//! - **System composition PD references**: every PD named in a `System = ...`
//!   composition must be declared.
//! - **Channel buffer references**: a channel's `via buf` region must name a
//!   declared `MemoryRegion`.
//! - **Channel declarations**: sender and receiver are distinct PDs; a sync
//!   channel's sender has strictly lower priority than its receiver (seL4
//!   protected procedure calls go low-to-high); a buffer payload is a struct
//!   or a scalar, never an array.
//! - **Mapping memory region references**: a mapping's `memRegion` must name
//!   a declared `MemoryRegion`.
//! - **Memory region exclusivity**: a region backing a channel buffer may
//!   only be used by that channel, never by an explicit `Mapping`.
//! - **Struct field types** (#69, #124, #239): every field names a primitive
//!   or a declared struct — a program-local struct may name system structs,
//!   never the reverse — and a channel's buffer payload names a *system*
//!   struct (communication types stay system-wide).
//! - **No recursive structs**, directly or indirectly, so every struct has
//!   a compile-time size (`pass::const_eval` relies on this).
//! - **No duplicate fields** within one struct.
//! - **Call sites** (`alias.fn(args)` in event bodies, guards and send
//!   payloads): the alias names an import of the program, and — once the
//!   imported file has been read — `fn` is one of its exported functions.
//! - **Process bodies** (#321): `Name(args)` names a declared process of the
//!   same program with that many parameters; `evt.x.y` names a declared
//!   event with that many carriers; `c?x` / `c!e` names a declared channel.
//! - **Process-local variables** (#321): a `x: T;` inside a process body
//!   may not reuse a name the program already declares, globally or in
//!   another process — the backends hoist every process-local declaration
//!   into the program's one variable namespace, so a reuse would silently
//!   alias. Local variables are body binders, not table entries, which is
//!   why this collision check lives here and not in `symtab`.
//! - **IRQ exclusivity** (#321): a hardware interrupt number is claimed by
//!   at most one `ProtectionDomain`.
//!
//! # Future checks (TODO)
//!
//! - Duplicate channel endpoint IDs within a PD (once explicit channel IDs are
//!   supported in `.fi` syntax).
//! - A non-buffer MR mapped by more than one PD should be rejected — plain
//!   shared memory belongs behind a channel buffer instead. The diode
//!   fixture's buffers were converted in #239; whether device MRs
//!   (`phys_addr` set) should be exempt from this check entirely (hardware
//!   sharing may need its own exemption rather than going through a
//!   channel at all) is still open.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::ast::{
    CExpr, ChannelDecl, ChannelKind, CommKind, Event, Expr, ExprKind, MappingDecl,
    MemoryRegionDecl, Process, Program, ProtectionDomainDecl, Statement, StructDecl, System, Type,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::symtab::{Decl, Namespace, SymbolTable};

/// A claim staked on a memory region, tracked so [`check_mr_exclusivity`] can
/// tell channel-buffer claims from explicit-mapping claims apart.
#[derive(Debug)]
enum MrClaim<'s> {
    /// The region backs an async channel's `via buf`, mapped into both of the
    /// channel's endpoints.
    ChannelBuffer {
        /// The channel declaration claiming the region.
        decl: &'s ChannelDecl,
        /// Source file the claim comes from, for diagnostics.
        filename: &'s str,
    },
    /// The region is named by an explicit `Mapping` in a PD program.
    Mapping {
        /// Name of the PD making the claim.
        pd: &'s str,
        /// The mapping declaration claiming the region.
        decl: &'s MappingDecl,
        /// Source file the claim comes from, for diagnostics.
        filename: &'s str,
    },
}

/// Run the name resolution pass over a project's symbol table.
///
/// # Errors
///
/// One diagnostic per undeclared reference and per memory-region
/// exclusivity violation, pointing back at the offending source location.
pub fn resolve(table: &SymbolTable<'_>) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    let system = table.system();
    let ast = system.ast();

    resolve_channel_refs(ast, &system.pds, &mut errors);
    check_channel_decls(ast, &system.pds, &mut errors);
    resolve_system_refs(ast, &system.pds, &mut errors);
    check_irq_exclusivity(&system.pds, &ast.filename, &mut errors);

    let mut mr_claims: HashMap<&str, Vec<MrClaim>> = HashMap::new();
    resolve_channel_buffer_refs(ast, &system.mrs, &mut mr_claims, &mut errors);

    for (pd_name, scope) in table.programs() {
        resolve_pd(
            pd_name,
            scope.program().ast(),
            &system.mrs,
            &mut mr_claims,
            &mut errors,
        );
    }

    check_mr_exclusivity(&mr_claims, &mut errors);
    resolve_struct_refs(table, &mut errors);
    resolve_call_refs(table, &mut errors);
    resolve_body_refs(table, &mut errors);

    Diagnostics::finish(errors, ())
}

/// Every reference inside a process body resolves: process references (name
/// and argument count), computation events (name and carrier count), channel
/// uses; and no process-local declaration reuses a name the program already
/// declares.
fn resolve_body_refs(table: &SymbolTable<'_>, errors: &mut Vec<Diagnostic>) {
    for (_, scope) in table.programs() {
        let program = scope.program();
        let file = &program.ast().filename;
        let mut locals: HashSet<&str> = HashSet::new();
        for decl in program.processes.iter() {
            let context = format!("process '{}'", decl.name);
            for_each_node(&decl.body, &mut |node| match node {
                Process::ProcessRef { name, params, span } => {
                    let Some(target) = require(
                        &program.processes,
                        name,
                        span.clone(),
                        &context,
                        file,
                        errors,
                    ) else {
                        return;
                    };
                    if params.len() != target.params.len() {
                        errors.push(Diagnostic::at(
                            format!(
                                "{context}: process '{name}' takes {} argument(s), found {}",
                                target.params.len(),
                                params.len()
                            ),
                            span.clone(),
                            file.clone(),
                        ));
                    }
                }
                Process::Prefix(
                    Event::CPEvent {
                        name,
                        carriers,
                        span,
                    },
                    _,
                ) => {
                    let Some(event) =
                        require(&program.events, name, span.clone(), &context, file, errors)
                    else {
                        return;
                    };
                    if carriers.len() != event.carriers.len() {
                        errors.push(Diagnostic::at(
                            format!(
                                "{context}: event '{name}' expects {} carrier(s), found {}",
                                event.carriers.len(),
                                carriers.len()
                            ),
                            span.clone(),
                            file.clone(),
                        ));
                    }
                }
                Process::Prefix(Event::CMEvent { channel, span, .. }, _) => {
                    require(
                        &scope.system().chans,
                        channel,
                        span.clone(),
                        &context,
                        file,
                        errors,
                    );
                }
                Process::Decl(var) => {
                    let name = var.var_name.as_str();
                    if program.vars.contains(name) || !locals.insert(name) {
                        errors.push(Diagnostic::at(
                            format!(
                                "{context}: variable '{name}' is already declared in this \
                                 program — process-local declarations share the program's \
                                 variable namespace"
                            ),
                            var.span.clone(),
                            file.clone(),
                        ));
                    }
                }
                _ => {}
            });
        }
    }
}

/// A hardware interrupt number is claimed by at most one protection domain.
/// Reported at the later claim, in declaration order.
fn check_irq_exclusivity(
    pds: &Namespace<'_, ProtectionDomainDecl>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) {
    let mut owners: HashMap<u16, &str> = HashMap::new();
    for pd in pds.iter() {
        let Some(irq) = pd.irq else { continue };
        match owners.entry(irq) {
            Entry::Occupied(first) => errors.push(Diagnostic::at(
                format!(
                    "protection domain '{}': IRQ {irq} is already claimed by protection domain '{}'",
                    pd.name,
                    first.get()
                ),
                pd.span.clone(),
                file.to_owned(),
            )),
            Entry::Vacant(slot) => {
                slot.insert(&pd.name);
            }
        }
    }
}

/// Every `alias.fn(..)` names a declared import alias and, when fic has read
/// the imported file, a function it exports. Arity and argument types are
/// the type system's business, not this pass's.
fn resolve_call_refs(table: &SymbolTable<'_>, errors: &mut Vec<Diagnostic>) {
    for (_, scope) in table.programs() {
        let program = scope.program().ast();
        let file = &program.filename;
        for_each_call(program, &mut |call: &CExpr| {
            let context = format!("call '{}.{}'", call.alias, call.fn_name);
            let Some(import) = require(
                &scope.program().imports,
                &call.alias,
                call.span.clone(),
                &context,
                file,
                errors,
            ) else {
                return;
            };
            let Some(foreign) = scope.foreign_scope(&call.alias) else {
                return; // file not read — main::parse reports that
            };
            if foreign.complete() && !foreign.fns.contains(&call.fn_name) {
                errors.push(Diagnostic::at(
                    format!(
                        "{context}: foreign function '{}' is not declared in \"{}\"",
                        call.fn_name,
                        import.path().display()
                    ),
                    call.span.clone(),
                    file.clone(),
                ));
            }
        });
    }
}

/// Visit every call expression in a program: event-body statements,
/// process guards and send payloads, recursing through expressions.
fn for_each_call(program: &Program, f: &mut dyn FnMut(&CExpr)) {
    for event in &program.events {
        for statement in &event.body {
            match statement {
                Statement::Call(call) => visit_call(call, f),
                Statement::Assign(assign) => walk_expr(&assign.rhs, f),
                Statement::Decl(_) => {}
            }
        }
    }
    for process in &program.processes {
        walk_process(&process.body, f);
    }
}

fn visit_call(call: &CExpr, f: &mut dyn FnMut(&CExpr)) {
    f(call);
    for arg in &call.args {
        walk_expr(arg, f);
    }
}

fn walk_expr(expr: &Expr, f: &mut dyn FnMut(&CExpr)) {
    match &expr.kind {
        ExprKind::Call(call) => visit_call(call, f),
        ExprKind::Binary { lhs, rhs, .. } => {
            walk_expr(lhs, f);
            walk_expr(rhs, f);
        }
        ExprKind::Unary { operand, .. } => walk_expr(operand, f),
        ExprKind::Field { expr, .. } => walk_expr(expr, f),
        ExprKind::Var(_) | ExprKind::Lit(_) | ExprKind::Sizeof(_) => {}
    }
}

/// Visit every call expression in a process body: guards and send payloads.
fn walk_process(process: &Process, f: &mut dyn FnMut(&CExpr)) {
    for_each_node(process, &mut |node| match node {
        Process::Guard(guard, _) => walk_expr(guard, f),
        Process::Prefix(
            Event::CMEvent {
                kind: CommKind::Send { expr },
                ..
            },
            _,
        ) => walk_expr(expr, f),
        _ => {}
    });
}

/// Visit every node of a process expression, parents before children.
fn for_each_node<'p>(process: &'p Process, f: &mut dyn FnMut(&'p Process)) {
    f(process);
    match process {
        Process::Guard(_, inner) | Process::Prefix(_, inner) => for_each_node(inner, f),
        Process::Seq(parts) => {
            for part in parts {
                for_each_node(part, f);
            }
        }
        Process::Choice { branches, default } => {
            for branch in branches {
                for_each_node(branch, f);
            }
            if let Some(d) = default {
                for_each_node(d, f);
            }
        }
        Process::Skip | Process::Div | Process::ProcessRef { .. } | Process::Decl(_) => {}
    }
}

/// The one reference check, generic over the kind: `name` must denote a
/// declared `T` in `ns`. Otherwise reports
/// "`context`: <kind> 'name' is not declared" at `at` in `file`.
fn require<'s, T: Decl>(
    ns: &Namespace<'s, T>,
    name: &str,
    at: Range<usize>,
    context: &str,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<&'s T> {
    let found = ns.get(name);
    if found.is_none() {
        errors.push(Diagnostic::at(
            format!("{context}: {} '{name}' is not declared", T::KIND),
            at,
            file.to_owned(),
        ));
    }
    found
}

/// Check that every channel's sender/receiver names a declared PD.
fn resolve_channel_refs(
    system: &System,
    pds: &Namespace<'_, ProtectionDomainDecl>,
    errors: &mut Vec<Diagnostic>,
) {
    for ch in &system.channels {
        let context = format!("channel '{}'", ch.name);
        for (endpoint, offset) in [
            (&ch.sender, ch.sender_offset),
            (&ch.receiver, ch.receiver_offset),
        ] {
            require(
                pds,
                endpoint,
                offset..offset + endpoint.len(),
                &context,
                &system.filename,
                errors,
            );
        }
    }
}

/// Every channel joins two distinct PDs, a sync channel runs from the lower
/// priority to the higher, and a buffer payload is a struct or a scalar.
/// An unresolved endpoint was reported by [`resolve_channel_refs`].
fn check_channel_decls(
    system: &System,
    pds: &Namespace<'_, ProtectionDomainDecl>,
    errors: &mut Vec<Diagnostic>,
) {
    let fis = &system.filename;
    for ch in &system.channels {
        if ch.sender == ch.receiver {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': sender and receiver are both '{}' — a channel connects two distinct protection domains",
                    ch.name, ch.sender
                ),
                ch.receiver_offset..ch.receiver_offset + ch.receiver.len(),
                fis.clone(),
            ));
        }
        if ch.kind == ChannelKind::SyncUni {
            if let (Some(s), Some(r)) = (pds.get(&ch.sender), pds.get(&ch.receiver)) {
                if s.priority >= r.priority {
                    errors.push(Diagnostic::at(
                        format!(
                            "sync channel '{}': sender '{}' (priority {}) must have strictly lower priority than receiver '{}' (priority {}) — seL4 protected procedure calls go low-to-high",
                            ch.name, s.name, s.priority, r.name, r.priority
                        ),
                        ch.sender_offset..ch.sender_offset + ch.sender.len(),
                        fis.clone(),
                    ));
                }
            }
        }
        if let Some(Type::Array { .. }) = ch.buffer.as_ref().and_then(|b| b.payload.as_ref()) {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': buffer payload must be a struct or a scalar, not an array",
                    ch.name
                ),
                ch.span.clone(),
                fis.clone(),
            ));
        }
    }
}

/// Check that every PD named in a `System = ...` composition is declared.
fn resolve_system_refs(
    system: &System,
    pds: &Namespace<'_, ProtectionDomainDecl>,
    errors: &mut Vec<Diagnostic>,
) {
    if let Some(sys) = &system.system {
        for (name, offset) in &sys.pds {
            require(
                pds,
                name,
                *offset..*offset + name.len(),
                "system composition",
                &system.filename,
                errors,
            );
        }
    }
}

/// Check that every channel buffer names a declared MR, and record the
/// channel as claiming that region.
fn resolve_channel_buffer_refs<'s>(
    system: &'s System,
    mrs: &Namespace<'s, MemoryRegionDecl>,
    mr_claims: &mut HashMap<&'s str, Vec<MrClaim<'s>>>,
    errors: &mut Vec<Diagnostic>,
) {
    for ch in &system.channels {
        let Some(buffer) = &ch.buffer else { continue };
        if require(
            mrs,
            &buffer.region,
            ch.span.clone(),
            &format!("channel '{}'", ch.name),
            &system.filename,
            errors,
        )
        .is_none()
        {
            continue;
        }
        mr_claims
            .entry(buffer.region.as_str())
            .or_default()
            .push(MrClaim::ChannelBuffer {
                decl: ch,
                filename: system.filename.as_str(),
            });
    }
}

/// Resolve names within a single PD program.
fn resolve_pd<'s>(
    pd_name: &'s str,
    program: &'s Program,
    mrs: &Namespace<'s, MemoryRegionDecl>,
    mr_claims: &mut HashMap<&'s str, Vec<MrClaim<'s>>>,
    errors: &mut Vec<Diagnostic>,
) {
    let src = &program.filename;

    for mapping in &program.mappings {
        // ── Mapping memory region references ─────────────────────────────
        if require(
            mrs,
            &mapping.mem_region,
            mapping.mem_region_offset..mapping.mem_region_offset + mapping.mem_region.len(),
            &format!("mapping '{}' in PD '{}'", mapping.name, pd_name),
            src,
            errors,
        )
        .is_none()
        {
            continue;
        }

        mr_claims
            .entry(mapping.mem_region.as_str())
            .or_default()
            .push(MrClaim::Mapping {
                pd: pd_name,
                decl: mapping,
                filename: src.as_str(),
            });
    }

    //TODO: check if MR is used by channel as buffer or if it is mapped to another PD
}

/// Struct field types and channel payloads name declared structs, and no
/// struct contains itself. System structs resolve against the system scope
/// only; a program's structs resolve against local ∪ system.
fn resolve_struct_refs(table: &SymbolTable<'_>, errors: &mut Vec<Diagnostic>) {
    let system = table.system();
    let fis = &system.ast().filename;
    let in_system = |name: &str| system.structs.get(name);

    for s in system.structs.iter() {
        check_struct_decl(s, &in_system, fis, errors);
    }
    for ch in &system.ast().channels {
        let Some(Type::Struct(name)) = ch.buffer.as_ref().and_then(|b| b.payload.as_ref()) else {
            continue;
        };
        if !system.structs.contains(name) {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': buffer payload type '{name}' is not a declared struct",
                    ch.name
                ),
                ch.span.clone(),
                fis.clone(),
            ));
        }
    }

    for (_, scope) in table.programs() {
        let fi = &scope.program().ast().filename;
        let in_scope = |name: &str| scope.struct_decl(name);
        for s in scope.program().structs.iter() {
            check_struct_decl(s, &in_scope, fi, errors);
        }
    }
}

/// One struct: every field type resolves through `lookup`, and following
/// struct-typed fields from `s` never returns to `s`.
fn check_struct_decl<'s>(
    s: &'s StructDecl,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) {
    let mut seen = HashSet::new();
    for f in &s.fields {
        if !seen.insert(f.name.as_str()) {
            errors.push(Diagnostic::at(
                format!("struct '{}': duplicate field '{}'", s.name, f.name),
                f.span.clone(),
                file.to_owned(),
            ));
        }
        if let Some(name) = unresolved_struct(&f.ty, lookup) {
            errors.push(Diagnostic::at(
                format!(
                    "struct '{}': field '{}' has unknown type '{name}'",
                    s.name, f.name
                ),
                f.span.clone(),
                file.to_owned(),
            ));
        }
    }
    if let Some(path) = struct_cycle(s, lookup, &mut Vec::new()) {
        errors.push(Diagnostic::at(
            format!(
                "recursive struct: {} — a struct may not contain itself \
                 (directly or indirectly)",
                path.join(" → ")
            ),
            s.span.clone(),
            file.to_owned(),
        ));
    }
}

/// The first undeclared struct name reachable from a field type (peeling
/// array element types), or `None` if every named type resolves.
fn unresolved_struct<'a, 's>(
    ty: &'a Type,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
) -> Option<&'a str> {
    match ty {
        Type::Struct(name) => lookup(name).is_none().then_some(name.as_str()),
        Type::Array { elem, .. } => unresolved_struct(elem, lookup),
        Type::Primitive(_) => None,
    }
}

/// Depth-first walk over struct-typed fields; returns the cycle path
/// (`A → B → A`) the first time a struct on the current path recurs.
fn struct_cycle<'s>(
    s: &'s StructDecl,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    visiting: &mut Vec<String>,
) -> Option<Vec<String>> {
    if visiting.iter().any(|v| v == &s.name) {
        let mut path = visiting.clone();
        path.push(s.name.clone());
        return Some(path);
    }
    visiting.push(s.name.clone());
    for f in &s.fields {
        let mut ty = &f.ty;
        while let Type::Array { elem, .. } = ty {
            ty = elem;
        }
        if let Type::Struct(name) = ty {
            if let Some(inner) = lookup(name) {
                if let Some(path) = struct_cycle(inner, lookup, visiting) {
                    return Some(path);
                }
            }
        }
    }
    visiting.pop();
    None
}

/// Check that each memory region's uses are consistent: a channel-buffer
/// region is exclusive to that channel's endpoints and carries no explicit
/// `Mapping`; a region with only explicit `Mapping`s is exclusive to a
/// single PD.
fn check_mr_exclusivity(mr_claims: &HashMap<&str, Vec<MrClaim>>, errors: &mut Vec<Diagnostic>) {
    for (&mr_name, claims) in mr_claims {
        let channels: HashSet<&str> = claims
            .iter()
            .filter_map(|c| match c {
                MrClaim::ChannelBuffer { decl, .. } => Some(decl.name.as_str()),
                MrClaim::Mapping { .. } => None,
            })
            .collect();
        let mapping_pds: HashSet<&str> = claims
            .iter()
            .filter_map(|c| match c {
                MrClaim::Mapping { pd, .. } => Some(*pd),
                MrClaim::ChannelBuffer { .. } => None,
            })
            .collect();
        // Report at the last-seen claim's location — enough to point the
        // user at one of the conflicting declarations.
        let (span, filename) = match claims.last().unwrap() {
            MrClaim::ChannelBuffer { decl, filename } => (decl.span.clone(), *filename),
            MrClaim::Mapping { decl, filename, .. } => (decl.span.clone(), *filename),
        };

        if !channels.is_empty() && !mapping_pds.is_empty() {
            errors.push(Diagnostic::at(
                format!(
                    "memory region '{mr_name}' backs channel(s) {channels:?} and is also explicitly mapped by PD(s) {mapping_pds:?}: a channel buffer region cannot also be explicitly mapped"
                ),
                span,
                filename.to_string(),
            ));
        } else if channels.len() > 1 {
            errors.push(Diagnostic::at(
                format!("memory region '{mr_name}' backs more than one channel: {channels:?}"),
                span,
                filename.to_string(),
            ));
        }
        // TODO: a non-buffer MR mapped by more than one PD (`mapping_pds.len() > 1`)
        // should also be rejected — plain shared memory belongs behind a channel
        // buffer instead. Not enforced yet. Device MRs (`phys_addr` set) are a
        // separate open question — hardware sharing may need its own exemption
        // rather than going through a channel at all.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Fiducia, PdProgram};
    use crate::parser::{parse_program, parse_system};
    use crate::pass::symtab::build;

    /// Parse a project, build its symbol table, and run `resolve`.
    fn check(fis: &str, pds: &[(&str, &str)]) -> Result<(), Diagnostics> {
        check_with_foreign(fis, pds, &[])
    }

    /// Like [`check`], with imported files given inline as `(path, source)`.
    fn check_with_foreign(
        fis: &str,
        pds: &[(&str, &str)],
        foreign: &[(&str, &str)],
    ) -> Result<(), Diagnostics> {
        use crate::ast::{ForeignLang, ForeignModules};
        use crate::parser::parse_foreign;
        use std::path::{Path, PathBuf};

        let mut system = parse_system(fis).unwrap();
        system.filename = "test.fis".into();
        let programs = pds
            .iter()
            .map(|(name, src)| {
                let mut program = parse_program(src).unwrap();
                program.filename = "test.fi".into();
                program.resolve_imports_as_written();
                PdProgram {
                    pd_name: (*name).into(),
                    program,
                }
            })
            .collect();
        let mut modules = ForeignModules::new();
        for (path, src) in foreign {
            let lang = if path.ends_with(".rs") {
                ForeignLang::Rust
            } else {
                ForeignLang::C
            };
            modules.insert(
                parse_foreign(src, Path::new(path), PathBuf::from(path), lang)
                    .expect("libclang must be installed to run these tests"),
            );
        }
        let fiducia = Fiducia { system, programs };
        let table = build(&fiducia, &modules).expect("no duplicates in resolve tests");
        resolve(&table)
    }

    // ── Call sites: import aliases and foreign functions (#349) ───────────

    const DBG_H: (&str, &str) = ("c/dbg.h", "void print(int v);\nint read(void);");

    #[test]
    fn calls_resolve_against_the_imported_header() {
        assert!(check_with_foreign(
            "ProtectionDomain p(100);",
            &[(
                "p",
                r#"import "c/dbg.h" as dbg;
                   v: int;
                   evt log: dbg.print(v);
                   evt poll: v = dbg.read() + 1;
                   proc Init() { [dbg.read() > 0] log -> Skip; }"#,
            )],
            &[DBG_H],
        )
        .is_ok());
    }

    #[test]
    fn unknown_import_alias_at_a_call_site() {
        let err = check_with_foreign(
            "ProtectionDomain p(100);",
            &[("p", "v: int;\nevt log: nope.print(v);")],
            &[],
        )
        .unwrap_err();
        assert_eq!(err.0.len(), 1);
        let d = &err.0[0];
        assert!(
            d.message()
                .contains("call 'nope.print': import alias 'nope' is not declared"),
            "{}",
            d.message()
        );
        assert_eq!(d.filename(), Some("test.fi"));
    }

    #[test]
    fn unknown_foreign_function_in_a_read_header() {
        let err = check_with_foreign(
            "ProtectionDomain p(100);",
            &[(
                "p",
                "import \"c/dbg.h\" as dbg;\nv: int;\nevt log: dbg.println(v);",
            )],
            &[DBG_H],
        )
        .unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(
            err.0[0].message().contains(
                "call 'dbg.println': foreign function 'println' is not declared in \"c/dbg.h\""
            ),
            "{}",
            err.0[0].message()
        );
    }

    #[test]
    fn calls_into_an_unread_language_are_not_checked() {
        // Rust has no reader yet: the alias must exist, the function is not checked.
        assert!(check_with_foreign(
            "ProtectionDomain p(100);",
            &[(
                "p",
                "import \"drv.rs\" as drv;\nv: int;\nevt go: drv.anything(v);"
            )],
            &[("drv.rs", "")],
        )
        .is_ok());
    }

    #[test]
    fn calls_are_found_in_guards_send_payloads_and_nested_expressions() {
        let src = r#"import "c/dbg.h" as dbg;
                     v: int;
                     evt calc: v = 1 + (dbg.missing_a() * 2);
                     proc Init() {
                         [dbg.missing_b() == 0] out!dbg.missing_c() -> Skip;
                     }"#;
        let err = check_with_foreign(
            "ProtectionDomain p(100);\nProtectionDomain q(101);\nChan out = p --> q;",
            &[("p", src)],
            &[DBG_H],
        )
        .unwrap_err();
        let mut names: Vec<&str> = err
            .0
            .iter()
            .map(|d| d.message())
            .map(|m| {
                if m.contains("missing_a") {
                    "a"
                } else if m.contains("missing_b") {
                    "b"
                } else {
                    "c"
                }
            })
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["a", "b", "c"], "{:?}", err.to_string());
    }

    // ── Process bodies and IRQs (#321) ────────────────────────────────────

    const FIS_PQ: &str = "ProtectionDomain p(100);\nProtectionDomain q(101);\nChan ball = p <-> q;";

    fn messages(err: &Diagnostics) -> Vec<String> {
        err.0.iter().map(|d| d.message().to_string()).collect()
    }

    #[test]
    fn body_references_resolve_when_everything_is_declared() {
        assert!(check(
            FIS_PQ,
            &[(
                "p",
                r#"rounds: int;
                   evt tally: rounds = rounds + 1;
                   evt show.|n: int|: rounds = n;
                   proc Reply(pkt: int) { ball!pkt -> Skip; }
                   proc Init() { local: int; ball?x -> show.x -> tally -> Reply(x); }"#,
            )],
        )
        .is_ok());
    }

    #[test]
    fn undeclared_process_reference() {
        let err = check(FIS_PQ, &[("p", "proc Init() { Ghost(); }")]).unwrap_err();
        assert_eq!(
            messages(&err),
            ["process 'Init': process 'Ghost' is not declared"]
        );
        assert_eq!(err.0[0].filename(), Some("test.fi"));
    }

    #[test]
    fn process_reference_argument_count() {
        let err = check(
            FIS_PQ,
            &[(
                "p",
                "proc Reply(pkt: int) { Skip; }\nproc Init() { Reply(); }",
            )],
        )
        .unwrap_err();
        assert_eq!(
            messages(&err),
            ["process 'Init': process 'Reply' takes 1 argument(s), found 0"]
        );
    }

    #[test]
    fn undeclared_event_and_carrier_count() {
        let err = check(
            FIS_PQ,
            &[(
                "p",
                r#"n: int;
                   evt show.|v: int|: n = v;
                   proc Init() { ghost -> show -> show.n.n -> Skip; }"#,
            )],
        )
        .unwrap_err();
        assert_eq!(
            messages(&err),
            [
                "process 'Init': event 'ghost' is not declared",
                "process 'Init': event 'show' expects 1 carrier(s), found 0",
                "process 'Init': event 'show' expects 1 carrier(s), found 2",
            ]
        );
    }

    #[test]
    fn undeclared_channel_in_a_process_body() {
        let err = check(
            FIS_PQ,
            &[("p", "proc Init() { wire?x -> wire!x -> Skip; }")],
        )
        .unwrap_err();
        assert_eq!(
            messages(&err),
            [
                "process 'Init': channel 'wire' is not declared",
                "process 'Init': channel 'wire' is not declared",
            ]
        );
    }

    #[test]
    fn process_local_variable_may_not_reuse_a_declared_name() {
        let err = check(
            FIS_PQ,
            &[(
                "p",
                r#"count: int;
                   proc Init() { count: int; tmp: bool; Skip; }
                   proc Notified() { tmp: int; Skip; }"#,
            )],
        )
        .unwrap_err();
        let msgs = messages(&err);
        assert_eq!(msgs.len(), 2, "{msgs:?}");
        assert!(msgs[0].starts_with("process 'Init': variable 'count' is already declared"));
        assert!(msgs[1].starts_with("process 'Notified': variable 'tmp' is already declared"));
    }

    #[test]
    fn irq_claimed_by_two_pds() {
        let err = check(
            "ProtectionDomain eth(200, 33);\nProtectionDomain serial(150, 34);\nProtectionDomain dup(100, 33);",
            &[],
        )
        .unwrap_err();
        assert_eq!(
            messages(&err),
            ["protection domain 'dup': IRQ 33 is already claimed by protection domain 'eth'"]
        );
        assert_eq!(err.0[0].filename(), Some("test.fis"));
    }

    #[test]
    fn test_no_clashes() {
        assert!(check(
            "MemoryRegion mr(0x1000);",
            &[(
                "pd1",
                r#"
import "eth.c" as eth;
Mapping reg(mr, 0x1000, "rw");
"#
            )],
        )
        .is_ok());
    }

    #[test]
    fn test_channel_references_undeclared_pd() {
        let err = check(
            "ProtectionDomain pd1(100);\nChan ch = pd1 <-> missing;",
            &[],
        )
        .unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("missing"));
        assert!(err.0[0].to_string().contains("not declared"));
    }

    #[test]
    fn test_system_references_undeclared_pd() {
        let err = check("ProtectionDomain pd1(100);\nSystem = pd1 ||| ghost;", &[]).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("ghost"));
    }

    #[test]
    fn test_mapping_references_undeclared_mr() {
        let err = check(
            "ProtectionDomain pd1(100);",
            &[("pd1", r#"Mapping m(nonexistent, "rw");"#)],
        )
        .unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("nonexistent"));
    }

    // A non-buffer MR mapped by more than one PD is not yet rejected — see
    // the TODO in the module doc comment.
    #[test]
    fn test_mr_mapped_by_multiple_pds_currently_allowed() {
        assert!(check(
            "MemoryRegion mr(0x1000);",
            &[
                ("pd1", r#"Mapping m(mr, "rw");"#),
                ("pd2", r#"Mapping m(mr, "rw");"#),
            ],
        )
        .is_ok());
    }

    #[test]
    fn test_mr_multiple_mappings_same_pd_ok() {
        assert!(check(
            "MemoryRegion mr(0x1000);",
            &[(
                "pd1",
                r#"
Mapping a(mr, "rw");
Mapping b(mr, "r");
"#
            )],
        )
        .is_ok());
    }

    #[test]
    fn test_channel_buffer_mr_not_also_mapped() {
        let err = check(
            r#"
ProtectionDomain pd1(100);
ProtectionDomain pd2(100);
MemoryRegion mr(0x1000);
Chan ch = pd1 --> pd2 via mr;
"#,
            &[("pd1", r#"Mapping m(mr, "rw");"#)],
        )
        .unwrap_err();
        assert!(err
            .0
            .iter()
            .any(|d| d.to_string().contains("cannot also be explicitly mapped")));
    }

    // ── Struct field types, channel payloads, recursion (from pass::data) ──

    #[test]
    fn channel_payload_resolution() {
        assert!(check(
            r#"
struct Packet { id: uint32; }
Low MemoryRegion ring(0x1000);
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Async Chan c = pd1 --> pd2 via ring<Packet>;
"#,
            &[],
        )
        .is_ok());

        let err = check(
            r#"
Low MemoryRegion ring(0x1000);
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Async Chan c = pd1 --> pd2 via ring<Mystery>;
"#,
            &[],
        )
        .unwrap_err();
        assert!(err.0[0].to_string().contains("not a declared struct"));
    }

    #[test]
    fn duplicate_field_rejected() {
        let err = check("struct A { x: uint8; x: uint8; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("duplicate field"));
    }

    #[test]
    fn unknown_field_type_rejected() {
        let err = check("struct A { p: Mystery; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("unknown type 'Mystery'"));
    }

    #[test]
    fn array_of_unknown_element_rejected() {
        let err = check("struct Buf { items: Mystery[4]; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("unknown type 'Mystery'"));
    }

    #[test]
    fn recursive_struct_rejected() {
        let err = check("struct A { b: B; }\nstruct B { a: A; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("recursive struct"));
        assert!(err.0[0].to_string().contains("A → B → A"));
    }

    #[test]
    fn self_recursive_struct_rejected() {
        let err = check("struct A { next: A; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("recursive struct"));
    }

    #[test]
    fn local_struct_unknown_field_type_rejected() {
        let err = check("", &[("pd1", "struct A { p: Mystery; }")]).unwrap_err();
        assert!(err.0[0].to_string().contains("unknown type 'Mystery'"));
        assert_eq!(err.0[0].filename(), Some("test.fi"));
    }

    #[test]
    fn recursive_local_struct_rejected() {
        let err = check("", &[("pd1", "struct A { next: A; }")]).unwrap_err();
        assert!(err.0[0].to_string().contains("recursive struct"));
    }

    #[test]
    fn local_struct_may_reference_system_struct() {
        assert!(check(
            "struct Packet { id: uint32; }",
            &[("pd1", "struct Rbd { flags: uint16; pkt: Packet; }")],
        )
        .is_ok());
    }

    #[test]
    fn system_struct_scope_is_per_program_not_polluted() {
        // A second program cannot see the first program's local struct.
        let err = check(
            "",
            &[
                ("pd1", "struct Rbd { flags: uint16; }"),
                ("pd2", "struct Tbd { r: Rbd; }"),
            ],
        )
        .unwrap_err();
        assert!(err.0[0].to_string().contains("unknown type 'Rbd'"));
    }

    // ── Channel declarations: endpoints, sync priority order, payload ─────

    #[test]
    fn sync_channel_requires_lower_sender_priority() {
        let err = check(
            "ProtectionDomain hi(200);\nProtectionDomain lo(10);\nSync Chan c = hi --> lo;",
            &[],
        )
        .unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(
            err.0[0].message().contains("strictly lower priority"),
            "{}",
            err.0[0].message()
        );
        assert!(check(
            "ProtectionDomain hi(200);\nProtectionDomain lo(10);\nSync Chan c = lo --> hi;",
            &[],
        )
        .is_ok());
        // Async channels carry no priority premise.
        assert!(check(
            "ProtectionDomain hi(200);\nProtectionDomain lo(10);\nChan c = hi --> lo;",
            &[],
        )
        .is_ok());
    }

    #[test]
    fn channel_endpoints_must_differ() {
        let err = check("ProtectionDomain a(10);\nChan c = a <-> a;", &[]).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(
            err.0[0].message().contains("distinct protection domains"),
            "{}",
            err.0[0].message()
        );
    }

    #[test]
    fn array_payload_is_rejected() {
        use crate::ast::{ArraySize, ChannelBuffer, PrimitiveType};

        let mut system = parse_system(
            "MemoryRegion ring(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);\nChan c = a --> b via ring;",
        )
        .unwrap();
        system.filename = "test.fis".into();
        // The surface grammar has no array-payload spelling; force one to
        // exercise the check directly.
        system.channels[0].buffer = Some(ChannelBuffer {
            region: "ring".to_owned(),
            payload: Some(Type::Array {
                elem: Box::new(Type::Primitive(PrimitiveType::Byte)),
                size: ArraySize::Lit(4),
            }),
        });
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let table = build(&fiducia, crate::ast::ForeignModules::none()).unwrap();
        let err = resolve(&table).unwrap_err();
        assert!(
            err.0[0].message().contains("not an array"),
            "{}",
            err.0[0].message()
        );
    }

    #[test]
    fn local_struct_not_usable_as_channel_payload() {
        // Channel buffer payload types resolve against system structs only —
        // communication types stay system-wide (#239 item 2 revisits this).
        let err = check(
            r#"
Low MemoryRegion ring(0x1000);
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Async Chan c = pd1 --> pd2 via ring<Rbd>;
"#,
            &[("pd1", "struct Rbd { flags: uint16; }")],
        )
        .unwrap_err();
        assert!(err.0[0].to_string().contains("not a declared struct"));
    }
}
