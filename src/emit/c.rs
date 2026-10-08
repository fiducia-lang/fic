//! The interim C backend: each protection domain's `fir::Orchestration`
//! printed as one freestanding C translation unit driving Microkit's event
//! loop — a threaded state machine over the Ccfg's locations. Never trusted:
//! the mainline target is the LLVM backend, and this one is the readable
//! reference and the differential-testing oracle.
//!
//! ## Translation scheme
//!
//! | Ccfg | C |
//! |---|---|
//! | the `init` graph | `init()`: runs it to its exit, then on into the `notified` head |
//! | the `notified` graph | `fic_run(at)`: `for (;;) switch (at)`, one `case` per location |
//! | an edge `(ℓ, g, e, ℓ')`, `e` non-blocking | `if (g) { action; at = ℓ'; continue; }` |
//! | a blocking edge (`c?x`, `irq?N`) | ℓ is a *resume point*: `fic_run` parks (`fic_loc = ℓ; return;`), `notified(ch)` dispatches on `ch` and resumes at ℓ' |
//! | an exit | `at = head; continue;` — MK-Restart, a fresh invocation of `notified` |
//! | `c!e` | `microkit_notify(c)` inline (an async send never blocks) |
//! | `irq!N` | `microkit_irq_ack(irq_ch)` inline |
//! | `evt` | call to the generated `fic_evt_<name>()` |
//! | `hang` (`Div`) | `fic_hang()` — diagnostic print, then spin (Ω) |
//! | no edge enabled | `fic_hang()` (Wf3 exhaustiveness rules it out) |
//!
//! Run to completion: non-blocking edges are tried in edge order (an
//! unguarded one ends the chain), and only then does the machine park. A
//! guard is evaluated when its edge is tried, so one on a silent edge into a
//! resume point runs at park time. `default` is printed flattened,
//! `!((g₁ && true) || …)`, so a guard calling driver code may run more than
//! once per step.
//!
//! Types come from the typing context: globals from Γ, receive binders from
//! Σ(c), event carriers from the event signature; process-body declarations,
//! which the Ccfg does not carry, from their surface type.
//!
//! ## Design restrictions (interim)
//!
//! - The `init` graph must not receive (Lean's `initRecvFree`). The
//!   `notified` graph is receive-headed (`pass::welltyped::check_recv_headed`),
//!   which keeps `fic_run` from spinning at the head.
//! - Unbuffered `Chan` carries no payload at runtime (Microkit notify is a
//!   bare signal); receive binders are bound to `0`, matching the XTA
//!   backend so differential testing over `Σ_c` stays aligned. Payload
//!   transport arrives with buffered channels.
//! - Imported C files are textually `#include`d into the generated unit, so
//!   driver signatures are checked against the real definitions. `fic_` and
//!   `fic_evt_` are reserved for generated code.
//! - Emitted C stays in the `CompCert` subset (assignments, `switch`, loops,
//!   calls, fixed-size types) to keep the verified-backend door open.
//!
//! ## Trace hook
//!
//! `-DFIC_TRACE` enables a ring log of `(kind, channel, value)` events — the
//! shared alphabet for execution-vs-UPPAAL differential testing.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};

use crate::ast::{
    BinaryOp, CExpr, CommKind, ConstDecl, Event, EvtDecl, Expr, ExprKind, Import, IrqKind, Lit,
    PdProgram, PrimitiveType, Process, Program, ProtectionDomainDecl, Statement, StructDecl,
    System, Type, UnaryOp, VarDecl,
};
use crate::eval::fold::ConstValue;
use crate::fir::{flatten_pd, Ccfg, Edge, LocationId, Orchestration, HANG};
use crate::foreign::pnk::calls::collect_calls;
use crate::foreign::ForeignLang;
use crate::pass::const_eval::{data_layer, ConstEnv};
use crate::symtab::{ProgramScope, Scope, SymbolTable};
use crate::ty::context::TypingContext;
use crate::ty::Ty;

/// One generated output file.
#[derive(Debug)]
pub struct CFile {
    /// File name relative to the generated-sources directory
    /// (e.g. `datadiode_types.h`, `eth_outer.c`).
    pub name: String,
    /// Full file content.
    pub content: String,
}

/// Generate the C sources for a validated Fiducia project: one `.c`
/// translation unit per protection domain, plus the system types header
/// (`<project>_types.h`, named after the `.fis` file's stem) when the
/// system declares a data layer and `<pd>_types.h` for each PD whose
/// program declares local structs.
///
/// Kernel entry points are selected by `@bind` (see
/// [`crate::platform::microkit`]): the process bound to `microkit.init`
/// becomes `init()`, and the one bound to `microkit.notified` becomes the
/// `notified()` event loop. The process *name* is not special.
///
/// # Errors
///
/// A PD that does not bind both entry points, an `init` process that
/// receives, a receive binder bound at two types, a Rust or Pancake import,
/// or a variable whose type does not lower.
pub fn generate(
    table: &SymbolTable<'_>,
    env: &ConstEnv,
    types: &TypingContext<'_>,
) -> Result<Vec<CFile>> {
    let mut files = Vec::new();
    let system = table.system().ast();

    let data_header = data_header(system, env).map(|f| {
        let name = f.name.clone();
        files.push(f);
        name
    });

    for pd in &system.protection_domains {
        let program = table.program(&pd.name);
        if let Some(p) = program {
            if !p.structs.is_empty() {
                let name = format!("{}_types.h", pd.name);
                if Some(&name) == data_header.as_ref() {
                    bail!(
                        "protection domain `{}` declares local structs, but its \
                         types header `{name}` would collide with the system \
                         data-layer header — rename the PD or the `.fis` file",
                        pd.name
                    );
                }
                files.push(CFile {
                    name,
                    content: pd_types_header(&pd.name, p.ast(), env, data_header.as_deref()),
                });
            }
        }
        let content = match program {
            Some(p) => {
                let scope = table
                    .scope(&pd.name)
                    .ok_or_else(|| anyhow!("{}: no scope for its program", pd.name))?;
                pd_unit(pd, p, scope, system, data_header.as_deref(), env, types)?
            }
            None => stub_unit(&pd.name, data_header.as_deref()),
        };
        files.push(CFile {
            name: format!("{}.c", pd.name),
            content,
        });
    }

    Ok(files)
}

/// Write `<gen_dir>/<project>_types.h` before the passes run, when a
/// program imports C and the `.fis` declares a data layer: a C import may
/// include it and name its constants in ACSL. The constants are folded from
/// the AST. Returns the directories to read C imports against.
///
/// # Errors
///
/// `gen_dir` cannot be created or the header cannot be written.
pub fn write_data_header(
    gen_dir: &Path,
    system: &System,
    programs: &[PdProgram],
) -> Result<Vec<PathBuf>> {
    let imports_c = programs
        .iter()
        .flat_map(|pd| &pd.program.imports)
        .any(|import| import.lang() == ForeignLang::C);
    let Some(header) = imports_c
        .then(|| data_header(system, &data_layer(system)))
        .flatten()
    else {
        return Ok(Vec::new());
    };
    fs::create_dir_all(gen_dir)
        .with_context(|| format!("failed to create {}", gen_dir.display()))?;
    let path = gen_dir.join(&header.name);
    fs::write(&path, &header.content)
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(vec![gen_dir.to_path_buf()])
}

/// The system data-layer header (`<project>_types.h`), if the `.fis`
/// declares a data layer.
fn data_header(system: &System, env: &ConstEnv) -> Option<CFile> {
    if system.structs.is_empty() && system.consts.is_empty() {
        return None;
    }
    let stem = system_header_stem(system);
    Some(CFile {
        name: format!("{stem}_types.h"),
        content: types_header(system, env, &stem),
    })
}

