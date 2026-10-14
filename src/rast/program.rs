//! One `.fi` program, resolved: its imports, local structs, mappings,
//! globals, events, processes and entry points, each in its own arena.
//!
//! A program's items are reachable only from that program, so their ids
//! index the program's arenas and need no PD beside them. Events and
//! processes each own the table of their body's variables (`body.rs`).

use std::collections::{BTreeSet, HashMap};
use std::mem::take;
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::ast::{self, PdProgram, Permission, SecurityLabel, Type};
use crate::error::Diagnostic;
use crate::foreign::{ForeignLang, ForeignModule, ForeignModules};

use super::body;
use super::id::{
    EventId, GlobalId, IdVec, Idx, ImportId, LocalId, LocalStructId, MappingId, ModuleId, MrId,
    PdId, ProcId,
};
use super::layout::Vaddrs;
use super::scope::Outer;
use super::system::{report, structure};
use super::tree::{index, reject_duplicates, type_ref, Names};
use super::{Comm, Event, Expr, ExprKind, Local, LocalKind, Proc, Rast, Stmt, Struct, TypeRef};

/// A `.fi` program: the implementation of one protection domain.
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    /// The protection domain it implements.
    pub pd: PdId,
    /// The `.fi` file, for diagnostics.
    pub file: String,
    /// Imports, in source order.
    pub imports: IdVec<ImportId, Import>,
    /// Program-local structs, in source order.
    pub structs: IdVec<LocalStructId, Struct>,
    /// Memory mappings, in source order.
    pub mappings: IdVec<MappingId, Mapping>,
    /// Global variables, in source order.
    pub globals: IdVec<GlobalId, Global>,
    /// Events, in source order.
    pub events: IdVec<EventId, EventDecl>,
    /// Processes, in source order.
    pub processes: IdVec<ProcId, ProcessDecl>,
    /// Platform entry points, each bound to its process.
    pub entries: Vec<Entry>,
}

impl Program {
    /// The mappings whose `m.paddr` the program reads.
    fn paddrs(&self) -> BTreeSet<MappingId> {
        let mut out = BTreeSet::new();
        for evt in self.events.iter() {
            for stmt in &evt.body {
                match stmt {
                    Stmt::Assign { rhs, .. } => paddrs_in(rhs, &mut out),
                    Stmt::Call(call) => paddrs_in(call, &mut out),
                    Stmt::Decl(_) => {}
                }
            }
        }
        for process in self.processes.iter() {
            paddrs_in_proc(&process.body, &mut out);
        }
        out
    }
}

fn paddrs_in(e: &Expr, out: &mut BTreeSet<MappingId>) {
    match &e.kind {
        ExprKind::Paddr(m) => {
            out.insert(*m);
        }
        ExprKind::Call { args, .. } => args.iter().for_each(|a| paddrs_in(a, out)),
        ExprKind::Unary { operand, .. } | ExprKind::Cast { expr: operand, .. } => {
            paddrs_in(operand, out);
        }
        ExprKind::Field { base, .. } => paddrs_in(base, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            paddrs_in(lhs, out);
            paddrs_in(rhs, out);
        }
        ExprKind::Lit(_) | ExprKind::Var(_) | ExprKind::Vaddr(_) | ExprKind::Sizeof(_) => {}
    }
}

fn paddrs_in_proc(p: &Proc, out: &mut BTreeSet<MappingId>) {
    match p {
        Proc::Prefix(event, rest) => {
            if let Event::Comm(Comm::Send { expr, .. }) = event {
                paddrs_in(expr, out);
            }
            paddrs_in_proc(rest, out);
        }
        Proc::Guard(guard, inner) => {
            paddrs_in(guard, out);
            paddrs_in_proc(inner, out);
        }
        Proc::Seq(parts) => parts.iter().for_each(|q| paddrs_in_proc(q, out)),
        Proc::Choice { branches, default } => {
            for b in branches {
                paddrs_in_proc(b, out);
            }
            if let Some(d) = default {
                paddrs_in_proc(d, out);
            }
        }
        Proc::Skip | Proc::Div | Proc::Ref { .. } | Proc::Decl(_) => {}
    }
}

