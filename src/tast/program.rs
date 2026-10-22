//! One `.fi` program, typed. Its data ([`Program`], in the
//! [`TyEnv`](super::TyEnv)): its local structs laid out, its locals
//! typed. Its code ([`Body`], in [`Bodies`](super::Bodies)): its imports
//! with their signatures (Φ), each event's and process's signature beside
//! its variables and term, typed, and its entry points.
//!
//! A parameter or carrier takes its signature's type, a receive binder
//! its channel's payload type, every other variable its declared type.
//! Terms are typed by `expr.rs` and `body.rs`.

use std::mem::take;
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::error::Diagnostic;
use crate::foreign::ForeignLang;
use crate::rast::{
    self, BodyVarId, BodyVarKind, ChanId, Env, EventId, IdVec, Idx, ImportId, LocalStructId,
    LocalVarId, ModuleId, PdId, ProcId, StructId, StructRef, TypeRef,
};

use super::body::{BodyVar, Proc, Stmt};
use super::system::{Channel, Layouts, Struct};
use super::ty::{fn_sig, lower, FnSig, Ty, TyNames, Values};

/// A `.fi` program's data, typed: what its PD holds beside its code, the
/// [`Body`].
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    /// Program-local structs, laid out.
    pub structs: IdVec<LocalStructId, Struct>,
    /// Local variables, typed: the PD's state.
    pub locals: IdVec<LocalVarId, LocalVar>,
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
    /// Φ: one entry per function of the file, in its order: its
    /// signature, or why fic cannot express it.
    pub phi: Vec<Result<FnSig, String>>,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A local variable: the program's, its PD's state.