/// Stem of the system types header: the `.fis` file's stem (project
/// `datadiode.fis` → `datadiode_types.h`), so the shared header carries the
/// project's name and a PD's local header can only collide when the PD is
/// named after the project itself — rejected in [`generate`]. Falls back to
/// `fic` when the system carries no filename (unit-test fixtures).
fn system_header_stem(system: &System) -> String {
    Path::new(&system.filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("fic")
        .to_string()
}

/// `#include` guard for a generated types header. Filename stems may contain
/// characters that are invalid in a macro name (e.g. `-`); map them to `_`.
fn header_guard(stem: &str) -> String {
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("FIC_{stem}_TYPES_H")
}

// ============================================================================
// <project>_types.h — the data layer
// ============================================================================

/// Render the shared data-layer header: struct declarations and folded
/// constants from the `.fis`, used by generated units and importable by
/// hand-written driver code. Named after the `.fis` stem (see
/// [`system_header_stem`]).
fn types_header(system: &System, env: &ConstEnv, stem: &str) -> String {
    let guard = header_guard(stem);
    let mut out = String::new();
    out.push_str("/* Generated by fic — the system data layer. Do not edit. */\n");
    let _ = writeln!(out, "#ifndef {guard}\n#define {guard}\n");
    out.push_str("#include <stdbool.h>\n#include <stdint.h>\n\n");

    for s in &system.structs {
        render_struct(&mut out, s, env.struct_sizes.get(&s.name));
    }

    // Frama-C expands macros inside ACSL too, so a contract naming a
    // constant would reach fic as its value. Under Frama-C each constant is
    // a named C object instead, which the contract keeps by name.
    let consts: Vec<(&ConstDecl, String)> = system
        .consts
        .iter()
        .filter_map(|c| match env.const_values.get(&c.name)? {
            ConstValue::Int(v) => Some((c, v.to_string())),
            ConstValue::Bool(b) => Some((c, b.to_string())),
        })
        .collect();
    if !consts.is_empty() {
        out.push_str("#ifdef __FRAMAC__\n");
        for (c, v) in &consts {
            let _ = writeln!(out, "static const {} = {v};", c_decl(&c.ty, &c.name));
        }
        out.push_str("#else\n");
        for (c, v) in &consts {
            let _ = writeln!(out, "#define {} {v}", c.name);
        }
        out.push_str("#endif\n");
    }

    let _ = writeln!(out, "\n#endif /* {guard} */");
    out
}

/// Render one struct declaration plus its layout `_Static_assert`.
fn render_struct(out: &mut String, s: &StructDecl, size: Option<&u64>) {
    let _ = writeln!(out, "struct {} {{", s.name);
    for f in &s.fields {
        let _ = writeln!(out, "    {};", c_decl(&f.ty, &f.name));
    }
    out.push_str("};\n");
    // The compiler computed the packed size; if the C ABI pads differently
    // the layouts diverge silently, so fail the C build instead.
    if let Some(size) = size {
        let _ = writeln!(
            out,
            "_Static_assert(sizeof(struct {}) == {size}, \"fic: struct {} layout\");\n",
            s.name, s.name
        );
    }
}

/// Render one PD's program-local types header: structs declared at the top
/// level of the PD's `.fi`, included by the PD's generated unit and
/// importable by that PD's hand-written driver code. Includes the system
/// types header (`data_header`) when the system declares a data layer, since
/// local struct fields may reference system structs.
fn pd_types_header(
    pd_name: &str,
    program: &Program,
    env: &ConstEnv,
    data_header: Option<&str>,
) -> String {
    let guard = header_guard(pd_name);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "/* Generated by fic — types local to `{pd_name}`. Do not edit. */"
    );
    let _ = writeln!(out, "#ifndef {guard}\n#define {guard}\n");
    out.push_str("#include <stdbool.h>\n#include <stdint.h>\n");
    if let Some(h) = data_header {
        let _ = writeln!(out, "#include \"{h}\"");
    }
    out.push('\n');

    let sizes = env.local_struct_sizes.get(pd_name);
    for s in &program.structs {
        render_struct(&mut out, s, sizes.and_then(|m| m.get(&s.name)));
    }

    let _ = writeln!(out, "#endif /* {guard} */");
    out
}

// ============================================================================
// Per-PD translation unit
// ============================================================================

/// Minimal unit for a PD declared in the `.fis` without a `.fi` program.
fn stub_unit(pd_name: &str, data_header: Option<&str>) -> String {
    let types = match data_header {
        Some(h) => format!("#include \"{h}\"\n"),
        None => String::new(),
    };
    format!(
        "/* Generated by fic — protection domain `{pd_name}` has no .fi program. */\n\
         #include <microkit.h>\n{types}\n\
         void init(void) {{\n    microkit_dbg_puts(\"{pd_name}: init (no program)\\n\");\n}}\n\n\
         void notified(microkit_channel ch) {{\n    (void)ch;\n}}\n"
    )
}

/// Which entry-point graph a location belongs to; the tag keeps the two
/// graphs' numbering (both head `0`, exit `1`) apart in one enum.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Graph {
    Init,
    Notified,
}

/// The enum member of a location.
fn member(graph: Graph, l: LocationId) -> String {
    match graph {
        Graph::Init => format!("FIC_LOC_INIT_{}", l.0),
        Graph::Notified => format!("FIC_LOC_{}", l.0),
    }
}

/// Both graphs, in enum order.
fn graphs(orchestration: &Orchestration) -> [(Graph, &Ccfg); 2] {
    [
        (Graph::Init, &orchestration.init),
        (Graph::Notified, &orchestration.notified),
    ]
}

/// Does this event block the run-to-completion step? A receive or IRQ
/// await parks the machine; everything else renders inline.
fn event_blocks(event: &Event) -> bool {
    matches!(
        event,
        Event::CMEvent {
            kind: CommKind::Recv { .. },
            ..
        } | Event::IEVENT {
            kind: IrqKind::Await,
            ..
        }
    )
}

fn blocks(edge: &Edge) -> bool {
    edge.evt.as_ref().is_some_and(event_blocks)
}

fn out_edges(ccfg: &Ccfg, l: LocationId) -> impl Iterator<Item = &Edge> {
    ccfg.edges.iter().filter(move |e| e.src == l)
}

/// The receive binders of a graph as `(channel, var)`, in edge order.
fn binders(ccfg: &Ccfg) -> Vec<(&str, &str)> {
    ccfg.edges
        .iter()
        .filter_map(|e| match &e.evt {
            Some(Event::CMEvent {
                channel,
                kind: CommKind::Recv { var },
                ..
            }) => Some((channel.as_str(), var.as_str())),
            _ => None,
        })
        .collect()
}

fn pd_unit<'s>(
    pd: &ProtectionDomainDecl,
    program: &ProgramScope<'s>,
    scope: Scope<'_, 's>,
    system: &'s System,
    data_header: Option<&str>,
    env: &ConstEnv,
    types: &TypingContext<'_>,
) -> Result<String> {
    let p = program.ast();
    let orchestration = flatten_pd(&pd.name, p)?;
    if orchestration.init.edges.iter().any(blocks) {
        bail!(
            "{}: the `microkit.init` process must not contain channel receives \
             or IRQ awaits (Microkit init runs before any event delivery)",
            pd.name
        );
    }

    let mut out = String::new();
    let _ = writeln!(
        out,
        "/* Generated by fic from {}.fi — do not edit. */",
        pd.name
    );
    out.push_str("#include <microkit.h>\n#include <stdbool.h>\n#include <stdint.h>\n");
    if let Some(h) = data_header {
        let _ = writeln!(out, "#include \"{h}\"");
    }
    if !p.structs.is_empty() {
        let _ = writeln!(out, "#include \"{}_types.h\"", pd.name);
    }
    out.push('\n');

    out.push_str(&loader_symbols(pd, p, system));
    out.push_str(&machine_state(&pd.name, p, &orchestration, env, types)?);
    out.push_str(&runtime(&pd.name));
    out.push_str(&prototypes(&pd.name, &p.events, types)?);

    if !p.imports.is_empty() {
        out.push_str("/* ── Imported driver ── */\n");
        for import in &p.imports {
            match import {
                Import::CHeader { path, .. } => {
                    // Separate-driver form: include the header (declarations
                    // only); the sibling .c is compiled and linked alongside.
                    // Quote form: resolved against -I (the project directory).
                    let _ = writeln!(out, "#include \"{}\"", path.display());
                }
                Import::CFile { path, .. } => {
                    // Inlined form: textually include the driver source into
                    // this translation unit. Angle form: resolved against -I
                    // (the project directory), never against the
                    // generated-sources directory — an import may share the
                    // PD's name.
                    let _ = writeln!(out, "#include <{}>", path.display());
                }
                Import::RustFile { path, .. } => {
                    bail!(
                        "{}: Rust import \"{}\" is not supported by the C backend",
                        pd.name,
                        path.display()
                    );
                }
                // Compiled separately by CakeML and linked into the PD's ELF
                // (compile.rs); declared by `pancake_section` below.
                Import::PancakeFile { .. } => {}
            }
        }
        out.push('\n');
    }

    let pancake: Vec<&str> = p
        .imports
        .iter()
        .filter(|i| matches!(i, Import::PancakeFile { .. }))
        .map(Import::alias)
        .collect();
    if !pancake.is_empty() {
        out.push_str(&pancake_section(&pd.name, program, &pancake, scope, types)?);
    }

    if !p.events.is_empty() {
        out.push_str("/* ── Computation events ── */\n");
        for ev in &p.events {
            out.push_str(&evt_fn(&pd.name, ev, types)?);
            out.push('\n');
        }
    }

    out.push_str(&run_fn(&orchestration, types));

    out.push_str("/* ── Microkit entry points ── */\n");
    out.push_str(&init_entry(&pd.name, &orchestration, !pancake.is_empty()));
    out.push('\n');
    out.push_str(&notified_entry(&orchestration.notified, types));

    Ok(out)
}