/// `import "file" as alias;`.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    /// The alias calls are written through.
    pub alias: String,
    /// The language, from the extension.
    pub lang: ForeignLang,
    /// Whether a C import is a header (separate driver) rather than a file
    /// inlined into the unit.
    pub header: bool,
    /// The path as written, relative to the project.
    pub path: PathBuf,
    /// The file it loaded.
    pub module: ModuleId,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A memory mapping.
#[derive(Debug, Clone, Serialize)]
pub struct Mapping {
    /// Its name.
    pub name: String,
    /// The region it maps.
    pub region: MrId,
    /// Its virtual address, written or allocated.
    pub vaddr: u64,
    /// Access permissions.
    pub perms: Permission,
    /// Whether the mapping is cached.
    pub cached: bool,
    /// Security label.
    pub label: SecurityLabel,
    /// Whether a body reads its `.paddr`, which the loader then patches in.
    pub paddr_read: bool,
    /// Byte span: the mapping's in the `.fi`, a channel buffer's channel's
    /// in the `.fis`.
    pub span: Range<usize>,
}

/// A global variable.
#[derive(Debug, Clone, Serialize)]
pub struct Global {
    /// Its name.
    pub name: String,
    /// Its declared type.
    pub ty: TypeRef,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// An event: `evt name(carriers) { statements }`.
#[derive(Debug, Clone, Serialize)]
pub struct EventDecl {
    /// Its name.
    pub name: String,
    /// The carriers, in order: entries of `locals`.
    pub carriers: Vec<LocalId>,
    /// Every variable of the body: carriers, then locals in source order.
    pub locals: IdVec<LocalId, Local>,
    /// The statements.
    pub body: Vec<Stmt>,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A process: `proc Name(params) { body }`.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessDecl {
    /// Its name.
    pub name: String,
    /// The parameters, in order: entries of `locals`.
    pub params: Vec<LocalId>,
    /// Every variable of the body: parameters, `x: T;` locals and receive
    /// binders, in source order.
    pub locals: IdVec<LocalId, Local>,
    /// The process term.
    pub body: Proc,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// `@bind(platform.entry)` on a process.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// Platform namespace, e.g. `microkit`.
    pub platform: String,
    /// Entry point within it, e.g. `notified`.
    pub entry: String,
    /// The bound process.
    pub process: ProcId,
}

/// Build one program, moving its imports' files into `rast.modules`:
/// the declarations, then the bodies (`body.rs`), processes before events
/// so an event naming a process variable gets a hint. `None` when the
/// `.fi` names no protection domain.
pub(super) fn build<'s>(
    pd_program: &'s PdProgram,
    rast: &mut Rast,
    names: &Names<'s>,
    foreign: &mut ForeignModules,
    vaddrs: &Vaddrs<'s>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Program> {
    let p = &pd_program.program;
    let pd_name = pd_program.pd_name.as_str();
    let mut cx = Cx {
        names,
        local: index(p.structs.iter().map(|s| s.name.as_str())),
        file: &p.filename,
        errors,
    };
    declarations(p, &mut cx);
    let Some(&pd) = names.pds.get(pd_name) else {
        cx.error(
            format!(
                "the system declares no protection domain '{pd_name}' for this file to implement"
            ),
            &(0..0),
        );
        return None;
    };
    let mut program = Program {
        pd,
        file: p.filename.clone(),
        imports: IdVec::new(),
        structs: IdVec::new(),
        mappings: IdVec::new(),
        globals: IdVec::new(),
        events: IdVec::new(),
        processes: IdVec::new(),
        entries: Vec::new(),
    };
    imports(p, rast, foreign, &mut cx, &mut program);
    for s in &p.structs {
        match structure(s, names, Some(&cx.local)) {
            Ok(s) => {
                program.structs.push(s);
            }
            Err(faults) => report(faults, cx.file, cx.errors),
        }
    }
    for m in &p.mappings {
        if let Some(m) = mapping(m, pd_name, vaddrs, &mut cx) {
            program.mappings.push(m);
        }
    }
    for v in &p.vars {
        match cx.ty(&v.type_name) {
            Ok(ty) => {
                program.globals.push(Global {
                    name: v.var_name.clone(),
                    ty,
                    span: v.span.clone(),
                });
            }
            Err(message) => cx.error(message, &v.span),
        }
    }
    for evt in &p.events {
        let (locals, carriers) = cx.locals(&evt.carriers, LocalKind::Carrier, &evt.span);
        program.events.push(EventDecl {
            name: evt.name.clone(),
            carriers,
            locals,
            body: Vec::new(),
            span: evt.span.clone(),
        });
    }
    for proc in &p.processes {
        let (locals, params) = cx.locals(&proc.params, LocalKind::Param, &proc.span);
        program.processes.push(ProcessDecl {
            name: proc.name.clone(),
            params,
            locals,
            body: Proc::Skip,
            span: proc.span.clone(),
        });
    }
    program.entries = p
        .entry_bindings
        .iter()
        .map(|b| Entry {
            platform: b.platform.clone(),
            entry: b.entry.clone(),
            process: ProcId::new(b.process),
        })
        .collect();
    bodies(p, &mut program, &rast.modules, &mut cx);
    for m in program.paddrs() {
        program.mappings[m].paddr_read = true;
    }
    Some(program)
}

/// Lower every process and event body of `program`.
fn bodies(
    p: &ast::Program,
    program: &mut Program,
    modules: &IdVec<ModuleId, ForeignModule>,
    cx: &mut Cx<'_, '_>,
) {
    let mut processes = take(&mut program.processes);
    let mut events = take(&mut program.events);
    let mut outer = Outer {
        names: cx.names,
        local_structs: &cx.local,
        file: cx.file,
        globals: index(p.vars.iter().map(|v| v.var_name.as_str())),
        mappings: index(p.mappings.iter().map(|m| m.name.as_str())),
        events: index(p.events.iter().map(|e| e.name.as_str())),
        processes: index(p.processes.iter().map(|q| q.name.as_str())),
        arity: (
            p.processes.iter().map(|q| q.params.len()).collect(),
            p.events.iter().map(|e| e.carriers.len()).collect(),
        ),
        imports: &program.imports,
        modules,
        process_vars: HashMap::new(),
    };
    for ((id, decl), ast) in processes.iter_enumerated_mut().zip(&p.processes) {
        let entry = program.entries.iter().any(|e| e.process == id);
        body::process(ast, decl, entry, &outer, cx.errors);
    }
    for decl in processes.iter() {
        for local in decl.locals.iter() {
            outer
                .process_vars
                .entry(local.name.clone())
                .or_insert_with(|| decl.name.clone());
        }
    }
    for (decl, ast) in events.iter_mut().zip(&p.events) {
        body::event(ast, decl, &outer, cx.errors);
    }
    program.processes = processes;
    program.events = events;
}

/// What building one program's declarations reads and reports to.
struct Cx<'a, 's> {
    names: &'a Names<'s>,
    /// The program's own structs, which a type looks in first.
    local: HashMap<&'s str, LocalStructId>,
    file: &'a str,
    errors: &'a mut Vec<Diagnostic>,
}

impl Cx<'_, '_> {
    fn error(&mut self, message: String, span: &Range<usize>) {
        self.errors
            .push(Diagnostic::at(message, span.clone(), self.file.to_owned()));
    }

