//! One `.fi` program, typed: its imports with their signatures (Φ), its
//! local structs laid out, its globals, events and processes with every
//! variable typed, and its protection domain's end of each channel.
//!
//! A receive binder takes its channel's payload type; every other
//! variable its declared type. Bodies are typed by `expr.rs` and
//! `body.rs`.

use std::mem::take;
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::error::Diagnostic;
use crate::foreign::ForeignLang;
use crate::rast::{
    self, ChanId, Decls, Endpoint, EventId, GlobalId, IdVec, Idx, ImportId, LocalId, LocalKind,
    LocalStructId, MappingId, ModuleId, PdId, ProcId, StructId, StructRef, TypeRef,
};

use super::body::{Local, Proc, Stmt};
use super::system::{Channel, Layouts, Struct};
use super::ty::{fn_sig, lower, FnSig, Ty, TyNames, Values};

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
    /// Memory mappings, in source order; a channel's buffer is mapped by
    /// the channel.
    pub mappings: IdVec<MappingId, rast::Mapping>,
    /// Global variables, in source order.
    pub globals: IdVec<GlobalId, Global>,
    /// Events, in source order.
    pub events: IdVec<EventId, EventDecl>,
    /// Processes, in source order.
    pub processes: IdVec<ProcId, ProcessDecl>,
    /// Platform entry points, each bound to its process.
    pub entries: Vec<rast::Entry>,
    /// This protection domain's end of each channel; `None` for a channel
    /// it is not an endpoint of.
    pub chans: IdVec<ChanId, Option<ChanEnd>>,
    /// Its IRQ's Microkit channel id, if it has an IRQ.
    pub irq_id: Option<u32>,
}

/// A protection domain's end of a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ChanEnd {
    /// Which end it holds.
    pub endpoint: Endpoint,
    /// Its Microkit channel id in this protection domain.
    pub id: u32,
}

/// `import "file" as alias;`, with the signatures of the file's functions.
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
    /// Φ: one entry per function of the file, in its order.
    pub phi: Vec<Imported>,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// One function of an imported file.
#[derive(Debug, Clone, Serialize)]
pub struct Imported {
    /// Its name in the file.
    pub name: String,
    /// Its signature, or why fic cannot express it.
    pub sig: Result<FnSig, String>,
}