/// Loader-patched globals: channel ids, the IRQ channel id, and mapping
/// address/size symbols. Non-`static` so the Microkit loader can patch
/// them; `<m>_paddr` is left to driver code to declare on demand
/// (`prune_missing_setvars` keeps only symbols present in the ELF).
fn loader_symbols(pd: &ProtectionDomainDecl, program: &Program, system: &System) -> String {
    let mut out = String::from("/* ── Loader-patched symbols ── */\n");
    for ch in &system.channels {
        if ch.sender == pd.name || ch.receiver == pd.name {
            let _ = writeln!(out, "uint64_t {}; /* channel id */", ch.name);
            // The buffer region is implicitly mapped into both endpoints;
            // its symbols are named after the region.
            if let Some(buffer) = &ch.buffer {
                let _ = writeln!(
                    out,
                    "uintptr_t {0}_vaddr; /* buffer of `{1}` */\nuint64_t {0}_size;",
                    buffer.region, ch.name
                );
            }
        }
    }
    if pd.irq.is_some() {
        out.push_str("uint64_t irq_ch; /* IRQ channel id */\n");
    }
    for m in &program.mappings {
        let _ = writeln!(
            out,
            "uintptr_t {0}_vaddr; /* mapping `{0}` */\nuint64_t {0}_size;",
            m.name
        );
    }
    out.push('\n');
    out
}

/// The location enum, the resume point, and all static state: globals (Γ),
/// hoisted process-body declarations, and receive binders (Σ(c)).
fn machine_state(
    pd: &str,
    p: &Program,
    orchestration: &Orchestration,
    env: &ConstEnv,
    types: &TypingContext<'_>,
) -> Result<String> {
    let mut out = String::from("/* ── Machine state ── */\nenum fic_loc_t {\n");
    for (graph, ccfg) in graphs(orchestration) {
        for (l, name) in &ccfg.names {
            let _ = writeln!(out, "    {}, /* {name} */", member(graph, *l));
        }
    }
    out.push_str("};\nstatic enum fic_loc_t fic_loc; /* the resume point */\n");

    // Variables: globals in declaration order, then process-body
    // declarations (hoisted — they survive across activations), then
    // receive binders.
    let mut seen: HashSet<&str> = HashSet::new();
    for v in &p.vars {
        if seen.insert(&v.var_name) {
            let ty = types
                .var_ty(pd, &v.var_name)
                .ok_or_else(|| anyhow!("{pd}: variable `{}` has no type", v.var_name))?;
            let _ = writeln!(out, "static {};", c_decl_ty(ty, &v.var_name));
        }
    }
    for decl in &p.processes {
        for v in collect_decls(&decl.body) {
            if seen.insert(&v.var_name) {
                let ty = Ty::from_surface(&v.type_name, &env.const_values)
                    .map_err(|e| anyhow!("{pd}: variable `{}`: {e}", v.var_name))?;
                let _ = writeln!(out, "static {};", c_decl_ty(&ty, &v.var_name));
            }
        }
    }
    let mut bound: HashMap<&str, (&str, &Ty)> = HashMap::new();
    for (chan, var) in binders(&orchestration.notified) {
        let ty = types
            .chan_ty(chan)
            .ok_or_else(|| anyhow!("{pd}: channel `{chan}` has no type"))?;
        match bound.get(var) {
            Some((on, prev)) if *prev != ty => bail!(
                "{pd}: receive binder `{var}` is bound on `{on}` as `{}` but on `{chan}` as `{}`",
                c_ty(prev),
                c_ty(ty)
            ),
            Some(_) => {}
            None => {
                bound.insert(var, (chan, ty));
                if seen.insert(var) {
                    let _ = writeln!(
                        out,
                        "static {}; /* receive binder on {chan} */",
                        c_decl_ty(ty, var)
                    );
                }
            }
        }
    }
    out.push('\n');
    Ok(out)
}

/// The tiny generated runtime: trace ring, unexpected-event drop counter,
/// and the divergence sink.
fn runtime(pd_name: &str) -> String {
    format!(
        r#"/* ── fic runtime ── */
#define FIC_EV_RECV 0
#define FIC_EV_SEND 1
#define FIC_EV_IRQ_AWAIT 2
#define FIC_EV_IRQ_ACK 3
#ifdef FIC_TRACE
#ifndef FIC_TRACE_CAP
#define FIC_TRACE_CAP 256
#endif
struct fic_trace_entry {{ uint8_t kind; uint8_t chan; uint64_t val; }};
struct fic_trace_entry fic_trace_buf[FIC_TRACE_CAP];
unsigned fic_trace_len;
static void fic_trace(uint8_t kind, uint64_t chan, uint64_t val) {{
    struct fic_trace_entry *e = &fic_trace_buf[fic_trace_len % FIC_TRACE_CAP];
    e->kind = kind;
    e->chan = (uint8_t)chan;
    e->val = val;
    fic_trace_len++;
}}
#else
static void fic_trace(uint8_t kind, uint64_t chan, uint64_t val) {{
    (void)kind;
    (void)chan;
    (void)val;
}}
#endif

static unsigned fic_dropped;
static void fic_drop(microkit_channel ch) {{
    (void)ch;
    fic_dropped++;
    microkit_dbg_puts("{pd_name}: dropped unexpected event\n");
}}

/* Divergence (Omega): report once, then make no further progress. */
static void fic_hang(void) {{
    microkit_dbg_puts("{pd_name}: divergence (hang)\n");
    for (;;) {{}}
}}

"#
    )
}

/// Forward declarations for the generated functions, so definition order
/// never matters.
fn prototypes(pd: &str, events: &[EvtDecl], types: &TypingContext<'_>) -> Result<String> {
    let mut out = String::from("/* ── Forward declarations ── */\n");
    for ev in events {
        let _ = writeln!(
            out,
            "static void fic_evt_{}({});",
            ev.name,
            params(pd, ev, types)?
        );
    }
    out.push_str("static void fic_run(enum fic_loc_t at);\n\n");
    Ok(out)
}

/// Render a computation event as a C function. Carriers become
/// parameters; the body's assignments and calls translate directly.
fn evt_fn(pd: &str, ev: &EvtDecl, types: &TypingContext<'_>) -> Result<String> {
    let mut body = String::new();
    for stmt in &ev.body {
        let line = match stmt {
            Statement::Decl(d) => {
                // Aggregates (structs, arrays) zero-init with `{0}`; scalars `0`.
                let init = if matches!(d.type_name, Type::Primitive(_)) {
                    "0"
                } else {
                    "{0}"
                };
                format!("{} = {init};", c_decl(&d.type_name, &d.var_name))
            }
            Statement::Assign(a) => format!("{} = {};", a.var_name, c_expr(&a.rhs)),
            Statement::Call(c) => format!("{};", c_call(c)),
        };
        body.push_str(&line);
        body.push('\n');
    }
    if body.is_empty() {
        body.push_str("/* no statements */\n");
    }
    Ok(format!(
        "static void fic_evt_{}({}) {{\n{}}}\n",
        ev.name,
        params(pd, ev, types)?,
        indent(&body, 1)
    ))
}

