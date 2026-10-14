//! One `.fi` program, typed. What typing settles about its declarations
//! is the `tcx`'s ([`ProgramTypes`]): its local structs laid out, its
//! globals' types, Φ per import. [`Program`] holds its events and
//! processes with every variable typed.
//!
//! A parameter or carrier takes its signature's type, a receive binder
//! its channel's payload type, every other variable its declared type.
//! Bodies are typed by `expr.rs` and `body.rs`.

use std::mem::take;
use std::ops::Range;

use serde::Serialize;

use crate::error::Diagnostic;
use crate::rast::{
    self, ChanId, Decls, EventId, GlobalId, IdVec, Idx, ImportId, LocalId, LocalKind,
    LocalStructId, ProcId, StructId, StructRef, TypeRef,
};

use super::body::{Local, Proc, Stmt};
use super::system::{Layout, Layouts};
use super::tcx::Tcx;
use super::ty::{fn_sig, lower, FnSig, Ty, TyNames, Values};

/// What typing settles about one program's declarations, by their ids.
#[derive(Debug, Clone, Serialize)]
pub struct ProgramTypes {
    /// Each local struct's layout.
    pub structs: IdVec<LocalStructId, Layout>,
    /// Each global's type.
    pub globals: IdVec<GlobalId, Ty>,
    /// Φ: for each import, one entry per function of its file, in the
    /// file's order: the signature, or why fic cannot express it.
    pub phi: IdVec<ImportId, Vec<Result<FnSig, String>>>,
}

/// A `.fi` program's events and processes, typed.
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    /// Events, in source order.
    pub events: IdVec<EventId, EventDecl>,
    /// Processes, in source order.
    pub processes: IdVec<ProcId, ProcessDecl>,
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

