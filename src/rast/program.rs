//! Resolving one `.fi` program: its imports (each alias to the file the
//! store read, in scope while its bodies are resolved), mappings (into
//! [`Env::mappings`](super::Env::mappings)), locals, events, processes and
//! entry points, each in its own arena. A called foreign function joins
//! [`Env::ffis`](super::Env::ffis) at its first call, its signature
//! lowered to fic's types, and the store records where it is.
//!
//! A program's items are reachable only from that program, so their ids
//! index the program's arenas and need no PD beside them; a mapping, which
//! a channel's buffer has too, is the environment's and names its PD. Events and
//! processes each own the table of their body's variables (`body.rs`).

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::mem::take;

use std::ops::Range;

use crate::ast::{self, Type};
use crate::base::{Entry, IdVec, Idx, Mapping, MappingId, ModuleId, PdId, ProcId, TypeRef};
use crate::error::Diagnostic;
use crate::foreign::pnk::{ENTRY_POINTS, MAX_EXPORT_ARGS};
use crate::foreign::{ForeignKind, ForeignLang, ForeignModule, ForeignModules};

use super::body;
use super::env::{index, reject_duplicates, type_ref, Names};
use super::scope::{Called, Outer};
use super::{Body, Env, LocalVar, ProcBody};

/// Build `pd`'s body from its `.fi`, pushing its locals into `env.locals`,
/// its mappings into `env.mappings` and each foreign function it is the
/// first to call into `env.ffis` (where it is, into `foreign.ffis`): the
/// declarations, then the bodies
/// (`body.rs`), processes before events so an event naming a process
/// variable gets a hint.
pub(super) fn resolve_program<'s>(
    pd: PdId,
    p: &'s ast::Program,
    env: &mut Env,
    names: &Names<'s>,
    foreign: &mut ForeignModules,
    errors: &mut Vec<Diagnostic>,
) -> Body {
    let file = env.pds[pd].fi.display().to_string();
    let mut cx = Cx {
        names,
        file: &file,
        errors,
    };
    declarations(p, &mut cx);
    let mut locals = IdVec::new();
    let aliases = imports(pd, p, foreign, &mut cx);
    // The program's mappings take the next ids of `env.mappings`, in
    // source order.
    let base = env.mappings.len();
    for m in &p.mappings {
        if let Some(m) = mapping(m, pd, &mut cx) {
            env.mappings.push(m);
        }
    }
    for v in &p.vars {
        match cx.ty(&v.type_name) {
            Ok(ty) => {
                locals.push(LocalVar {
                    name: v.var_name.clone(),
                    ty,
                    span: v.span.clone(),
                });
            }
            Err(message) => cx.error(message, &v.span),
        }
    }
    let entries = p
        .entry_bindings
        .iter()
        .map(|b| Entry {
            platform: b.platform.clone(),
            entry: b.entry.clone(),
            process: ProcId::new(b.process),
        })
        .collect();
    let called = RefCell::new(Called {
        sigs: take(&mut env.ffis),
        at: take(&mut foreign.ffis),
    });
    let resolved = Resolved {
        aliases,
        entries,
        mappings: base,
        foreign,
        called: &called,
    };
    let (body, paddr_reads) = rast(p, resolved, &mut cx);
    let Called { sigs, at } = called.into_inner();
    env.ffis = sigs;
    foreign.ffis = at;
    for m in paddr_reads {
        env.mappings[m].paddr_read = true;
    }
    env.locals.push(locals);
    body
}

/// What a program's bodies are resolved against beyond its declarations:
/// its import aliases, its entries, where its mappings start in
/// `env.mappings`, the loaded files, and the foreign functions called so
/// far.
struct Resolved<'s, 'a> {
    aliases: HashMap<&'s str, ModuleId>,
    entries: Vec<Entry>,
    mappings: usize,
    foreign: &'a ForeignModules,
    called: &'a RefCell<Called>,
}