#[derive(Debug, Clone, Serialize)]
pub struct LocalVar {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: Ty,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A program's code, typed: its imports with Φ, its events and processes,
/// each its signature beside its body, and its entry points.
#[derive(Debug, Clone, Serialize)]
pub struct Body {
    /// Imports, in source order, each with Φ.
    pub imports: IdVec<ImportId, Import>,
    /// Each event, in source order.
    pub events: IdVec<EventId, EventBody>,
    /// Each process, in source order.
    pub processes: IdVec<ProcId, ProcBody>,
    /// Platform entry points, each bound to its process.
    pub entries: Vec<rast::Entry>,
}

/// An event: its signature as written, its variables and statements.
#[derive(Debug, Clone, Serialize)]
pub struct EventBody {
    /// Its signature.
    pub sig: rast::EventDecl,
    /// Every variable: the carriers, in order, then the declarations in source order.
    pub body_vars: IdVec<BodyVarId, BodyVar>,
    /// The statements.
    pub body: Vec<Stmt>,
}

/// A process: its signature as written, its variables and term.
#[derive(Debug, Clone, Serialize)]
pub struct ProcBody {
    /// Its signature.
    pub sig: rast::ProcessDecl,
    /// Every variable: the parameters, in order, then `x: T;` declarations and
    /// receive binders in source order.
    pub body_vars: IdVec<BodyVarId, BodyVar>,
    /// The process term.
    pub body: Proc,
}

/// One program's variables, typed before any term: each event's and each
/// process's.
pub(super) struct VarTables {
    pub events: IdVec<EventId, IdVec<BodyVarId, BodyVar>>,
    pub processes: IdVec<ProcId, IdVec<BodyVarId, BodyVar>>,
}

/// Type one program's data: its local structs and locals. `None` when one
/// does not type.
pub(super) fn build(
    env: &Env,
    pd: PdId,
    p: &rast::Program,
    values: &Values,
    system: &IdVec<StructId, Option<Struct>>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Program> {
    let names = TyNames {
        env,
        program: Some(p),
    };
    let file = env.pds[pd].fi.display().to_string();
    let file = file.as_str();
    let structs = Layouts::local(env, p, system).finish(&p.structs, values, file, errors);
    let locals = locals(p, file, values, names, errors);
    let structs: Option<IdVec<LocalStructId, Struct>> = structs
        .iter()
        .map(Option::clone)
        .collect::<Option<Vec<_>>>()
        .map(IdVec::from_iter);
    Some(Program {
        structs: structs?,
        locals: locals?,
    })
}

/// Type one program's variables, taking them out of its bodies. `None`
/// when one does not type.
pub(super) fn variables(
    env: &Env,
    pd: PdId,
    p: &rast::Program,
    rast: &mut rast::Body,
    values: &Values,
    chans: &IdVec<ChanId, Channel>,
    errors: &mut Vec<Diagnostic>,
) -> Option<VarTables> {
    let names = TyNames {
        env,
        program: Some(p),
    };
    let file = env.pds[pd].fi.display().to_string();
    let mut typed = |who: String, sig: Sig<'_>, table| {
        vars(table, &who, sig, values, chans, names, &file, errors)
    };
    let events: Vec<Option<IdVec<BodyVarId, BodyVar>>> = rast
        .events
        .iter_mut()
        .map(|e| {
            let table = take(&mut e.body_vars);
            let sig = Sig {
                types: &e.sig.carriers,
                span: &e.sig.span,
            };
            typed(format!("event '{}'", e.sig.name), sig, table)
        })
        .collect();
    let processes: Vec<Option<IdVec<BodyVarId, BodyVar>>> = rast
        .processes
        .iter_mut()
        .map(|q| {
            let table = take(&mut q.body_vars);
            let sig = Sig {
                types: &q.sig.params,
                span: &q.sig.span,
            };
            typed(format!("process '{}'", q.sig.name), sig, table)
        })
        .collect();
    Some(VarTables {
        events: events.into_iter().collect::<Option<_>>()?,
        processes: processes.into_iter().collect::<Option<_>>()?,
    })
}

/// The imports of `body` with Φ: each read file's signatures, lowered in
/// its program `p`'s struct scope.
pub(super) fn imports(env: &Env, p: &rast::Program, body: &rast::Body) -> IdVec<ImportId, Import> {
    let struct_ref = |name: &str| {
        let local = p.structs.iter_enumerated().find(|(_, s)| s.name == name);
        let system = env.structs.iter_enumerated().find(|(_, s)| s.name == name);
        match (local, system) {
            (Some((id, _)), _) => Some(StructRef::Local(id)),
            (None, Some((id, _))) => Some(StructRef::System(id)),
            (None, None) => None,
        }
    };
    body.imports
        .iter()
        .map(|i| Import {
            alias: i.alias.clone(),
            lang: i.lang,
            header: i.header,
            path: i.path.clone(),
            module: i.module,
            phi: env.modules[i.module]
                .ffi
                .iter()
                .map(|f| {
                    fn_sig(f, i.lang, &struct_ref).and_then(|sig| separately_compiled(i, p, sig))
                })
                .collect(),
            span: i.span.clone(),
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

/// Type the program's locals; `None` when one does not type.
fn locals(
    p: &rast::Program,
    file: &str,
    values: &Values,
    names: TyNames<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<IdVec<LocalVarId, LocalVar>> {
    let mut out = IdVec::new();
    let mut ok = true;
    for g in p.locals.iter() {
        match lower(&g.ty, values, names) {
            Ok(ty) => {
                out.push(LocalVar {
                    name: g.name.clone(),
                    ty,
                    span: g.span.clone(),
                });
            }
            Err(m) => {
                errors.push(Diagnostic::at(
                    format!("variable '{}': {m}", g.name),
                    g.span.clone(),
                    file,
                ));
                ok = false;
            }
        }
    }
    ok.then_some(out)
}

/// A body's signature: its parameters' or carriers' types, the body's
/// first vars, and the span a variable with no span of its own is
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
fn vars(
    table: IdVec<BodyVarId, rast::BodyVar>,
    who: &str,
    sig: Sig<'_>,
    values: &Values,
    chans: &IdVec<ChanId, Channel>,
    names: TyNames<'_>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<IdVec<BodyVarId, BodyVar>> {
    let mut out = IdVec::new();
    let mut ok = true;
    for (id, l) in table.into_iter_enumerated() {
        let ty = match (&l.ty, l.kind) {
            (Some(t), _) => lower(t, values, names),
            (None, BodyVarKind::Param | BodyVarKind::Carrier) => {
                lower(&sig.types[id.index()], values, names)
            }
            (None, BodyVarKind::Binder { chan }) => Ok(chans[chan].payload.clone()),
            (None, _) => unreachable!("rast types every declared variable"),
        };
        match ty {
            Ok(ty) => {
                out.push(BodyVar {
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
                    file,
                ));
                ok = false;
            }
        }
    }
    ok.then_some(out)
}

/// What a diagnostic calls a variable of `kind`.
fn role(kind: BodyVarKind) -> &'static str {
    match kind {
        BodyVarKind::Param => "parameter",
        BodyVarKind::Carrier => "carrier",
        BodyVarKind::Binder { .. } => "receive binder",
        BodyVarKind::Decl | BodyVarKind::EventDecl => "variable",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PrimitiveType;
    use crate::rast::{ChanId, Endpoint, Idx, MappingId, PdId, StructId};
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

    fn program() -> Tast {
        built_with(
            FIS,
            &[("a", A)],
            "io.pnk",
            "export fun 1 f(1 x) { return x; }\nexport fun 1 g() { return 0; }\n",
        )
        .expect("builds")
        .0
    }

    #[test]
    fn declarations_are_typed_by_id() {
        let tast = program();
        let p = &tast.tenv.programs[PdId::new(0)];
        let bodies = &tast.bodies[PdId::new(0)];
        assert_eq!(
            p.locals[LocalVarId::new(0)].ty,
            Ty::Struct(StructRef::Local(LocalStructId::new(0)))
        );
        assert_eq!(
            p.locals[LocalVarId::new(1)].ty,
            Ty::Prim(PrimitiveType::Int64)
        );
        let Ty::Array { len, .. } = &p.locals[LocalVarId::new(2)].ty else {
            panic!("an array");
        };
        assert_eq!(
            (len.len, len.written),
            (4, Some(crate::rast::ConstId::new(0)))
        );
        let helper = &bodies.processes[ProcId::new(2)];
        assert_eq!(
            helper.body_vars[BodyVarId::new(0)].ty,
            Ty::Prim(PrimitiveType::UInt8)
        );
        assert_eq!(helper.body_vars[BodyVarId::new(1)].ty, Ty::Addr(None));
        let e = &bodies.events[EventId::new(0)];
        assert_eq!(
            e.body_vars[BodyVarId::new(0)].ty,
            Ty::Struct(StructRef::System(StructId::new(0)))
        );
        assert_eq!(
            e.body_vars[BodyVarId::new(1)].ty,
            Ty::Prim(PrimitiveType::Int64)
        );
        assert_eq!(bodies.entries.len(), 2);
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
        let notified = &tast.bodies[PdId::new(1)].processes[ProcId::new(1)];
        assert_eq!(
            notified.body_vars[BodyVarId::new(0)].ty,
            Ty::Struct(StructRef::System(StructId::new(0)))
        );
        assert_eq!(
            notified.body_vars[BodyVarId::new(1)].ty,
            Ty::Prim(PrimitiveType::UInt8)
        );
    }

    #[test]
    fn a_program_maps_its_buffers_then_its_own_mappings() {
        let (tast, _) = built(
            FIS,
            &[(
                "b",
                "Mapping m(mr, \"rw\");\nx: Address;\nevt e: x = m.paddr;",
            )],
        )
        .expect("builds");
        let view = ProgramView::new(&tast, PdId::new(1));
        // `ab`'s buffer at b's end (`bc` has none); then `m`, its `.paddr`
        // read.
        let mappings: Vec<(MappingId, &rast::Mapping)> = view.mappings().collect();
        assert_eq!(mappings.len(), 2);
        let ab = tast.tenv.chans[ChanId::new(0)]
            .buffer
            .as_ref()
            .expect("buffered");
        assert_eq!(mappings[0].0, ab.mapping(Endpoint::Receiver));
        assert_eq!(mappings[0].1.name, "ring");
        assert_eq!(mappings[1].1.name, "m");
        assert!(!mappings[0].1.paddr_read);
        assert!(mappings[1].1.paddr_read);
    }

    #[test]
    fn each_program_sees_its_end_of_every_channel() {
        let ends = |pd: &str| -> Vec<Option<Endpoint>> {
            let (tast, _) = built(FIS, &[(pd, "proc Init() { Skip; }")]).expect("builds");
            let (at, _) = tast
                .tenv
                .pds
                .iter_enumerated()
                .find(|(_, d)| d.name == pd)
                .expect("a PD");
            tast.tenv
                .chans
                .iter()
                .map(|ch| ch.end(at).map(|(endpoint, _)| endpoint))
                .collect()
        };
        assert_eq!(
            ends("b"),
            vec![Some(Endpoint::Receiver), Some(Endpoint::Sender)]
        );
        assert_eq!(ends("c"), vec![None, Some(Endpoint::Receiver)]);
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
        let phi = &tast.bodies[PdId::new(0)].imports[ImportId::new(0)].phi;
        let err = phi[0].as_ref().expect_err("a local struct");
        assert!(err.contains("local struct 'Rbd'"), "{err}");
        // A data-layer struct is the driver's to name.
        assert!(phi[1].is_ok());
    }

    #[test]
    fn phi_holds_each_imported_functions_signature() {
        let tast = program();
        let phi = &tast.bodies[PdId::new(0)].imports[ImportId::new(0)].phi;
        assert_eq!(phi.len(), 2);
        let f = phi[0].as_ref().expect("lowers");
        assert_eq!(f.params, vec![Ty::Prim(PrimitiveType::UInt64)]);
        assert_eq!(f.ret, Some(Ty::Prim(PrimitiveType::UInt64)));
        assert!(phi[1].as_ref().expect("lowers").params.is_empty());
    }

    #[test]
    fn an_unlowerable_declared_type_is_reported_at_the_declaration() {
        let rejected = |fi: &str| {
            built(
                "const NOPE: bool = true;\nProtectionDomain a(10);",
                &[("a", fi)],
            )
            .expect_err("rejected")
        };
        let e = rejected("buf: byte[NOPE];\nproc Init() { Skip; }");
        assert_eq!(
            e.0[0].message(),
            "variable 'buf': array length 'NOPE' is a bool, not an integer"
        );
        assert_eq!(e.0[0].filename(), Some("a.fi"));
        let e = rejected("proc Init() { Skip; }\nevt e.|p: byte[NOPE]|: x: int;");
        assert_eq!(
            e.0[0].message(),
            "event 'e', carrier 'p': array length 'NOPE' is a bool, not an integer"
        );
        assert_eq!(e.0[0].filename(), Some("a.fi"));
    }
}