/// Type one program's declarations; `None` when one does not type.
pub(super) fn types(
    decls: &Decls,
    p: &rast::Program,
    system: &IdVec<StructId, Layout>,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> Option<ProgramTypes> {
    let names = TyNames {
        decls,
        program: Some(p),
    };
    let structs = Layouts::local(decls, p, system).finish(&p.structs, values, &p.file, errors);
    let globals = globals(p, values, names, errors);
    let structs: Option<IdVec<LocalStructId, Layout>> = structs
        .into_iter_enumerated()
        .map(|(_, s)| s)
        .collect::<Option<Vec<_>>>()
        .map(IdVec::from_iter);
    Some(ProgramTypes {
        structs: structs?,
        globals: globals?,
        phi: phi(decls, p),
    })
}

/// Type one program's events and processes, taking each body's variables
/// out of `bodies`. `None` when one does not type; the bodies are left
/// empty for the body typing.
pub(super) fn build(
    tcx: &Tcx,
    p: &rast::Program,
    rast: &mut rast::ProgramBodies,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> Option<Program> {
    let decls = &tcx.decls;
    let chans = &tcx.payloads;
    let names = TyNames {
        decls,
        program: Some(p),
    };
    let file = p.file.as_str();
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
    ok.then_some(Program { events, processes })
}

/// Φ: each import's file's signatures, lowered in this program's struct
/// scope.
fn phi(decls: &Decls, p: &rast::Program) -> IdVec<ImportId, Vec<Result<FnSig, String>>> {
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
            decls.modules[i.module]
                .ffi
                .iter()
                .map(|f| {
                    fn_sig(f, i.lang, &struct_ref).and_then(|sig| separately_compiled(i, p, sig))
                })
                .collect()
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

/// Type the program's globals; `None` when one does not type.
fn globals(
    p: &rast::Program,
    values: &Values,
    names: TyNames<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<IdVec<GlobalId, Ty>> {
    let mut out = IdVec::new();
    let mut ok = true;
    for g in p.globals.iter() {
        match lower(&g.ty, values, names) {
            Ok(ty) => {
                out.push(ty);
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
    chans: &IdVec<ChanId, Ty>,
    names: TyNames<'_>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<IdVec<LocalId, Local>> {
    let mut out = IdVec::new();
    let mut ok = true;
    for (id, l) in table.into_iter_enumerated() {
        let ty = match (&l.ty, l.kind) {
            (Some(t), _) => lower(t, values, names),
            (None, LocalKind::Param | LocalKind::Carrier) => {
                lower(&sig.types[id.index()], values, names)
            }
            (None, LocalKind::Binder { chan }) => Ok(chans[chan].clone()),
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
                let span = if l.span.is_empty() { sig.span } else { &l.span };
                errors.push(Diagnostic::at(
                    format!("{who}, {} '{}': {m}", role(l.kind), l.name),
                    span.clone(),
                    file.to_owned(),
                ));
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
    use crate::rast::{ChanId, Endpoint, Idx, ProgId, StructId};
    use crate::tast::tree::{built, built_with};
    use crate::tast::{ProgramView, Tast};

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

    /// Program `a` typed, against `io.pnk`.
    fn typed() -> (Tcx, Tast) {
        let (tcx, tast, _) = built_with(
            FIS,
            &[("a", A)],
            "io.pnk",
            "export fun 1 f(1 x) { return x; }\nexport fun 1 g() { return 0; }\n",
        )
        .expect("builds");
        (tcx, tast)
    }

    #[test]
    fn declarations_are_typed_by_id() {
        let (tcx, tast) = typed();
        let globals = &tcx.programs[ProgId::new(0)].globals;
        assert_eq!(
            globals[GlobalId::new(0)],
            Ty::Struct(StructRef::Local(LocalStructId::new(0)))
        );
        assert_eq!(globals[GlobalId::new(1)], Ty::Prim(PrimitiveType::Int64));
        let Ty::Array { len, .. } = &globals[GlobalId::new(2)] else {
            panic!("an array");
        };
        assert_eq!(
            (len.len, len.written),
            (4, Some(crate::rast::ConstId::new(0)))
        );
        let p = &tast.programs[ProgId::new(0)];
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
    }

    #[test]
    fn a_receive_binder_takes_its_channels_payload() {
        let (_, tast, _) = built(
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
        let (tcx, tast, _) = built(
            FIS,
            &[(
                "b",
                "Mapping m(mr, \"rw\");\nx: Address;\nevt e: x = m.paddr;",
            )],
        )
        .expect("builds");
        let view = ProgramView {
            tcx: &tcx,
            id: ProgId::new(0),
            program: &tast.programs[ProgId::new(0)],
        };
        // `m`, its `.paddr` read; then `ab`'s buffer at b's end. `bc` has
        // none.
        let mappings: Vec<&rast::Mapping> = view.mappings().collect();
        assert_eq!(mappings.len(), 2);
        assert!(mappings[0].paddr_read);
        let ab = tcx.decls.chans[ChanId::new(0)]
            .buffer
            .as_ref()
            .expect("buffered");
        assert_eq!(mappings[1].vaddr, ab.mapping(Endpoint::Receiver).vaddr);
        assert_eq!(mappings[1].name, "ring");
        assert!(!mappings[1].paddr_read);
    }

    #[test]
    fn each_program_sees_its_end_of_every_channel() {
        let ends = |pd: &str| {
            let (tcx, tast, _) = built(FIS, &[(pd, "proc Init() { Skip; }")]).expect("builds");
            let view = ProgramView {
                tcx: &tcx,
                id: ProgId::new(0),
                program: &tast.programs[ProgId::new(0)],
            };
            view.ends()
                .map(|(chan, endpoint, _)| (chan.index(), endpoint))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ends("b"),
            vec![(0, Endpoint::Receiver), (1, Endpoint::Sender)]
        );
        assert_eq!(ends("c"), vec![(1, Endpoint::Receiver)]);
    }

    #[test]
    fn a_separate_driver_cannot_name_a_local_struct() {
        let (tcx, _, _) = built_with(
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
        let phi = &tcx.programs[ProgId::new(0)].phi[ImportId::new(0)];
        let err = phi[0].as_ref().expect_err("a local struct");
        assert!(err.contains("local struct 'Rbd'"), "{err}");
        // A data-layer struct is the driver's to name.
        assert!(phi[1].is_ok());
    }

    #[test]
    fn phi_holds_each_imported_functions_signature() {
        let (tcx, _) = typed();
        let phi = &tcx.programs[ProgId::new(0)].phi[ImportId::new(0)];
        assert_eq!(phi.len(), 2);
        let f = phi[0].as_ref().expect("lowers");
        assert_eq!(f.params, vec![Ty::Prim(PrimitiveType::UInt64)]);
        assert_eq!(f.ret, Some(Ty::Prim(PrimitiveType::UInt64)));
        assert!(phi[1].as_ref().expect("lowers").params.is_empty());
    }

    #[test]
    fn an_unlowerable_declared_type_is_reported_at_the_declaration() {
        let messages = |fi: &str| {
            let e = built(
                "const NOPE: bool = true;\nProtectionDomain a(10);",
                &[("a", fi)],
            )
            .expect_err("rejected");
            assert!(e.0.iter().all(|d| d.filename() == Some("a.fi")));
            e.0.iter()
                .map(|d| d.message().to_owned())
                .collect::<Vec<_>>()
        };
        // A global is the `tcx`'s; a carrier, the body's.
        let globals = messages("buf: byte[NOPE];");
        assert!(
            globals.contains(
                &"variable 'buf': array length 'NOPE' is a bool, not an integer".to_owned()
            ),
            "{globals:?}"
        );
        let carriers = messages("proc Init() { Skip; }\nevt e.|p: byte[NOPE]|: x: int;");
        assert!(
            carriers.contains(
                &"event 'e', carrier 'p': array length 'NOPE' is a bool, not an integer".to_owned()
            ),
            "{carriers:?}"
        );
    }
}