/// Render an event's carrier list as a C parameter list: names from the
/// declaration, types from the event's signature.
fn params(pd: &str, ev: &EvtDecl, types: &TypingContext<'_>) -> Result<String> {
    if ev.carriers.is_empty() {
        return Ok("void".to_string());
    }
    let sig = types
        .event_sig(pd, &ev.name)
        .ok_or_else(|| anyhow!("{pd}: event `{}` has no signature", ev.name))?;
    Ok(sig
        .iter()
        .zip(&ev.carriers)
        .map(|(ty, (_, name))| c_decl_ty(ty, name))
        .collect::<Vec<_>>()
        .join(", "))
}

/// Collect all `Process::Decl` nodes (hoisted to static state).
fn collect_decls(p: &Process) -> Vec<&VarDecl> {
    let mut out = Vec::new();
    collect_decls_inner(p, &mut out);
    out
}

fn collect_decls_inner<'a>(p: &'a Process, out: &mut Vec<&'a VarDecl>) {
    match p {
        Process::Decl(v) => out.push(v),
        Process::Prefix(_, rest) | Process::Guard(_, rest) => collect_decls_inner(rest, out),
        Process::Seq(parts) => {
            for q in parts {
                collect_decls_inner(q, out);
            }
        }
        Process::Choice { branches, default } => {
            for b in branches {
                collect_decls_inner(b, out);
            }
            if let Some(d) = default {
                collect_decls_inner(d, out);
            }
        }
        Process::Skip | Process::Div | Process::ProcessRef { .. } => {}
    }
}

// ============================================================================
// The machine
// ============================================================================

/// `fic_run`: one `case` per location of both graphs; runs from `at` until
/// the machine parks at a resume point, hangs, or — never — falls out.
fn run_fn(orchestration: &Orchestration, types: &TypingContext<'_>) -> String {
    let head = member(Graph::Notified, orchestration.notified.init);
    let mut out = String::from(
        "/* ── The machine: run from `at` until it parks at a resume point ── */\n\
         static void fic_run(enum fic_loc_t at) {\n    for (;;) {\n        switch (at) {\n",
    );
    for (graph, ccfg) in graphs(orchestration) {
        for l in ccfg.names.keys() {
            out.push_str(&run_case(graph, ccfg, *l, &head, types));
        }
    }
    out.push_str("        }\n    }\n}\n\n");
    out
}

/// The `case` of one location: its non-blocking out-edges in edge order,
/// then park (a blocking out-edge exists), hang (no edge enabled), or —
/// for an exit — back to the head (MK-Restart).
fn run_case(
    graph: Graph,
    ccfg: &Ccfg,
    l: LocationId,
    head: &str,
    types: &TypingContext<'_>,
) -> String {
    let mut out = format!(
        "        case {}: /* {} */\n",
        member(graph, l),
        ccfg.names[&l]
    );
    if ccfg.exits.contains(&l) {
        let _ = writeln!(out, "            at = {head}; continue;");
        return out;
    }

    let mut body = String::new();
    let mut reachable = true;
    let mut has_blocking = false;
    let mut ran = false;
    for edge in out_edges(ccfg, l) {
        if blocks(edge) {
            has_blocking = true;
            continue;
        }
        if !reachable {
            continue;
        }
        ran = true;
        let step = match &edge.evt {
            Some(Event::CPEvent { name, .. }) if name == HANG => {
                "fic_hang();\nreturn;\n".to_string()
            }
            evt => format!(
                "{}at = {}; continue;\n",
                evt.as_ref().map(|e| action(e, types)).unwrap_or_default(),
                member(graph, edge.target)
            ),
        };
        if let Some(g) = &edge.guard {
            let _ = write!(body, "if ({}) {{\n{}}}\n", c_expr(g), indent(&step, 1));
        } else {
            body.push_str(&step);
            reachable = false;
        }
    }
    if reachable {
        if has_blocking {
            if ran {
                body.push_str("/* mixed location: park after the computation */\n");
            }
            let _ = writeln!(body, "fic_loc = {}; return;", member(graph, l));
        } else {
            body.push_str("fic_hang(); /* no edge enabled */\nreturn;\n");
        }
    }
    out.push_str(&indent(&body, 3));
    out
}

/// The inline C for a non-blocking event.
fn action(event: &Event, types: &TypingContext<'_>) -> String {
    match event {
        Event::CMEvent {
            channel,
            kind: CommKind::Send { expr },
            ..
        } => {
            // A scalar channel traces the sent value; a struct payload
            // is not copied into the ring and cannot be traced as a scalar.
            let val = if is_scalar(types.chan_ty(channel)) {
                format!("(uint64_t)({})", c_expr(expr))
            } else {
                "0".to_string()
            };
            format!(
                "fic_trace(FIC_EV_SEND, {channel}, {val});\n\
                 microkit_notify((microkit_channel){channel});\n"
            )
        }
        Event::IEVENT {
            irq,
            kind: IrqKind::Ack,
        } => format!(
            "fic_trace(FIC_EV_IRQ_ACK, irq_ch, {irq});\n\
             microkit_irq_ack((microkit_channel)irq_ch);\n"
        ),
        Event::CPEvent { name, carriers, .. } => {
            format!("fic_evt_{name}({});\n", carriers.join(", "))
        }
        Event::CMEvent {
            kind: CommKind::Recv { .. },
            ..
        }
        | Event::IEVENT {
            kind: IrqKind::Await,
            ..
        } => unreachable!("a blocking event is dispatched, not run"),
    }
}

/// Σ(c) is a scalar (a bare notification, or a scalar payload).
fn is_scalar(ty: Option<&Ty>) -> bool {
    matches!(ty, Some(Ty::Prim(_) | Ty::AddrIn(_)))
}

/// Pancake memory per PD, in bytes: the `@base` heap, then the Pancake stack
/// (au-ts/sddf's sizes).
const PANCAKE_HEAP_BYTES: usize = 10 * 1024;
const PANCAKE_STACK_BYTES: usize = 10 * 1024;

/// The most parameters `CakeML` lets an exported function take from C.
const PANCAKE_MAX_EXPORT_ARGS: usize = 4;

/// Microkit entry points the generated C defines: an export of the same name
/// would be a second global definition in the PD's ELF.
const MICROKIT_ENTRY_POINTS: [&str; 3] = ["init", "notified", "protected"];

/// The C side of a PD's Pancake imports: prototypes for the exports the
/// program calls (a `.pnk` has no header to include), and the runtime
/// contract `cml_main` expects — its memory, and `cml_exit`/`cml_err`.
fn pancake_section(
    pd: &str,
    program: &ProgramScope<'_>,
    aliases: &[&str],
    scope: Scope<'_, '_>,
    types: &TypingContext<'_>,
) -> Result<String> {
    // Over every export, called or not: cake compiles the whole file.
    for alias in aliases {
        let Some(module) = scope.foreign_scope(alias) else {
            continue;
        };
        for f in module.ffi.iter() {
            if f.params.len() > PANCAKE_MAX_EXPORT_ARGS {
                bail!(
                    "{pd}: Pancake export `{}` (imported as `{alias}`) takes {} arguments; \
                     C can call an exported Pancake function with at most \
                     {PANCAKE_MAX_EXPORT_ARGS} (a CakeML limit)",
                    f.name,
                    f.params.len()
                );
            }
            if MICROKIT_ENTRY_POINTS.contains(&f.name.as_str()) {
                bail!(
                    "{pd}: Pancake export `{}` (imported as `{alias}`) clashes with the \
                     Microkit entry point the generated C defines under that name — \
                     rename the export",
                    f.name
                );
            }
        }
    }

    let mut out =
        String::from("/* ── Pancake imports: compiled by CakeML, linked alongside ── */\n");
    let mut declared = HashSet::new();
    for site in collect_calls(program.ast()) {
        let call = site.call;
        if !aliases.contains(&call.alias.as_str()) || !declared.insert(call.fn_name.as_str()) {
            continue;
        }
        let f = types
            .foreign_ty(pd, &call.alias, &call.fn_name)
            .ok_or_else(|| {
                anyhow!(
                    "{pd}: no C signature for Pancake function `{}.{}`",
                    call.alias,
                    call.fn_name
                )
            })?;
        let ret = f.ret.as_ref().map_or_else(|| "void".to_string(), c_ty);
        let params = if f.params.is_empty() {
            "void".to_string()
        } else {
            f.params.iter().map(c_ty).collect::<Vec<_>>().join(", ")
        };
        let _ = writeln!(out, "{ret} {}({params});", call.fn_name);
    }

    let heap_words = PANCAKE_HEAP_BYTES / 8;
    let stack_words = PANCAKE_STACK_BYTES / 8;
    let _ = write!(
        out,
        "\n\
         /* CakeML runtime: init() hands cml_main() its heap (@base) and\n \
         * stack, and no export may be called before that. */\n\
         extern void *cml_heap;\n\
         extern void *cml_stack;\n\
         extern void *cml_stackend;\n\
         extern void cml_main(void);\n\
         #define FIC_PNK_HEAP_WORDS {heap_words}\n\
         #define FIC_PNK_STACK_WORDS {stack_words}\n\
         static uint64_t fic_pnk_mem[FIC_PNK_HEAP_WORDS + FIC_PNK_STACK_WORDS]\n    \
         __attribute__((aligned(16)));\n\
         \n\
         /* Called by CakeML-compiled code on exit or on a runtime error.\n \
         * Must not return: report, then fault. */\n\
         __attribute__((noreturn)) void cml_exit(int code) {{\n    \
         (void)code;\n    \
         microkit_dbg_puts(\"{pd}: Pancake exited\\n\");\n    \
         __builtin_trap();\n\
         }}\n\
         __attribute__((noreturn)) void cml_err(int code) {{\n    \
         (void)code;\n    \
         microkit_dbg_puts(\"{pd}: Pancake runtime error\\n\");\n    \
         __builtin_trap();\n\
         }}\n\n"
    );
    Ok(out)
}