/// Lower every process and event of `p`, each its signature beside its
/// body, into the program's [`Body`] with its entries.
fn rast<'s>(
    p: &'s ast::Program,
    resolved: Resolved<'s, '_>,
    cx: &mut Cx<'_, 's>,
) -> (Body, BTreeSet<MappingId>) {
    let Resolved {
        aliases,
        entries,
        mappings,
        foreign,
        called,
    } = resolved;
    let mut outer = Outer {
        names: cx.names,
        file: cx.file,
        locals: index(p.vars.iter().map(|v| v.var_name.as_str())),
        mappings: index::<MappingId>(p.mappings.iter().map(|m| m.name.as_str()))
            .into_iter()
            .map(|(name, m)| (name, MappingId::new(mappings + m.index())))
            .collect(),
        events: index(p.events.iter().map(|e| e.name.as_str())),
        processes: index(p.processes.iter().map(|q| q.name.as_str())),
        arity: (
            p.processes.iter().map(|q| q.params.len()).collect(),
            p.events.iter().map(|e| e.carriers.len()).collect(),
        ),
        aliases,
        foreign,
        called,
        process_vars: HashMap::new(),
        paddr_reads: RefCell::new(BTreeSet::new()),
    };
    let processes: IdVec<ProcId, ProcBody> = p
        .processes
        .iter()
        .enumerate()
        .map(|(i, ast)| {
            let entry = entries.iter().any(|e| e.process.index() == i);
            body::process(ast, entry, &outer, cx.errors)
        })
        .collect();
    for (body, ast) in processes.iter().zip(&p.processes) {
        for local in body.body_vars.iter() {
            outer
                .process_vars
                .entry(local.name.clone())
                .or_insert_with(|| ast.name.clone());
        }
    }
    let events = p
        .events
        .iter()
        .map(|ast| body::event(ast, &outer, cx.errors))
        .collect();
    let paddr_reads = outer.paddr_reads.into_inner();
    let body = Body {
        events,
        processes,
        entries,
    };
    (body, paddr_reads)
}

/// What building one program reads and reports to.
struct Cx<'a, 's> {
    names: &'a Names<'s>,
    file: &'a str,
    errors: &'a mut Vec<Diagnostic>,
}

impl Cx<'_, '_> {
    fn error(&mut self, message: String, span: &Range<usize>) {
        self.errors
            .push(Diagnostic::at(message, span.clone(), self.file));
    }

    fn ty(&self, ty: &Type) -> Result<TypeRef, String> {
        type_ref(ty, self.names)
    }
}

/// Each import's alias, to the file the store read for it, the first
/// import of an alias winning; each Pancake file's exports checked at the
/// project's first import of it.
fn imports<'s>(
    pd: PdId,
    p: &'s ast::Program,
    foreign: &ForeignModules,
    cx: &mut Cx<'_, '_>,
) -> HashMap<&'s str, ModuleId> {
    let mut out = HashMap::new();
    for import in &p.imports {
        if ForeignKind::of(&import.path).is_none() {
            cx.error(
                format!(
                    "import \"{}\": not a C or Pancake file",
                    import.path.display()
                ),
                &import.span,
            );
            continue;
        }
        let Some(module) = foreign.module(&import.path) else {
            cx.error(
                format!(
                    "import '{}': \"{}\" was not read",
                    import.alias,
                    import.path.display()
                ),
                &import.span,
            );
            continue;
        };
        let in_earlier_pd = foreign
            .links
            .iter()
            .take(pd.index())
            .flatten()
            .any(|l| l.module == module);
        let in_this_one = out.values().any(|&m| m == module);
        if !in_earlier_pd && !in_this_one {
            exports(&import.alias, &foreign.modules[module], cx);
        }
        out.entry(import.alias.as_str()).or_insert(module);
    }
    out
}

/// Every export of a Pancake file, called or not (cake compiles the whole
/// file): within the arguments C can pass one, and not named like a
/// Microkit entry point the generated C defines. Each is reported at the
/// export, in its file.
fn exports(alias: &str, module: &ForeignModule, cx: &mut Cx<'_, '_>) {
    if module.lang() != ForeignLang::Pancake {
        return;
    }
    let file = module.file.display().to_string();
    for f in &module.exports {
        let arity = f.params.len();
        if arity > MAX_EXPORT_ARGS {
            cx.errors.push(Diagnostic::at(
                format!(
                    "Pancake export `{}` (imported as `{alias}`) takes {arity} arguments; \
                     C can call an exported Pancake function with at most \
                     {MAX_EXPORT_ARGS} (a CakeML limit)",
                    f.name
                ),
                f.span.clone(),
                file.clone(),
            ));
        }
        if ENTRY_POINTS.contains(&f.name.as_str()) {
            cx.errors.push(Diagnostic::at(
                format!(
                    "Pancake export `{}` (imported as `{alias}`) clashes with the \
                     Microkit entry point the generated C defines under that name — \
                     rename the export",
                    f.name
                ),
                f.span.clone(),
                file.clone(),
            ));
        }
    }
}

