//! One `.fi` program, typed: its imports with their signatures (Φ), its
//! local structs laid out, its globals, events and processes with every
//! variable typed, and its protection domain's end of each channel.
//!
//! A receive binder takes its channel's payload type; every other
//! variable its declared type. Bodies are typed by `expr.rs` and
//! `body.rs`.

use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::error::Diagnostic;
use crate::foreign::{ForeignLang, ForeignModules};
use crate::rast::Buffer;
use crate::rast::{
    self, ChanId, EventId, GlobalId, IdVec, ImportId, LocalId, LocalKind, LocalStructId, MappingId,
    ModuleId, PdId, ProcId, Rast, StructId, StructRef,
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
    /// Memory mappings, in source order.
    /// Its mappings: the written ones, then each buffered channel's region
    /// at its end.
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
    /// The mapping of the channel's buffer here; `None` without a buffer.
    pub buffer: Option<MappingId>,
}

/// Which endpoint of a channel a protection domain holds (Microkit's
/// word). On a bidirectional channel both endpoints send and receive; the
/// endpoint records which was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Endpoint {
    /// The channel's sending end.
    Sender,
    /// The channel's receiving end.
    Receiver,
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

/// Type one program's declarations. `None` when one does not type; the
/// bodies are left empty for the body typing.
pub(super) fn build(
    rast: &Rast,
    p: &rast::Program,
    foreign: &ForeignModules,
    values: &Values,
    system: &IdVec<StructId, Option<Struct>>,
    chans: &IdVec<ChanId, Option<Channel>>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Program> {
    let names = TyNames {
        rast,
        program: Some(p),
    };
    let file = p.file.as_str();
    let structs = Layouts::local(rast, p, system).finish(&p.structs, values, file, errors);

    let imports = imports(rast, p, foreign);

    let mut ok = true;
    let mut globals = IdVec::new();
    for g in p.globals.iter() {
        match lower(&g.ty, values, names) {
            Ok(ty) => {
                globals.push(Global {
                    name: g.name.clone(),
                    ty,
                    span: g.span.clone(),
                });
            }
            Err(m) => {
                errors.push(Diagnostic::at(
                    format!("variable '{}': {m}", g.name),
                    g.span.clone(),
                    file.to_owned(),
                ));
                ok = false;
            }
        }
    }

    let mut events = IdVec::new();
    for e in p.events.iter() {
        let who = format!("event '{}'", e.name);
        match locals(&e.locals, &who, &e.span, values, chans, names, file, errors) {
            Some(locals) => {
                events.push(EventDecl {
                    name: e.name.clone(),
                    carriers: e.carriers.clone(),
                    locals,
                    body: Vec::new(),
                    span: e.span.clone(),
                });
            }
            None => ok = false,
        }
    }

    let mut processes = IdVec::new();
    for q in p.processes.iter() {
        let who = format!("process '{}'", q.name);
        match locals(&q.locals, &who, &q.span, values, chans, names, file, errors) {
            Some(locals) => {
                processes.push(ProcessDecl {
                    name: q.name.clone(),
                    params: q.params.clone(),
                    locals,
                    body: Proc::Skip,
                    span: q.span.clone(),
                });
            }
            None => ok = false,
        }
    }

    let (mappings, chans) = mappings_and_ends(rast, p);

    let structs: Option<IdVec<LocalStructId, Struct>> = structs
        .iter()
        .map(Option::clone)
        .collect::<Option<Vec<_>>>()
        .map(IdVec::from_iter);
    let structs = structs?;
    ok.then_some(Program {
        pd: p.pd,
        file: p.file.clone(),
        imports,
        structs,
        mappings,
        globals,
        events,
        processes,
        entries: p.entries.clone(),
        chans,
        irq_id: rast.irq_ids[p.pd],
    })
}

/// The imports with Φ: each read file's signatures, lowered in this
/// program's struct scope.
fn imports(rast: &Rast, p: &rast::Program, foreign: &ForeignModules) -> IdVec<ImportId, Import> {
    let struct_ref = |name: &str| {
        let local = p.structs.iter_enumerated().find(|(_, s)| s.name == name);
        let system = rast.structs.iter_enumerated().find(|(_, s)| s.name == name);
        match (local, system) {
            (Some((id, _)), _) => Some(StructRef::Local(id)),
            (None, Some((id, _))) => Some(StructRef::System(id)),
            (None, None) => None,
        }
    };
    p.imports
        .iter()
        .map(|i| {
            let phi = foreign
                .get(&rast.modules[i.module])
                .map(|m| {
                    m.ffi
                        .iter()
                        .map(|f| Imported {
                            name: f.name.clone(),
                            sig: fn_sig(f, i.lang, &struct_ref)
                                .and_then(|sig| separately_compiled(i, p, sig)),
                        })
                        .collect()
                })
                .unwrap_or_default();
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

/// A separately compiled driver (a `.h` import) is built apart from the
/// unit that defines the program's local structs: its signature may name
/// data-layer structs only.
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

/// The program's mappings, the written ones then one per buffered channel
/// end, and its end of each channel.
fn mappings_and_ends(
    rast: &Rast,
    p: &rast::Program,
) -> (
    IdVec<MappingId, rast::Mapping>,
    IdVec<ChanId, Option<ChanEnd>>,
) {
    let mut mappings = p.mappings.clone();
    let ends = rast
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
            let buffer = c.buffer.as_ref().map(|b| {
                let region = &rast.mrs[b.region];
                mappings.push(rast::Mapping {
                    name: region.name.clone(),
                    region: b.region,
                    vaddr: end.vaddr.expect("a buffer is mapped at each end"),
                    perms: Buffer::PERMS,
                    cached: true,
                    label: region.security_label,
                    paddr_read: false,
                    span: c.span.clone(),
                })
            });
            Some(ChanEnd {
                endpoint,
                id: end.id,
                buffer,
            })
        })
        .collect();
    (mappings, ends)
}

/// Type one body's variables: a receive binder as its channel's payload,
/// every other as declared. `None` when one does not type; a variable
/// with no span of its own (a parameter) is reported at `decl`, its body.
#[allow(clippy::too_many_arguments)]
fn locals(
    table: &IdVec<LocalId, rast::Local>,
    who: &str,
    decl: &Range<usize>,
    values: &Values,
    chans: &IdVec<ChanId, Option<Channel>>,
    names: TyNames<'_>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<IdVec<LocalId, Local>> {
    let mut out = IdVec::new();
    let mut ok = true;
    for l in table.iter() {
        let ty = match (&l.ty, l.kind) {
            (Some(t), _) => lower(t, values, names).map_err(Some),
            // A channel that did not type was reported with it.
            (None, LocalKind::Binder { chan }) => {
                chans[chan].as_ref().map(|c| c.payload.clone()).ok_or(None)
            }
            (None, _) => unreachable!("rast types every variable but a receive binder"),
        };
        match ty {
            Ok(ty) => {
                out.push(Local {
                    name: l.name.clone(),
                    ty,
                    kind: l.kind,
                    span: l.span.clone(),
                });
            }
            Err(m) => {
                if let Some(m) = m {
                    let span = if l.span.is_empty() { decl } else { &l.span };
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
        // The written mapping, then `ab`'s buffer at this end.
        assert_eq!(p.mappings.len(), 2);
        let ab = p.chans[ChanId::new(0)].expect("a sends on ab");
        assert_eq!(ab.buffer, Some(MappingId::new(1)));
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
    fn a_buffered_end_maps_its_region() {
        let (tast, _) = built(
            FIS,
            &[(
                "b",
                "Mapping m(mr, \"rw\");\nx: Address;\nevt e: x = m.paddr;",
            )],
        )
        .expect("builds");
        let p = &tast.programs[ProgId::new(0)];
        // The written mapping first, its `.paddr` read; then `ab`'s buffer.
        assert!(p.mappings[MappingId::new(0)].paddr_read);
        let ab = p.chans[ChanId::new(0)].expect("b receives on ab");
        let buffer = &p.mappings[ab.buffer.expect("ab has a buffer")];
        assert_eq!(buffer.name, "ring");
        assert_eq!(buffer.perms, Buffer::PERMS);
        assert_ne!(buffer.vaddr, 0);
        assert!(!buffer.paddr_read);
        // `bc` has none.
        let bc = p.chans[ChanId::new(1)].expect("b sends on bc");
        assert_eq!(bc.buffer, None);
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