/// Render `void init(void)`: run the `init` graph; its exit continues into
/// the `notified` head, where the machine parks for the first message. With
/// Pancake imports, `cml_main()` runs first — no export may precede it.
fn init_entry(pd: &str, orchestration: &Orchestration, pancake: bool) -> String {
    let setup = if pancake {
        "    cml_heap = fic_pnk_mem;\n\
         \x20   cml_stack = fic_pnk_mem + FIC_PNK_HEAP_WORDS;\n\
         \x20   cml_stackend = fic_pnk_mem + FIC_PNK_HEAP_WORDS + FIC_PNK_STACK_WORDS;\n\
         \x20   cml_main();\n"
    } else {
        ""
    };
    format!(
        "void init(void) {{\n    microkit_dbg_puts(\"{pd}: init\\n\");\n{setup}    fic_run({});\n}}\n",
        member(Graph::Init, orchestration.init.init)
    )
}

/// Render `void notified(microkit_channel ch)`: dispatch on the resume
/// point, try each blocking edge in order, fall through to the drop policy.
fn notified_entry(ccfg: &Ccfg, types: &TypingContext<'_>) -> String {
    let mut out = String::from("void notified(microkit_channel ch) {\n    switch (fic_loc) {\n");
    for (l, name) in &ccfg.names {
        let arms: Vec<&Edge> = out_edges(ccfg, *l).filter(|e| blocks(e)).collect();
        if arms.is_empty() {
            continue;
        }
        let _ = writeln!(
            out,
            "    case {}: /* {name} */",
            member(Graph::Notified, *l)
        );
        for edge in arms {
            let (test, bind) = match edge.evt.as_ref().expect("a blocking edge has an event") {
                Event::CMEvent {
                    channel,
                    kind: CommKind::Recv { var },
                    ..
                } => {
                    let bind = if is_scalar(types.chan_ty(channel)) {
                        format!(
                            "{var} = 0; /* unbuffered channel: no payload */\n\
                             fic_trace(FIC_EV_RECV, {channel}, {var});\n"
                        )
                    } else {
                        // The binder is a struct living in the shared region,
                        // not copied out of the ring. Trace the event only.
                        format!(
                            "/* payload transport pending: {var} aliases the shared {channel} payload */\n\
                             fic_trace(FIC_EV_RECV, {channel}, 0);\n"
                        )
                    };
                    (format!("ch == (microkit_channel){channel}"), bind)
                }
                Event::IEVENT { irq, .. } => (
                    "ch == (microkit_channel)irq_ch".to_string(),
                    format!("fic_trace(FIC_EV_IRQ_AWAIT, irq_ch, {irq});\n"),
                ),
                _ => unreachable!("blocks() selected a receive or an await"),
            };
            let test = match &edge.guard {
                Some(g) => format!("{test} && ({})", c_expr(g)),
                None => test,
            };
            let _ = writeln!(out, "        if ({test}) {{");
            out.push_str(&indent(&bind, 3));
            let _ = writeln!(
                out,
                "            fic_run({}); return;\n        }}",
                member(Graph::Notified, edge.target)
            );
        }
        out.push_str("        break;\n");
    }
    out.push_str("    default:\n        break;\n    }\n    fic_drop(ch);\n}\n");
    out
}

// ============================================================================
// Expression, statement, and type printers
// ============================================================================

/// The C spelling of a fic scalar.
fn c_prim(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::Int | PrimitiveType::Int64 => "int64_t",
        PrimitiveType::Int8 => "int8_t",
        PrimitiveType::Int16 => "int16_t",
        PrimitiveType::Int32 => "int32_t",
        PrimitiveType::UInt | PrimitiveType::UInt64 => "uint64_t",
        PrimitiveType::UInt8 | PrimitiveType::Byte => "uint8_t",
        PrimitiveType::UInt16 => "uint16_t",
        PrimitiveType::UInt32 => "uint32_t",
        PrimitiveType::Bool => "bool",
        PrimitiveType::Address => "uintptr_t",
    }
}

/// The C spelling of a semantic type.
fn c_ty(t: &Ty) -> String {
    match t {
        Ty::Prim(p) => c_prim(*p).to_string(),
        Ty::AddrIn(_) => "uintptr_t".to_string(),
        Ty::Struct(name) => format!("struct {name}"),
        Ty::Array { elem, len } => format!("{}[{len}]", c_ty(elem)),
    }
}

/// A C declarator `<type> <name>` for a semantic type, the array length on
/// the declarator.
fn c_decl_ty(t: &Ty, name: &str) -> String {
    match t {
        Ty::Array { elem, len } => format!("{}[{len}]", c_decl_ty(elem, name)),
        _ => format!("{} {name}", c_ty(t)),
    }
}

/// Map a surface type to its C spelling (headers and `sizeof`, where a
/// named array length keeps its `#define`d name).
fn c_type(t: &Type) -> String {
    match t {
        Type::Primitive(p) => c_prim(*p).to_string(),
        Type::Struct(name) => format!("struct {name}"),
        // Valid inside `sizeof(...)`; declarations use `c_decl` so the
        // dimension lands on the declarator.
        Type::Array { elem, size } => format!("{}[{size}]", c_type(elem)),
    }
}

/// Render a C declarator `<type> <name>` for a surface type, placing any
/// fixed-size array dimension after the name: `byte buf[N]` → `uint8_t buf[N]`.
fn c_decl(ty: &Type, name: &str) -> String {
    match ty {
        Type::Array { elem, size } => format!("{}[{size}]", c_decl(elem, name)),
        _ => format!("{} {name}", c_type(ty)),
    }
}

/// Render a call expression: the import alias is a Fiducia namespace,
/// the C symbol is the bare function name.
fn c_call(c: &CExpr) -> String {
    let args = c.args.iter().map(c_expr).collect::<Vec<_>>().join(", ");
    format!("{}({args})", c.fn_name)
}

/// Render a Fiducia expression as C. Operators map one-to-one; every
/// binary node is parenthesised (structure-faithful, like the XTA
/// printer) so C precedence can never disagree with the parse.
fn c_expr(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Lit(Lit::Bool(b)) => b.to_string(),
        ExprKind::Lit(Lit::Int(n)) => n.to_string(),
        ExprKind::Lit(Lit::Hex(n)) => format!("{n:#x}"),
        ExprKind::Var(name) => name.clone(),
        ExprKind::Call(c) => c_call(c),
        ExprKind::Sizeof(t) => format!("sizeof({})", c_type(t)),
        ExprKind::Unary { op, operand } => {
            let sym = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
                UnaryOp::BitNot => "~",
            };
            format!("{sym}({})", c_expr(operand))
        }
        ExprKind::Field { expr, field } => format!("({}).{field}", c_expr(expr)),
        ExprKind::Binary { op, lhs, rhs } => {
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
            format!("({}) {sym} ({})", c_expr(lhs), c_expr(rhs))
        }
    }
}