/// Reject a program's duplicate declarations, each kind its own namespace.
fn declarations(p: &ast::Program, cx: &mut Cx<'_, '_>) {
    let file = cx.file;
    let errors = &mut *cx.errors;
    let imports = p.imports.iter().map(|i| (i.alias.as_str(), &i.span));
    reject_duplicates("import alias", imports, file, errors);
    let mappings = p.mappings.iter().map(|m| (m.name.as_str(), &m.span));
    reject_duplicates("mapping", mappings, file, errors);
    let locals = p.vars.iter().map(|v| (v.var_name.as_str(), &v.span));
    reject_duplicates("variable", locals, file, errors);
    let events = p.events.iter().map(|e| (e.name.as_str(), &e.span));
    reject_duplicates("event", events, file, errors);
    let processes = p.processes.iter().map(|q| (q.name.as_str(), &q.span));
    reject_duplicates("process", processes, file, errors);
}

/// A mapping, its region resolved and its vaddr read from the layout.
fn mapping(m: &ast::MappingDecl, pd: PdId, cx: &mut Cx<'_, '_>) -> Option<Mapping> {
    let Some(&region) = cx.names.mrs.get(m.mem_region.as_str()) else {
        let at = m.mem_region_offset..m.mem_region_offset + m.mem_region.len();
        cx.error(
            format!("memory region '{}' is not declared", m.mem_region),
            &at,
        );
        return None;
    };
    Some(Mapping {
        pd,
        name: m.name.clone(),
        region,
        // A written vaddr; the rest are allocated once every program is
        // resolved (`vaddr.rs`).
        vaddr: m.vaddr.map_or(0, |a| a.value()),
        pinned: m.vaddr.is_some(),
        perms: m.perms,
        cached: m.cached,
        label: m.security_label,
        paddr_read: false,
        span: m.span.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{
        BodyVarId, BodyVarKind, EventId, FfnId, LocalVarId, ModuleId, MrId, PdId, StructId,
    };
    use crate::error::Diagnostics;
    use crate::rast::env::{ast_of, build, build_data, built, built_with, store};
    use crate::rast::{ExprKind, Rast, Stmt};

    const FIS: &str = "struct Slot { seq: uint16; }
        MemoryRegion mr(0x1000);
        ProtectionDomain a(1);
        ProtectionDomain b(2);";

    /// The one import, `x.pnk`, exporting `f` and `h`.
    const X_PNK: &str = "export fun 1 f(1 x) { return x; }\nexport fun 1 h(1 x) { return x; }";

    /// The programs resolved against `x.pnk`.
    fn resolved(programs: &[(&str, &str)]) -> Result<(Rast, Diagnostics), Diagnostics> {
        built_with(FIS, programs, &[("x.pnk", X_PNK)])
    }

    const A: &str = r#"import "x.pnk" as x;
        Mapping m(mr, "rw");
        d: uint8;
        s: Slot;
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
        proc Helper(k: int) { Skip; }
        evt e.|p: Slot|: x.f(p);"#;

    #[test]
    fn declarations_are_built_in_source_order() {
        let (Rast { env, bodies }, _) = resolved(&[("a", A)]).expect("builds");
        let p = &bodies[PdId::new(0)];
        assert_eq!(env.pds[PdId::new(0)].name, "a");
        assert_eq!(env.locals.len(), 2, "one per PD, b's empty");
        let names: Vec<_> = p.processes.iter().map(|q| q.sig.name.as_str()).collect();
        assert_eq!(names, ["Init", "Notified", "Helper"]);
        let entries: Vec<_> = p
            .entries
            .iter()
            .map(|e| (e.entry.as_str(), e.process))
            .collect();
        assert_eq!(
            entries,
            [("init", ProcId::new(0)), ("notified", ProcId::new(1))]
        );
    }

    #[test]
    fn a_struct_type_names_the_system_struct() {
        let env = resolved(&[("a", A)]).expect("builds").0.env;
        assert_eq!(
            env.locals[PdId::new(0)][LocalVarId::new(1)].ty,
            TypeRef::Struct(StructId::new(0))
        );
    }

    #[test]
    fn an_unknown_region_or_alias_is_reported_where_it_is_written() {
        let fi = r#"Mapping m(nowhere, "rw");
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { Skip; }
            evt e: y.f();"#;
        let err = built(FIS, &[("a", fi)]).expect_err("rejected");
        let at: Vec<(&str, &str)> = err
            .0
            .iter()
            .map(|d| (d.message(), fi[d.span().start..].trim_start()))
            .collect();
        for (message, written) in [
            ("memory region 'nowhere' is not declared", "nowhere"),
            ("event 'e': import alias 'y' is not declared", "y.f"),
        ] {
            assert!(
                at.iter()
                    .any(|(m, s)| m.contains(message) && s.starts_with(written)),
                "`{message}` not at `{written}` in {at:#?}"
            );
        }
    }

    #[test]
    fn mapping_has_its_region_and_allocated_vaddr() {
        let env = resolved(&[("a", A)]).expect("builds").0.env;
        let m = &env.mappings[MappingId::new(0)];
        assert_eq!((m.pd, m.region), (PdId::new(0), MrId::new(0)));
        assert!(m.vaddr > 0);
    }

    #[test]
    fn parameters_and_carriers_open_their_bodys_locals() {
        let (Rast { bodies, .. }, _) = resolved(&[("a", A)]).expect("builds");
        let b = &bodies[PdId::new(0)];
        // The signature has the types; the body's first vars the names.
        assert_eq!(b.processes[ProcId::new(2)].sig.params.len(), 1);
        let helper = &b.processes[ProcId::new(2)];
        assert_eq!(helper.body_vars[BodyVarId::new(0)].kind, BodyVarKind::Param);
        assert!(helper.body_vars[BodyVarId::new(0)].ty.is_none());
        assert_eq!(b.events[EventId::new(0)].sig.carriers.len(), 1);
        let e = &b.events[EventId::new(0)];
        assert_eq!(e.body_vars[BodyVarId::new(0)].name, "p");
        assert_eq!(e.body_vars[BodyVarId::new(0)].kind, BodyVarKind::Carrier);
    }

    #[test]
    fn every_pancake_export_is_checked_at_its_declaration() {
        // Neither is called: cake compiles the whole file.
        let pnk = "export fun 1 five(1 a, 1 b, 1 c, 1 d, 1 e) { return a; }\n\
                   export fun 1 notified(1 ch) { return ch; }\n";
        let fi = r#"import "x.pnk" as x;
            import "x.pnk" as y;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { Skip; }"#;
        // Imported three times, reported once.
        let b = fi.replace("import \"x.pnk\" as y;", "");
        let err =
            built_with(FIS, &[("a", fi), ("b", &b)], &[("x.pnk", pnk)]).expect_err("rejected");
        assert_eq!(err.0.len(), 2, "{err}");
        let at = |needle: &str| {
            let d = err
                .0
                .iter()
                .find(|d| d.message().contains(needle))
                .unwrap_or_else(|| panic!("`{needle}` not in {err}"));
            assert_eq!(d.filename(), Some("x.pnk"));
            &pnk[d.span().start..]
        };
        assert!(at("`five` (imported as `x`) takes 5 arguments").starts_with("export fun 1 five"));
        assert!(at("at most 4").starts_with("export fun 1 five"));
        assert!(
            at("`notified` (imported as `x`) clashes with the Microkit entry point")
                .starts_with("export fun 1 notified")
        );
    }

    #[test]
    fn a_function_called_under_two_aliases_is_one_ffi() {
        let b = r#"import "x.pnk" as y;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { Skip; }
            evt g: y.f(1);"#;
        let (Rast { env, bodies }, _) = resolved(&[("a", A), ("b", b)]).expect("builds");
        // `h` is never called.
        assert_eq!(env.ffis.len(), 1);
        let callee = |p: usize| {
            let Stmt::Call(call) = &bodies[PdId::new(p)].events[EventId::new(0)].body[0] else {
                panic!("a call");
            };
            let ExprKind::Call { callee, .. } = call.kind else {
                panic!("a call");
            };
            callee
        };
        assert_eq!(callee(0), callee(1));
    }

    #[test]
    fn a_call_resolves_to_the_read_function_or_is_reported() {
        let rawast = ast_of(FIS, &[("a", A)]);
        let mut foreign = store(&rawast, &[("x.pnk", X_PNK)]);
        let (env, _) = build_data(&rawast).expect("builds the data layer");
        let (Rast { env, bodies }, _) = build(&rawast, env, &mut foreign).expect("builds");
        let b = &bodies[PdId::new(0)];
        let Stmt::Call(call) = &b.events[EventId::new(0)].body[0] else {
            panic!("x.f(p)");
        };
        let ExprKind::Call { callee, .. } = &call.kind else {
            panic!("a call");
        };
        assert_eq!(*callee, FfnId::new(0));
        assert_eq!(env.ffis[*callee].name, "f");
        // The store says where it is.
        assert_eq!(foreign.ffis[*callee].module, ModuleId::new(0));
        assert_eq!(foreign.function(*callee).1.name, "f");
        // The module is loaded but declares no `g`.
        let e = resolved(&[("a", &A.replace("x.f(p)", "x.g(p)"))])
            .expect_err("rejected")
            .to_string();
        assert!(
            e.contains("event 'e': foreign function 'x.g' is not declared"),
            "{e}"
        );
        // The module was never read: only a test reaches this, the driver
        // fails in `load` first.
        let e = built(FIS, &[("a", A)]).expect_err("rejected").to_string();
        assert!(e.contains("import 'x': \"x.pnk\" was not read"), "{e}");
    }
}