/// A global variable.
#[derive(Debug, Clone, Serialize)]
pub struct Global {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: Ty,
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

/// Type one program's declarations, taking each body's variables out of
/// `bodies`. `None` when one does not type; the bodies are left empty for
/// the body typing.
pub(super) fn build(
    decls: &Decls,
    p: &rast::Program,
    rast: &mut rast::ProgramBodies,
    values: &Values,
    system: &IdVec<StructId, Option<Struct>>,
    chans: &IdVec<ChanId, Option<Channel>>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Program> {
    let names = TyNames {
        decls,
        program: Some(p),
    };
    let file = p.file.as_str();
    let structs = Layouts::local(decls, p, system).finish(&p.structs, values, file, errors);

    let imports = imports(decls, p);

    let globals = globals(p, values, names, errors);
    let mut ok = true;

    let mut events = IdVec::new();
    for (e, body) in p.events.iter().zip(rast.events.iter_mut()) {
        let who = format!("event '{}'", e.name);
        let sig = Sig {
            types: &e.carriers,
            span: &e.span,
        };
        match locals(
            take(&mut body.locals),
            &who,
            sig,
            values,
            chans,
            names,
            file,
            errors,
        ) {
            Some(locals) => {
                events.push(EventDecl {
                    name: e.name.clone(),
                    carriers: (0..e.carriers.len()).map(LocalId::new).collect(),
                    locals,
                    body: Vec::new(),
                    span: e.span.clone(),
                });
            }
            None => ok = false,
        }
    }

    let mut processes = IdVec::new();
    for (q, body) in p.processes.iter().zip(rast.processes.iter_mut()) {
        let who = format!("process '{}'", q.name);
        let sig = Sig {
            types: &q.params,
            span: &q.span,
        };
        match locals(
            take(&mut body.locals),
            &who,
            sig,
            values,
            chans,
            names,
            file,
            errors,
        ) {
            Some(locals) => {
                processes.push(ProcessDecl {
                    name: q.name.clone(),
                    params: (0..q.params.len()).map(LocalId::new).collect(),
                    locals,
                    body: Proc::Skip,
                    span: q.span.clone(),
                });
            }
            None => ok = false,
        }
    }

    let chans = ends(decls, p);

    let structs: Option<IdVec<LocalStructId, Struct>> = structs
        .iter()
        .map(Option::clone)
        .collect::<Option<Vec<_>>>()
        .map(IdVec::from_iter);
    let (structs, globals) = (structs?, globals?);
    ok.then_some(Program {
        pd: p.pd,
        file: p.file.clone(),
        imports,
        structs,
        mappings: p.mappings.clone(),
        globals,
        events,
        processes,
        entries: p.entries.clone(),
        chans,
        irq_id: decls.irq_ids[p.pd],
    })
}

/// The imports with Φ: each read file's signatures, lowered in this
/// program's struct scope.
fn imports(decls: &Decls, p: &rast::Program) -> IdVec<ImportId, Import> {
    let struct_ref = |name: &str| {
        let local = p.structs.iter_enumerated().find(|(_, s)| s.name == name);
        let system = decls
            .structs
            .iter_enumerated()
            .find(|(_, s)| s.name == name);
        match (local, system) {
            (Some((id, _)), _) => Some(StructRef::Local(id)),
            (None, Some((id, _))) => Some(StructRef::System(id)),
            (None, None) => None,
        }
    };
    p.imports
        .iter()
        .map(|i| {
            let phi = decls.modules[i.module]
                .ffi
                .iter()
                .map(|f| Imported {
                    name: f.name.clone(),
                    sig: fn_sig(f, i.lang, &struct_ref)
                        .and_then(|sig| separately_compiled(i, p, sig)),
                })
                .collect();
            Import {
                alias: i.alias.clone(),
                lang: i.lang,
                header: i.header,
                path: i.path.clone(),
                module: i.module,
                phi,
                span: i.span.clone(),
            }
        })
        .collect()
}

/// A separately compiled driver's (a `.h` import's) signature, which may
/// name data-layer structs only.
fn separately_compiled(i: &rast::Import, p: &rast::Program, sig: FnSig) -> Result<FnSig, String> {
    if !i.header {
        return Ok(sig);
    }
    let local = sig.params.iter().chain(&sig.ret).find_map(|t| match t {
        Ty::Struct(StructRef::Local(id)) => Some(&p.structs[*id].name),
        _ => None,
    });
    match local {
        Some(name) => Err(format!(
            "it names the program's local struct '{name}', which a separately compiled \
             driver cannot see; declare the struct in the .fis"
        )),
        None => Ok(sig),
    }
}

/// The program's end of each channel.
fn ends(decls: &Decls, p: &rast::Program) -> IdVec<ChanId, Option<ChanEnd>> {
    decls
        .chans
        .iter()
        .map(|c| {
            let (endpoint, end) = if c.sender.pd == p.pd {
                (Endpoint::Sender, c.sender)
            } else if c.receiver.pd == p.pd {
                (Endpoint::Receiver, c.receiver)
            } else {
                return None;
            };
            Some(ChanEnd {
                endpoint,
                id: end.id,
            })
        })
        .collect()
}

/// Type the program's globals; `None` when one does not type.
fn globals(
    p: &rast::Program,
    values: &Values,
    names: TyNames<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<IdVec<GlobalId, Global>> {
    let mut out = IdVec::new();
    let mut ok = true;
    for g in p.globals.iter() {
        match lower(&g.ty, values, names) {
            Ok(ty) => {
                out.push(Global {
                    name: g.name.clone(),
                    ty,
                    span: g.span.clone(),
                });
            }
            Err(m) => {
                errors.push(Diagnostic::at(
                    format!("variable '{}': {m}", g.name),
                    g.span.clone(),
                    p.file.clone(),
                ));
                ok = false;
            }
        }
    }
    ok.then_some(out)
}

/// A body's signature: its parameters' or carriers' types, the body's
/// first locals, and the span a variable with no span of its own is
/// reported at.
#[derive(Clone, Copy)]
struct Sig<'a> {
    types: &'a [TypeRef],
    span: &'a Range<usize>,
}

/// Type one body's variables: a parameter or carrier as its signature
/// says, a receive binder as its channel's payload, every other as
/// declared. `None` when one does not type.
#[allow(clippy::too_many_arguments)]
fn locals(
    table: IdVec<LocalId, rast::Local>,
    who: &str,
    sig: Sig<'_>,
    values: &Values,
    chans: &IdVec<ChanId, Option<Channel>>,
    names: TyNames<'_>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<IdVec<LocalId, Local>> {
    let mut out = IdVec::new();
    let mut ok = true;
    for (id, l) in table.into_iter_enumerated() {
        let ty = match (&l.ty, l.kind) {
            (Some(t), _) => lower(t, values, names).map_err(Some),
            (None, LocalKind::Param | LocalKind::Carrier) => {
                lower(&sig.types[id.index()], values, names).map_err(Some)
            }
            // A channel that did not type was reported with it.
            (None, LocalKind::Binder { chan }) => {
                chans[chan].as_ref().map(|c| c.payload.clone()).ok_or(None)
            }
            (None, _) => unreachable!("rast types every declared variable"),
        };
        match ty {
            Ok(ty) => {
                out.push(Local {
                    name: l.name,
                    ty,
                    kind: l.kind,
                    span: l.span,
                });
            }
            Err(m) => {
                if let Some(m) = m {
                    let span = if l.span.is_empty() { sig.span } else { &l.span };
                    errors.push(Diagnostic::at(
                        format!("{who}, {} '{}': {m}", role(l.kind), l.name),
                        span.clone(),
                        file.to_owned(),
                    ));
                }
                ok = false;
            }
        }
    }
    ok.then_some(out)
}

/// What a diagnostic calls a variable of `kind`.
fn role(kind: LocalKind) -> &'static str {
    match kind {
        LocalKind::Param => "parameter",
        LocalKind::Carrier => "carrier",
        LocalKind::Binder { .. } => "receive binder",
        LocalKind::Decl | LocalKind::EventDecl => "variable",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PrimitiveType;
    use crate::rast::{ChanId, Idx, ProgId, StructId};
    use crate::tast::tree::{built, built_with};
    use crate::tast::ProgramView;

    const FIS: &str = "struct Slot { seq: uint16; }
        const N: int = 4;
        MemoryRegion mr(0x1000);
        MemoryRegion ring(0x1000);
        ProtectionDomain a(1);
        ProtectionDomain b(2);
        ProtectionDomain c(3);
        Chan ab = a --> b via ring<Slot>;
        Chan bc = b <-> c;";

    const A: &str = r#"import "io.pnk" as io;
        struct Desc { flags: uint8; }
        Mapping m(mr, "rw");
        d: Desc;
        n: int;
        buf: byte[N];
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
        proc Helper(k: uint8) { t: Address; Skip; }
        evt e.|p: Slot|: { q: int; io.g(); }"#;

    fn program() -> Program {
        let (tast, _) = built_with(
            FIS,
            &[("a", A)],
            "io.pnk",
            "export fun 1 f(1 x) { return x; }\nexport fun 1 g() { return 0; }\n",
        )
        .expect("builds");
        tast.programs[ProgId::new(0)].clone()
    }

    #[test]
    fn declarations_are_typed_by_id() {
        let p = program();
        assert_eq!(
            p.globals[GlobalId::new(0)].ty,
            Ty::Struct(StructRef::Local(LocalStructId::new(0)))
        );
        assert_eq!(
            p.globals[GlobalId::new(1)].ty,
            Ty::Prim(PrimitiveType::Int64)
        );
        let Ty::Array { len, .. } = &p.globals[GlobalId::new(2)].ty else {
            panic!("an array");
        };
        assert_eq!(
            (len.len, len.written),
            (4, Some(crate::rast::ConstId::new(0)))
        );
        let helper = &p.processes[ProcId::new(2)];
        assert_eq!(
            helper.locals[LocalId::new(0)].ty,
            Ty::Prim(PrimitiveType::UInt8)
        );
        assert_eq!(helper.locals[LocalId::new(1)].ty, Ty::Addr(None));
        let e = &p.events[EventId::new(0)];
        assert_eq!(
            e.locals[LocalId::new(0)].ty,
            Ty::Struct(StructRef::System(StructId::new(0)))
        );
        assert_eq!(e.locals[LocalId::new(1)].ty, Ty::Prim(PrimitiveType::Int64));
        assert_eq!(p.mappings.len(), 1);
        assert_eq!(p.entries.len(), 2);
    }

    #[test]
    fn a_receive_binder_takes_its_channels_payload() {
        let (tast, _) = built(
            FIS,
            &[(
                "b",
                "@bind(microkit.init) proc Init() { Skip; }
                 @bind(microkit.notified) proc Notified() { ab?s -> bc?x -> Skip; }",
            )],
        )
        .expect("builds");
        let notified = &tast.programs[ProgId::new(0)].processes[ProcId::new(1)];
        assert_eq!(
            notified.locals[LocalId::new(0)].ty,
            Ty::Struct(StructRef::System(StructId::new(0)))
        );
        assert_eq!(
            notified.locals[LocalId::new(1)].ty,
            Ty::Prim(PrimitiveType::UInt8)
        );
    }

    #[test]
    fn a_program_maps_its_own_mappings_then_its_buffers() {
        let (tast, _) = built(
            FIS,
            &[(
                "b",
                "Mapping m(mr, \"rw\");\nx: Address;\nevt e: x = m.paddr;",
            )],
        )
        .expect("builds");
        let program = &tast.programs[ProgId::new(0)];
        let view = ProgramView {
            tast: &tast,
            program,
        };
        // `m`, its `.paddr` read; then `ab`'s buffer at b's end. `bc` has
        // none.
        let mappings: Vec<&rast::Mapping> = view.mappings().collect();
        assert_eq!(mappings.len(), 2);
        assert!(mappings[0].paddr_read);
        let ab = tast.chans[ChanId::new(0)]
            .buffer
            .as_ref()
            .expect("buffered");
        assert_eq!(mappings[1].vaddr, ab.mapping(Endpoint::Receiver).vaddr);
        assert_eq!(mappings[1].name, "ring");
        assert!(!mappings[1].paddr_read);
    }

    #[test]
    fn each_program_sees_its_end_of_every_channel() {
        let (tast, _) = built(FIS, &[("b", "proc Init() { Skip; }")]).expect("builds");
        let chans: Vec<Option<Endpoint>> = tast.programs[ProgId::new(0)]
            .chans
            .iter()
            .map(|end| end.map(|end| end.endpoint))
            .collect();
        assert_eq!(
            chans,
            vec![Some(Endpoint::Receiver), Some(Endpoint::Sender)]
        );
        let (tast, _) = built(FIS, &[("c", "proc Init() { Skip; }")]).expect("builds");
        let chans: Vec<Option<Endpoint>> = tast.programs[ProgId::new(0)]
            .chans
            .iter()
            .map(|end| end.map(|end| end.endpoint))
            .collect();
        assert_eq!(chans, vec![None, Some(Endpoint::Receiver)]);
    }

    #[test]
    fn a_separate_driver_cannot_name_a_local_struct() {
        let (tast, _) = built_with(
            "struct Packet { id: uint32; }\nProtectionDomain a(1);",
            &[(
                "a",
                "import \"drv.h\" as drv;\nstruct Rbd { flags: uint16; }",
            )],
            "drv.h",
            "#include <stdint.h>\n\
             struct Rbd { uint16_t flags; };\n\
             struct Packet { uint32_t id; };\n\
             void take(struct Rbd r);\n\
             void send(struct Packet p);\n",
        )
        .expect("builds");
        let phi = &tast.programs[ProgId::new(0)].imports[ImportId::new(0)].phi;
        let err = phi[0].sig.as_ref().expect_err("a local struct");
        assert!(err.contains("local struct 'Rbd'"), "{err}");
        // A data-layer struct is the driver's to name.
        assert!(phi[1].sig.is_ok());
    }

    #[test]
    fn phi_holds_each_imported_functions_signature() {
        let p = program();
        let phi = &p.imports[ImportId::new(0)].phi;
        assert_eq!(phi.len(), 2);
        let f = phi[0].sig.as_ref().expect("lowers");
        assert_eq!(f.params, vec![Ty::Prim(PrimitiveType::UInt64)]);
        assert_eq!(f.ret, Some(Ty::Prim(PrimitiveType::UInt64)));
        assert!(phi[1].sig.as_ref().expect("lowers").params.is_empty());
        assert_ne!(phi[0].name, phi[1].name);
    }

    #[test]
    fn an_unlowerable_declared_type_is_reported_at_the_declaration() {
        let e = built(
            "const NOPE: bool = true;\nProtectionDomain a(10);",
            &[(
                "a",
                "buf: byte[NOPE];\nproc Init() { Skip; }\nevt e.|p: byte[NOPE]|: x: int;",
            )],
        )
        .expect_err("rejected");
        let messages: Vec<&str> = e.0.iter().map(Diagnostic::message).collect();
        assert!(
            messages.contains(&"variable 'buf': array length 'NOPE' is a bool, not an integer"),
            "{messages:?}"
        );
        assert!(
            messages
                .contains(&"event 'e', carrier 'p': array length 'NOPE' is a bool, not an integer"),
            "{messages:?}"
        );
        assert!(e.0.iter().all(|d| d.filename() == Some("a.fi")));
    }
}