/// Indent every line of `code` by `level` four-space steps.
fn indent(code: &str, level: usize) -> String {
    let pad = "    ".repeat(level);
    let mut out = String::new();
    for line in code.lines() {
        if line.is_empty() {
            out.push('\n');
        } else {
            out.push_str(&pad);
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use crate::ast::{Fiducia, PdProgram};
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::parser::{parse_foreign, parse_program, parse_system};
    use crate::pass::const_eval::eval;
    use crate::pass::symtab::build;
    use crate::pass::tyctx::build as build_tyctx;

    /// A Fiducia project from inline sources.
    fn project(fis: &str, programs: &[(&str, &str)]) -> Fiducia {
        let system = parse_system(fis).expect("fis parses");
        let programs = programs
            .iter()
            .map(|(pd, src)| PdProgram {
                pd_name: (*pd).to_string(),
                program: parse_program(src).expect("fi parses"),
            })
            .collect();
        Fiducia { system, programs }
    }

    /// Symbol table, constants, typing context, then the C files.
    fn emit(fiducia: &Fiducia) -> Result<Vec<CFile>> {
        let table = build(fiducia, ForeignModules::none()).expect("symbol table");
        let env = eval(&table).expect("constant evaluation");
        let types = build_tyctx(&table, &env).expect("typing context");
        generate(&table, &env, &types)
    }

    /// As [`emit`], with `io.pnk` read as a Pancake module and every
    /// import resolved to its written path, as the driver would.
    fn emit_with_pancake(fiducia: &mut Fiducia, pnk: &str) -> Result<Vec<CFile>> {
        let written = PathBuf::from("io.pnk");
        let mut store = ForeignModules::new();
        store.insert(
            parse_foreign(pnk, &written, written.clone(), ForeignLang::Pancake, &[])
                .expect("the Pancake source reads"),
        );
        for pd in &mut fiducia.programs {
            for import in &mut pd.program.imports {
                import.set_resolved(import.path().to_path_buf());
            }
        }
        let table = build(fiducia, &store).expect("symbol table");
        let env = eval(&table).expect("constant evaluation");
        let types = build_tyctx(&table, &env).expect("typing context");
        generate(&table, &env, &types)
    }

    /// A PD calling a Pancake module in all three positions: a statement, an
    /// assigned value, and a guard.
    const PANCAKE_PD: &str = "x: int;\n\
         evt hello: io.say();\n\
         evt bump: x = io.inc(x);\n\
         import \"io.pnk\" as io;\n\
         @bind(microkit.init)\n\
         proc Init() { Skip; }\n\
         @bind(microkit.notified)\n\
         proc Notified() {\n\
             o2d?pkt -> Handle();\n\
             Notified();\n\
         }\n\
         proc Handle() {\n\
             hello -> bump -> Skip;\n\
             [io.more(x)] d2i!pkt -> Skip\n\
          default Skip;\n\
         }";

    fn unit<'a>(files: &'a [CFile], name: &str) -> &'a str {
        &files
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("missing generated file {name}"))
            .content
    }

    /// The text of one `case` in `fic_run`.
    fn run_case_of<'a>(c: &'a str, member: &str) -> &'a str {
        let run = c
            .split("static void fic_run(enum fic_loc_t at) {")
            .nth(1)
            .unwrap();
        let start = run
            .find(&format!("case {member}:"))
            .unwrap_or_else(|| panic!("no case for {member}"));
        let rest = &run[start..];
        let end = rest[5..].find("case ").map_or(rest.len(), |i| i + 5);
        &rest[..end]
    }

    /// The text of `notified()`.
    fn notified_of(c: &str) -> &str {
        c.split("void notified(microkit_channel ch) {")
            .nth(1)
            .unwrap()
    }

    const FORWARDER_FIS: &str = "ProtectionDomain a(10);\n\
                                 ProtectionDomain b(20);\n\
                                 ProtectionDomain dd(30);\n\
                                 Chan o2d = a <-> dd;\n\
                                 Chan d2i = dd <-> b;";

    #[test]
    fn forwarder_machine() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> d2i!pkt -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");

        // Every location of both graphs is an enum member, named.
        assert!(c.contains("FIC_LOC_INIT_0, /* Init */"));
        assert!(c.contains("FIC_LOC_0, /* Notified */"));
        assert!(c.contains("FIC_LOC_2, /* L2 */"));
        assert!(!c.contains("FIC_LOC_DONE"));
        // The head parks; the receive is dispatched and resumes after it.
        assert!(run_case_of(c, "FIC_LOC_0").contains("fic_loc = FIC_LOC_0; return;"));
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (ch == (microkit_channel)o2d)"));
        assert!(dispatch.contains("fic_run(FIC_LOC_2); return;"));
        // The send runs inline, then the exit.
        let l2 = run_case_of(c, "FIC_LOC_2");
        assert!(l2.contains("microkit_notify((microkit_channel)d2i);"));
        assert!(l2.contains("at = FIC_LOC_1; continue;"));
        // Σ(o2d) is a byte for a bare notification.
        assert!(c.contains("static uint8_t pkt; /* receive binder on o2d */"));
        // init runs its graph.
        assert!(c.contains("void init(void)"));
        assert!(c.contains("fic_run(FIC_LOC_INIT_0);"));
        // Channel ids are loader-patched globals.
        assert!(c.contains("uint64_t o2d; /* channel id */"));
        assert!(c.contains("uint64_t d2i; /* channel id */"));
    }

    #[test]
    fn exit_rearms_the_head() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> d2i!pkt -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(run_case_of(c, "FIC_LOC_INIT_1").contains("at = FIC_LOC_0; continue;"));
        assert!(run_case_of(c, "FIC_LOC_1").contains("at = FIC_LOC_0; continue;"));
    }

    #[test]
    fn typed_channel_payload_types_binder() {
        // A channel declaring `via buf<Slot>` types the receive binder as
        // `struct Slot` — a nested communication type, the datadiode's
        // message/slot pair. The payload is not transported, so the binder is
        // neither zero-assigned (a struct can't take `= 0`) nor traced/cast
        // as a scalar — both fall back to a 0 trace.
        let fis = "struct Message { length: uint16; offset: uint32; }\n\
                   struct Slot { flags: uint16; msg: Message; }\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain b(20);\n\
                   ProtectionDomain dd(30);\n\
                   Chan o2d = a <-> dd via ring_a<Slot>;\n\
                   Chan d2i = dd <-> b via ring_b<Slot>;";
        let files = emit(&project(
            fis,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> d2i!pkt -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");

        assert!(c.contains("static struct Slot pkt; /* receive binder on o2d */"));
        assert!(!c.contains("static uint8_t pkt"));
        assert!(!c.contains("pkt = 0;"));
        assert!(c.contains("payload transport pending"));
        assert!(c.contains("fic_trace(FIC_EV_SEND, d2i, 0);"));
        assert!(!c.contains("(uint64_t)(pkt)"));
    }

    #[test]
    fn binder_reused_at_another_type_is_rejected() {
        let fis = "struct Slot { flags: uint16; }\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain b(20);\n\
                   ProtectionDomain dd(30);\n\
                   Chan o2d = a <-> dd via ring_a<Slot>;\n\
                   Chan d2i = dd <-> b;";
        let err = emit(&project(
            fis,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?m -> Skip [] d2i?m -> Skip; Notified(); }",
            )],
        ))
        .unwrap_err()
        .to_string();
        assert!(
            err.contains(
                "receive binder `m` is bound on `o2d` as `struct Slot` but on `d2i` as `uint8_t`"
            ),
            "got: {err}"
        );
    }

    #[test]
    fn buffer_region_loader_symbols_on_endpoints_only() {
        let fis = "struct Slot { flags: uint16; }\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain dd(30);\n\
                   ProtectionDomain other(40);\n\
                   Chan o2d = a <-> dd via ring<Slot>;\n\
                   Chan x = dd <-> other;";
        let on_o2d = "@bind(microkit.init)\n\
                      proc Init() { Skip; }\n\
                      @bind(microkit.notified)\n\
                      proc Notified() { o2d?p -> Notified(); }";
        let on_x = "@bind(microkit.init)\n\
                    proc Init() { Skip; }\n\
                    @bind(microkit.notified)\n\
                    proc Notified() { x?y -> Notified(); }";
        let files = emit(&project(
            fis,
            &[("a", on_o2d), ("dd", on_o2d), ("other", on_x)],
        ))
        .unwrap();

        for endpoint in ["a.c", "dd.c"] {
            let c = unit(&files, endpoint);
            assert!(
                c.contains("uintptr_t ring_vaddr; /* buffer of `o2d` */"),
                "{endpoint}"
            );
            assert!(c.contains("uint64_t ring_size;"), "{endpoint}");
        }
        // `other` is not an o2d endpoint; its unbuffered channel adds none.
        let c = unit(&files, "other.c");
        assert!(!c.contains("ring_vaddr"));
    }

    #[test]
    fn pd_without_program_gets_stub() {
        let files = emit(&project(FORWARDER_FIS, &[])).unwrap();
        let c = unit(&files, "a.c");
        assert!(c.contains("no .fi program"));
        assert!(c.contains("void notified(microkit_channel ch)"));
    }

    #[test]
    fn computational_choice_with_default() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "rx: bool;\n\
                 evt probe: rx = extc.poll();\n\
                 import \"ext.c\" as extc;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() {\n\
                     o2d?pkt -> Handle();\n\
                     Notified();\n\
                 }\n\
                 proc Handle() {\n\
                     probe -> Skip;\n\
                     [rx] d2i!pkt -> Skip\n\
                  [] [!rx] Div\n\
                  default Skip;\n\
                 }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");

        // The helper is inlined at the location its reference reaches.
        assert!(c.contains("FIC_LOC_2, /* Handle */"));
        assert!(run_case_of(c, "FIC_LOC_2").contains("fic_evt_probe();"));
        // The choice is a guard chain with Lean's default guard, then hang.
        let choice = run_case_of(c, "FIC_LOC_3");
        assert!(choice.contains("if (rx) {"), "{choice}");
        assert!(choice.contains("microkit_notify((microkit_channel)d2i);"));
        assert!(choice.contains("if (!(rx)) {"));
        assert!(choice.contains("if (!(((rx) && (true)) || (((!(rx)) && (true)) || (false)))) {"));
        assert!(choice.contains("at = FIC_LOC_1; continue;"));
        assert!(choice.contains("fic_hang(); /* no edge enabled */"));
        assert!(c.contains("rx = poll();"));
        assert!(c.contains("#include <ext.c>"));
    }

    #[test]
    fn div_hangs() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Div; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(run_case_of(c, "FIC_LOC_2").contains("fic_hang();\n            return;"));
        assert!(c.contains("FIC_LOC_3, /* hang */"));
        assert!(run_case_of(c, "FIC_LOC_3").contains("fic_hang();"));
    }

    #[test]
    fn tail_reference_is_a_back_edge() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "done: bool;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> Drain(); Notified(); }\n\
                 proc Drain() {\n\
                     [done] Skip\n\
                  default (d2i!pkt -> Drain());\n\
                 }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let drain = run_case_of(c, "FIC_LOC_2");
        assert!(drain.starts_with("case FIC_LOC_2: /* Drain */"));
        assert!(drain.contains("if (done) {"));
        assert!(drain.contains("if (!(((done) && (true)) || (false))) {"));
        assert!(drain.contains("at = FIC_LOC_2; continue;"), "{drain}");
    }

    #[test]
    fn unguarded_edge_ends_the_chain() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "b: bool;\n\
                 evt a: b = true;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Step(); Notified(); }\n\
                 proc Step() { a -> Skip [] [b] d2i!x -> Skip default Skip; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let step = run_case_of(c, "FIC_LOC_2");
        assert!(
            step.contains("fic_evt_a();\n            at = FIC_LOC_1; continue;"),
            "{step}"
        );
        // Nothing after the unguarded edge: no guard test, no park, no hang.
        assert!(!step.contains("if ("), "{step}");
        assert!(!step.contains("fic_hang"), "{step}");
    }

    #[test]
    fn mixed_location_runs_the_computation_first_then_parks() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "g: bool;\n\
                 evt a: g = true;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { Loop(); }\n\
                 proc Loop() { [g] o2d?x -> Loop() [] [!g] a -> Loop(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let head = run_case_of(c, "FIC_LOC_0");
        assert!(head.contains("if (!(g)) {"));
        assert!(
            head.contains("fic_evt_a();\n                at = FIC_LOC_0; continue;"),
            "{head}"
        );
        assert!(head.contains("/* mixed location: park after the computation */"));
        assert!(head.contains("fic_loc = FIC_LOC_0; return;"));
        // The receive's guard is evaluated at dispatch time.
        assert!(notified_of(c).contains("if (ch == (microkit_channel)o2d && (g)) {"));
    }

    #[test]
    fn blocking_choice_dispatches_both_channels() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() {\n\
                     o2d?x -> d2i!x -> Skip\n\
                  [] d2i?y -> o2d!y -> Skip;\n\
                     Notified();\n\
                 }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (ch == (microkit_channel)o2d)"));
        assert!(dispatch.contains("if (ch == (microkit_channel)d2i)"));
        // Both arms live under the one resume point.
        assert_eq!(dispatch.matches("case FIC_LOC_").count(), 1);
        assert!(c.contains("static uint8_t x; /* receive binder on o2d */"));
        assert!(c.contains("static uint8_t y; /* receive binder on d2i */"));
    }

    #[test]
    fn non_tail_blocking_helper_is_inlined() {
        // A first reference to a helper flattens it in place: the receive
        // resumes at the location that continues the caller's sequence.
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { Wait(); d2i!0 -> Skip; }\n\
                 proc Wait() { o2d?x -> Skip; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(notified_of(c).contains("fic_run(FIC_LOC_2); return;"));
        let after = run_case_of(c, "FIC_LOC_2");
        assert!(after.contains("microkit_notify((microkit_channel)d2i);"));
        assert!(after.contains("at = FIC_LOC_1; continue;"));
    }

    #[test]
    fn receive_in_init_is_rejected() {
        let err = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { o2d?x -> Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Notified(); }",
            )],
        ))
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("must not contain channel receives"),
            "got: {err}"
        );
    }

    #[test]
    fn event_params_come_from_the_signature() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "total: uint16;\n\
                 evt bump.|n: uint16|: total = total + n;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> bump.total -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("static uint16_t total;"));
        assert!(c.contains("static void fic_evt_bump(uint16_t n);"));
        assert!(c.contains("static void fic_evt_bump(uint16_t n) {"));
        assert!(run_case_of(c, "FIC_LOC_2").contains("fic_evt_bump(total);"));
    }

    #[test]
    fn types_header_structs_and_consts() {
        let files = emit(&project(
            "struct Rbd { flags: uint16; length: uint16; addr: uint32; }\n\
             const RBD_COUNT: int = 64;\n\
             const RING_BYTES: int = RBD_COUNT * sizeof(Rbd);\n\
             ProtectionDomain a(10);",
            &[],
        ))
        .unwrap();
        let h = unit(&files, "fic_types.h");
        assert!(h.contains("struct Rbd {"));
        assert!(h.contains("    uint16_t flags;"));
        assert!(h.contains("_Static_assert(sizeof(struct Rbd) == 8"));
        assert!(h.contains("#define RBD_COUNT 64"));
        assert!(h.contains("#define RING_BYTES 512"));
        // Under Frama-C each constant is a named object, not a macro.
        assert!(h.contains(
            "#ifdef __FRAMAC__\n\
             static const int64_t RBD_COUNT = 64;\n\
             static const int64_t RING_BYTES = 512;\n\
             #else\n"
        ));
        // Units include the data layer.
        assert!(unit(&files, "a.c").contains("#include \"fic_types.h\""));
    }

    #[test]
    fn pd_local_structs_emit_per_pd_header() {
        let files = emit(&project(
            "struct Packet { id: uint32; }\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain dd(30);\n\
             Chan o2d = a <-> dd;",
            &[(
                "dd",
                "struct Rbd { flags: uint16; pkt: Packet; }\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Notified(); }",
            )],
        ))
        .unwrap();
        let h = unit(&files, "dd_types.h");
        assert!(h.contains("#ifndef FIC_DD_TYPES_H"));
        // Local fields may reference system structs, so the shared header
        // is pulled in.
        assert!(h.contains("#include \"fic_types.h\""));
        assert!(h.contains("struct Rbd {"));
        assert!(h.contains("    struct Packet pkt;"));
        assert!(h.contains("_Static_assert(sizeof(struct Rbd) == 6"));
        assert!(unit(&files, "dd.c").contains("#include \"dd_types.h\""));
        // A PD without local structs gets no header of its own.
        assert!(!files.iter().any(|f| f.name == "a_types.h"));
    }

    #[test]
    fn pd_local_header_without_system_data_layer() {
        let files = emit(&project(
            "ProtectionDomain a(10);\n\
             ProtectionDomain dd(30);\n\
             Chan o2d = a <-> dd;",
            &[(
                "dd",
                "struct Rbd { flags: uint16; }\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Notified(); }",
            )],
        ))
        .unwrap();
        let h = unit(&files, "dd_types.h");
        // No system data layer — nothing to include.
        assert!(!h.contains("fic_types.h"));
        assert!(h.contains("_Static_assert(sizeof(struct Rbd) == 2"));
        let c = unit(&files, "dd.c");
        assert!(c.contains("#include \"dd_types.h\""));
        assert!(!c.contains("fic_types.h"));
    }

    #[test]
    fn system_header_named_after_fis_stem() {
        let mut fiducia = project(
            "struct Packet { id: uint32; }\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain dd(30);\n\
             Chan o2d = a <-> dd;",
            &[(
                "dd",
                "struct Rbd { flags: uint16; }\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Notified(); }",
            )],
        );
        fiducia.system.filename = "proj/datadiode.fis".into();
        let files = emit(&fiducia).unwrap();
        assert!(!files.iter().any(|f| f.name == "fic_types.h"));
        let h = unit(&files, "datadiode_types.h");
        assert!(h.contains("#ifndef FIC_DATADIODE_TYPES_H"));
        // Stub and program units, plus the PD-local header, all pull in
        // the project-named system header.
        assert!(unit(&files, "a.c").contains("#include \"datadiode_types.h\""));
        assert!(unit(&files, "dd.c").contains("#include \"datadiode_types.h\""));
        assert!(unit(&files, "dd_types.h").contains("#include \"datadiode_types.h\""));
    }

    #[test]
    fn pd_named_after_project_with_local_structs_rejected() {
        let mut fiducia = project(
            "struct Packet { id: uint32; }\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain dd(30);\n\
             Chan o2d = a <-> dd;",
            &[(
                "dd",
                "struct Rbd { flags: uint16; }\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Notified(); }",
            )],
        );
        fiducia.system.filename = "dd.fis".into();
        let err = emit(&fiducia).unwrap_err();
        assert!(err.to_string().contains("would collide"));
    }

    #[test]
    fn bind_selects_entry() {
        // `@bind(microkit.notified)` — not the process name or declaration
        // order — selects the notification handler. Here the bound handler
        // is declared second and named `Handler`; `Other` is never
        // referenced, so nothing of it is generated.
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 proc Other() { o2d?x -> Other(); }\n\
                 @bind(microkit.notified)\n\
                 proc Handler() { d2i?y -> Handler(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("FIC_LOC_0, /* Handler */"));
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (ch == (microkit_channel)d2i)"));
        assert!(!dispatch.contains("if (ch == (microkit_channel)o2d)"));
        assert!(c.contains("static uint8_t y; /* receive binder on d2i */"));
        assert!(!c.contains("static uint8_t x;"));
    }

    #[test]
    fn irq_await_and_ack() {
        let files = emit(&project(
            "ProtectionDomain eth(99, 42);\n\
             ProtectionDomain dd(30);\n\
             Chan o2d = eth <-> dd;",
            &[(
                "eth",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { irq?42 -> o2d!1 -> irq!42 -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "eth.c");
        assert!(c.contains("uint64_t irq_ch; /* IRQ channel id */"));
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (ch == (microkit_channel)irq_ch)"));
        assert!(dispatch.contains("fic_trace(FIC_EV_IRQ_AWAIT, irq_ch, 42);"));
        assert!(c.contains("microkit_irq_ack((microkit_channel)irq_ch);"));
    }

    #[test]
    fn init_graph_runs_before_the_handler() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { d2i!0 -> Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let boot = run_case_of(c, "FIC_LOC_INIT_0");
        assert!(boot.contains("microkit_notify((microkit_channel)d2i);"));
        assert!(boot.contains("at = FIC_LOC_INIT_1; continue;"));
    }

    #[test]
    fn pancake_import_declares_the_called_exports_and_sets_up_cakeml() {
        let mut fiducia = project(FORWARDER_FIS, &[("dd", PANCAKE_PD)]);
        let files = emit_with_pancake(
            &mut fiducia,
            "export fun 1 say() { return 0; }\n\
             export fun 1 inc(1 r) { return r + 1; }\n\
             export fun 1 more(1 r) { return r < 5; }\n\
             export fun 1 unused(1 a, 1 b) { return a; }\n",
        )
        .expect("a Pancake import is supported");
        let c = unit(&files, "dd.c");

        // One prototype per called export, in Pancake's word type; an export
        // nothing calls gets none.
        assert!(c.contains("uint64_t say(void);"), "{c}");
        assert!(c.contains("uint64_t inc(uint64_t);"), "{c}");
        assert!(c.contains("uint64_t more(uint64_t);"), "{c}");
        assert!(!c.contains("unused("), "{c}");

        // The CakeML runtime contract.
        assert!(c.contains("extern void *cml_heap;"));
        assert!(c.contains("extern void cml_main(void);"));
        assert!(c.contains("__attribute__((noreturn)) void cml_exit(int code)"));
        assert!(c.contains("__attribute__((noreturn)) void cml_err(int code)"));
        assert!(c.contains("__builtin_trap();"));

        // init() hands CakeML its memory and runs cml_main() before the init
        // graph — no export may be entered earlier.
        let init = c.split("void init(void) {").nth(1).unwrap();
        let main_at = init.find("cml_main();").expect("init runs cml_main");
        let run_at = init.find("fic_run(").unwrap();
        assert!(main_at < run_at, "{init}");
        assert!(init.contains("cml_stack = fic_pnk_mem + FIC_PNK_HEAP_WORDS;"));

        // A PD without Pancake imports carries none of it.
        let stub = unit(&files, "a.c");
        assert!(!stub.contains("cml_"), "{stub}");
    }

    #[test]
    fn pancake_export_with_too_many_arguments_is_rejected() {
        let mut fiducia = project(FORWARDER_FIS, &[("dd", PANCAKE_PD)]);
        let err = emit_with_pancake(
            &mut fiducia,
            "export fun 1 say() { return 0; }\n\
             export fun 1 inc(1 r) { return r + 1; }\n\
             export fun 1 more(1 r) { return r < 5; }\n\
             export fun 1 five(1 a, 1 b, 1 c, 1 d, 1 e) { return a; }\n",
        )
        .unwrap_err()
        .to_string();
        // Rejected though uncalled: cake compiles the whole file.
        assert!(err.contains("`five`"), "{err}");
        assert!(err.contains("takes 5 arguments"), "{err}");
        assert!(err.contains("at most 4"), "{err}");
    }

    #[test]
    fn pancake_export_named_like_a_microkit_entry_point_is_rejected() {
        let mut fiducia = project(FORWARDER_FIS, &[("dd", PANCAKE_PD)]);
        let err = emit_with_pancake(
            &mut fiducia,
            "export fun 1 say() { return 0; }\n\
             export fun 1 inc(1 r) { return r + 1; }\n\
             export fun 1 more(1 r) { return r < 5; }\n\
             export fun 1 notified(1 ch) { return ch; }\n",
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("`notified`"), "{err}");
        assert!(
            err.contains("clashes with the Microkit entry point"),
            "{err}"
        );
    }
}