    fn ty(&self, ty: &Type) -> Result<TypeRef, String> {
        type_ref(ty, self.names, Some(&self.local))
    }

    /// A body's first locals, the declared `(type, name)` pairs of a
    /// signature; returns the table and their ids in order.
    fn locals(
        &mut self,
        decls: &[(Type, String)],
        kind: LocalKind,
        span: &Range<usize>,
    ) -> (IdVec<LocalId, Local>, Vec<LocalId>) {
        let mut locals = IdVec::new();
        let mut ids = Vec::new();
        for (ty, name) in decls {
            match self.ty(ty) {
                Ok(ty) => ids.push(locals.push(Local {
                    name: name.clone(),
                    ty: Some(ty),
                    kind,
                    span: span.clone(),
                })),
                Err(message) => self.error(message, span),
            }
        }
        (locals, ids)
    }
}

/// Each import, its file moved into `rast.modules` by the first import
/// of it.
fn imports(
    p: &ast::Program,
    rast: &mut Rast,
    foreign: &mut ForeignModules,
    cx: &mut Cx<'_, '_>,
    program: &mut Program,
) {
    for import in &p.imports {
        let Some(path) = import.resolved() else {
            cx.error(
                format!("import '{}' was not loaded", import.alias()),
                import.span(),
            );
            continue;
        };
        let found = rast
            .modules
            .iter_enumerated()
            .find_map(|(id, m)| (m.path == path).then_some(id));
        let module = if let Some(id) = found {
            id
        } else if let Some(module) = foreign.take(path) {
            rast.modules.push(module)
        } else {
            cx.error(
                format!(
                    "import '{}': \"{}\" was not read",
                    import.alias(),
                    path.display()
                ),
                import.span(),
            );
            continue;
        };
        program.imports.push(Import {
            alias: import.alias().to_owned(),
            lang: import.lang(),
            header: matches!(import, ast::Import::CHeader { .. }),
            path: import.path().to_path_buf(),
            module,
            span: import.span().clone(),
        });
    }
}

/// Reject a program's duplicate declarations, each kind its own namespace,
/// and a struct named like a system struct.
fn declarations(p: &ast::Program, cx: &mut Cx<'_, '_>) {
    let file = cx.file;
    let errors = &mut *cx.errors;
    let imports = p.imports.iter().map(|i| (i.alias(), i.span()));
    reject_duplicates("import alias", imports, file, errors);
    let structs = p.structs.iter().map(|s| (s.name.as_str(), &s.span));
    reject_duplicates("struct", structs, file, errors);
    let mappings = p.mappings.iter().map(|m| (m.name.as_str(), &m.span));
    reject_duplicates("mapping", mappings, file, errors);
    let globals = p.vars.iter().map(|v| (v.var_name.as_str(), &v.span));
    reject_duplicates("variable", globals, file, errors);
    let events = p.events.iter().map(|e| (e.name.as_str(), &e.span));
    reject_duplicates("event", events, file, errors);
    let processes = p.processes.iter().map(|q| (q.name.as_str(), &q.span));
    reject_duplicates("process", processes, file, errors);
    for s in &p.structs {
        if cx.names.structs.contains_key(s.name.as_str()) {
            cx.error(
                format!(
                    "struct '{}' shadows the system struct of the same name (declared in the .fis)",
                    s.name
                ),
                &s.span,
            );
        }
    }
}

/// A mapping, its region resolved and its vaddr read from the layout.
fn mapping(
    m: &ast::MappingDecl,
    pd_name: &str,
    vaddrs: &Vaddrs<'_>,
    cx: &mut Cx<'_, '_>,
) -> Option<Mapping> {
    let Some(&region) = cx.names.mrs.get(m.mem_region.as_str()) else {
        let at = m.mem_region_offset..m.mem_region_offset + m.mem_region.len();
        cx.error(
            format!("memory region '{}' is not declared", m.mem_region),
            &at,
        );
        return None;
    };
    let Some(&vaddr) = vaddrs.mappings.get(&(pd_name, m.name.as_str())) else {
        cx.error(format!("mapping '{}' has no vaddr", m.name), &m.span);
        return None;
    };
    Some(Mapping {
        name: m.name.clone(),
        region,
        vaddr,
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
    use crate::error::Diagnostics;
    use crate::rast::tree::{built, built_with};
    use crate::rast::{ProgId, StructId, StructRef};

    const FIS: &str = "struct Slot { seq: uint16; }
        MemoryRegion mr(0x1000);
        ProtectionDomain a(1);
        ProtectionDomain b(2);";

    /// The one import, `x.pnk`, exporting `f`.
    const X_PNK: &str = "export fun 1 f(1 x) { return x; }";

    /// The programs resolved against `x.pnk`.
    fn resolved(programs: &[(&str, &str)]) -> Result<(Rast, Diagnostics), Diagnostics> {
        built_with(FIS, programs, &[("x.pnk", X_PNK)])
    }

    const A: &str = r#"import "x.pnk" as x;
        struct Desc { flags: uint8; }
        Mapping m(mr, "rw");
        d: Desc;
        s: Slot;
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
        proc Helper(k: int) { Skip; }
        evt e.|p: Slot|: x.f(p);"#;

    #[test]
    fn declarations_are_built_in_source_order() {
        let rast = resolved(&[("a", A)]).expect("builds").0;
        let p = &rast.programs[ProgId::new(0)];
        assert_eq!(p.pd, PdId::new(0));
        assert_eq!(rast.pds[p.pd].name, "a");
        assert_eq!(rast.programs.len(), 1, "b has no program");
        let names: Vec<_> = p.processes.iter().map(|q| q.name.as_str()).collect();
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
    fn struct_types_name_the_local_or_the_system_struct() {
        let rast = resolved(&[("a", A)]).expect("builds").0;
        let p = &rast.programs[ProgId::new(0)];
        assert_eq!(
            p.globals[GlobalId::new(0)].ty,
            TypeRef::Struct(StructRef::Local(LocalStructId::new(0)))
        );
        assert_eq!(
            p.globals[GlobalId::new(1)].ty,
            TypeRef::Struct(StructRef::System(StructId::new(0)))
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
        let rast = resolved(&[("a", A)]).expect("builds").0;
        let m = &rast.programs[ProgId::new(0)].mappings[MappingId::new(0)];
        assert_eq!(m.region, MrId::new(0));
        assert!(m.vaddr > 0);
    }

    #[test]
    fn parameters_and_carriers_open_their_bodys_locals() {
        let rast = resolved(&[("a", A)]).expect("builds").0;
        let p = &rast.programs[ProgId::new(0)];
        let helper = &p.processes[ProcId::new(2)];
        assert_eq!(helper.params, [LocalId::new(0)]);
        assert_eq!(helper.locals[LocalId::new(0)].kind, LocalKind::Param);
        let e = &p.events[EventId::new(0)];
        assert_eq!(e.locals[e.carriers[0]].name, "p");
        assert_eq!(e.locals[e.carriers[0]].kind, LocalKind::Carrier);
    }

    #[test]
    fn imports_of_one_file_share_its_module() {
        let b = r#"import "x.pnk" as y;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { Skip; }"#;
        let rast = resolved(&[("a", A), ("b", b)]).expect("builds").0;
        assert_eq!(rast.modules.len(), 1);
        let module = |p: usize| rast.programs[ProgId::new(p)].imports[ImportId::new(0)].module;
        assert_eq!(module(0), module(1));
    }

    #[test]
    fn a_call_resolves_to_the_read_function_or_is_reported() {
        let rast = resolved(&[("a", A)]).expect("builds").0;
        let p = &rast.programs[ProgId::new(0)];
        let Stmt::Call(call) = &p.events[EventId::new(0)].body[0] else {
            panic!("x.f(p)");
        };
        let ExprKind::Call { callee, .. } = &call.kind else {
            panic!("a call");
        };
        assert_eq!(callee.import, ImportId::new(0));
        assert_eq!(callee.function.index, 0);
        assert_eq!(
            rast.modules[callee.function.module].path,
            PathBuf::from("x.pnk")
        );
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

    #[test]
    fn a_file_naming_no_pd_is_reported() {
        let err = built(FIS, &[("ghost", "")]).expect_err("no PD 'ghost'");
        assert!(err.to_string().contains("no protection domain 'ghost'"));
    }
}
