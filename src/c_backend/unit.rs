//! The interim C backend: each protection domain's `ccfg::Orchestration`
//! printed as one freestanding C translation unit driving Microkit's event
//! loop — a threaded state machine over the Ccfg's locations. Never trusted:
//! the mainline target is the LLVM backend, and this one is the readable
//! reference and the differential-testing oracle. This file is the unit
//! around the machine (headers, state, runtime, event functions, the Pancake
//! section); the machine itself is `machine.rs`.
//!
//! ## Design restrictions (interim)
//!
//! - The `init` graph must not receive (Lean's `initRecvFree`). The
//!   `notified` graph is receive-headed (`wfcheck::check_recv_headed`),
//!   which keeps `fic_run` from spinning at the head.
//! - An unbuffered `Chan` carries no value (Microkit notify is a bare
//!   signal): its events are `c!` and `c?`. A buffered channel runs on
//!   filib's ring (`ring.rs`): a send copies its value in, a receive copies
//!   the head into its binder.
//! - Imported C files are textually `#include`d into the generated unit, so
//!   driver signatures are checked against the real definitions. A fic
//!   name C or the unit already has is renamed (`names.rs`).
//! - Emitted C stays in the `CompCert` subset (assignments, `switch`, loops,
//!   calls, fixed-size types) to keep the verified-backend door open.
//!
//! ## Trace hook
//!
//! `-DFIC_TRACE` enables a ring log of `(kind, channel, value)` events — the
//! shared alphabet for execution-vs-UPPAAL differential testing.
//!
//! ## Debug builds
//!
//! `-DFIC_DEBUG`, which the image build passes for the `debug` profile,
//! reports a notification no arm took: `fic_drop` counts it (`fic_dropped`)
//! and prints a line. A release image has neither.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};

use crate::base::{BodyVarKind, DbgArg, EventId, MappingId};
use crate::ccfg::graph::Edge;
use crate::ccfg::system::{Orchestration, System};
use crate::foreign::c::header::{c_decl, c_ty};
use crate::foreign::calls::call_sites;
use crate::foreign::{ForeignKind, ForeignLang, ForeignModules};
use crate::tast::{ProgramView, Stmt, Tast, Ty};

use super::dbg::{line, message, Print, DECLS};
use super::machine::{
    binders, c_call, c_expr, graphs, indent, init_entry, member, notified_entry, protected_entry,
    run_fn,
};
use super::names::{CView, Spelling};
use super::ring;

/// One generated output file.
#[derive(Debug)]
pub struct CFile {
    /// File name relative to the generated-sources directory
    /// (e.g. `eth_outer.c`).
    pub name: String,
    /// Full file content.
    pub content: String,
}

impl CFile {
    /// Write the file into `dir`.
    pub fn write(&self, dir: &Path) -> Result<()> {
        let path = dir.join(&self.name);
        fs::write(&path, &self.content)
            .with_context(|| format!("failed to write {}", path.display()))
    }
}

/// Generate the C sources for a validated Fiducia project: one `.c`
/// translation unit per protection domain. The units include
/// [`DATA_HEADER`].
///
/// Kernel entry points are selected by `@bind` (see
/// [`crate::microkit`]): the process bound to `microkit.init`
/// becomes `init()`, and the one bound to `microkit.notified` becomes the
/// `notified()` event loop. The process *name* is not special.
///
/// The declarations, types and bodies are `tast`'s and the graphs the
/// Ccfg's.
///
/// # Errors
///
/// A PD that does not bind both entry points, or an `init` process that
/// receives.
pub fn generate(tast: &Tast, ccfg: &System, foreign: &ForeignModules) -> Result<Vec<CFile>> {
    let tenv = &tast.tenv;
    let mut files = Vec::new();
    let has_data = !tenv.structs.is_empty() || !tenv.consts.is_empty();
    let data_header = has_data.then(|| DATA_HEADER.to_string());

    for (id, pd) in tenv.pds.iter_enumerated() {
        let names = ProgramView::new(tast, id);
        let content = pd_unit(
            names,
            foreign,
            &ccfg.programs[id],
            ccfg,
            data_header.as_deref(),
        )?;
        files.push(CFile {
            name: format!("{}.c", pd.name),
            content,
        });
    }

    Ok(files)
}

/// How C includes the data layer ([`crate::foreign::export`] writes it).
pub const DATA_HEADER: &str = "gen/types.h";

/// One program's unit, over its graphs.
fn pd_unit(
    view: ProgramView<'_>,
    foreign: &ForeignModules,
    orchestration: &Orchestration,
    system: &System,
    data_header: Option<&str>,
) -> Result<String> {
    let spelling = Spelling::new(view, foreign);
    let names = CView {
        view,
        spelling: &spelling,
        rings: &system.rings,
        messages: &system.messages,
    };
    let body = view.body();
    let pd = &view.tenv.pds[view.pd];
    let files = foreign.linked(view.pd);
    if orchestration.init.edges.iter().any(Edge::blocks) {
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
    out.push_str(
        "#include <microkit.h>\n#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n",
    );
    if let Some(h) = data_header {
        let _ = writeln!(out, "#include \"{h}\"");
    }
    out.push('\n');
    out.push_str(DECLS);
    out.push('\n');
    out.push_str(&loader_symbols(names));
    out.push_str(&machine_state(names, orchestration));
    out.push_str(&runtime());
    out.push_str(&prototypes(names));

    let mut includes = String::new();
    for file in files {
        let path = file.path.display();
        let _ = match file.kind {
            // Separate driver: its `.c` is compiled and linked alongside.
            ForeignKind::CHeader => writeln!(includes, "#include \"{path}\""),
            // Inlined driver. Angle form, so an import named like the PD
            // resolves to the project directory, not `build/gen/`.
            ForeignKind::CSource => writeln!(includes, "#include <{path}>"),
            // No `#include`: CakeML compiles it to its own object, declared
            // in `pancake_section`.
            ForeignKind::Pancake => continue,
        };
    }
    if !includes.is_empty() {
        let _ = write!(out, "/* ── Imported driver ── */\n{includes}\n");
    }
    // After the imports: a driver reaches a channel only through `!`/`?`.
    out.push_str(&ring::decls(names));

    // A ring's Pancake file runs on the same runtime as an imported one.
    let pancake = files.iter().any(|f| f.kind == ForeignKind::Pancake) || ring::has_pancake(names);
    if pancake {
        out.push_str(&pancake_section(names.view, foreign));
    }

    if !body.events.is_empty() {
        out.push_str("/* ── Computation events ── */\n");
        for (id, _) in body.events.iter_enumerated() {
            out.push_str(&evt_fn(names, id));
            out.push('\n');
        }
    }

    out.push_str(&run_fn(names, orchestration));

    out.push_str("/* ── Microkit entry points ── */\n");
    out.push_str(&init_entry(orchestration, pancake));
    out.push('\n');
    out.push_str(&notified_entry(names, &orchestration.notified));
    if let Some(protected) = &orchestration.protected {
        out.push('\n');
        out.push_str(&protected_entry(names, protected));
    }

    Ok(out)
}

/// The platform's symbols, non-`static` and non-`const` so drivers can
/// `extern` them: each channel's id in this PD (the channel's name), the
/// IRQ's (`irq`), each mapping's `_vaddr`/`_size`, all defined with the
/// values fic allocated; and the one only the loader knows, patched in:
/// `m_paddr` for each mapping the program reads `m.paddr` of. A channel's
/// buffer is not exported: only filib reaches it, through `fic_rings`. A
/// symbol whose name C or the unit already has is `var_<name>`.
fn loader_symbols(names: CView<'_>) -> String {
    let mut out = String::from("/* ── Platform symbols ── */\n");
    for (chan, _, end) in names.ends() {
        let _ = writeln!(
            out,
            "uint64_t {} = {}; /* channel id */",
            names.c_chan(chan),
            end.id
        );
    }
    if let Some(irq) = names.irq_id() {
        let _ = writeln!(out, "uint64_t irq = {irq}; /* IRQ channel id */");
    }
    let buffers: HashSet<MappingId> = names
        .view
        .tenv
        .chans
        .iter()
        .filter_map(|c| c.buffer.as_ref())
        .flat_map(|b| [b.sender, b.receiver])
        .collect();
    for (_, m) in names.mappings().filter(|(id, _)| !buffers.contains(id)) {
        let _ = writeln!(
            out,
            "uintptr_t {} = {:#x}; /* mapping `{}` */\nuint64_t {} = {:#x};",
            names.c_mapping(m, "vaddr"),
            m.vaddr,
            m.name,
            names.c_mapping(m, "size"),
            names.tenv.mrs[m.region].size.value()
        );
        if m.paddr_read {
            let _ = writeln!(
                out,
                "uintptr_t {}; /* its region's physical address */",
                names.c_mapping(m, "paddr")
            );
        }
    }
    out.push('\n');
    out
}

/// The location enum, the resume point, and all static state: locals (Γ),
/// hoisted process-body declarations, and receive binders (Σ(c)).
fn machine_state(names: CView<'_>, orchestration: &Orchestration) -> String {
    let mut out = String::from("/* ── Machine state ── */\nenum fic_loc_t {\n");
    for (graph, ccfg) in graphs(orchestration) {
        for (l, name) in &ccfg.names {
            let _ = writeln!(out, "    {}, /* {name} */", member(graph, *l));
        }
    }
    out.push_str("};\nstatic enum fic_loc_t fic_loc; /* the resume point */\n");

    // Variables: locals in declaration order, then process-body
    // declarations (hoisted — they survive across activations), then
    // receive binders, each typed as its channel's payload.
    let mut seen: HashSet<String> = HashSet::new();
    for v in names.view.locals().iter() {
        let c = names.spelling.var(&v.name);
        if seen.insert(c.to_string()) {
            let _ = writeln!(out, "static {};", c_decl(names.view.tenv, &v.ty, &c));
        }
    }
    for decl in names.body().processes.iter() {
        for v in decl
            .body_vars
            .iter()
            .filter(|v| v.kind == BodyVarKind::Decl)
        {
            let c = names.c_body_var(v);
            if seen.insert(c.to_string()) {
                let _ = writeln!(out, "static {};", c_decl(names.view.tenv, &v.ty, &c));
            }
        }
    }
    let protected = orchestration.protected.iter();
    for (chan, binder) in std::iter::once(&orchestration.notified)
        .chain(protected)
        .flat_map(|g| binders(names, g))
    {
        let c = names.c_body_var(binder);
        if seen.insert(c.to_string()) {
            let _ = writeln!(
                out,
                "static {}; /* receive binder on {chan} */",
                c_decl(names.view.tenv, &binder.ty, &c)
            );
        }
    }
    out.push('\n');
    out
}

/// The tiny generated runtime: trace ring, unexpected-event drop counter,
/// and the divergence sink.
fn runtime() -> String {
    let dropped = message("dropped unexpected event");
    let hang = message("divergence (hang)");
    format!(
        r"/* ── fic runtime ── */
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

#ifdef FIC_DEBUG
static unsigned fic_dropped;
static void fic_drop(microkit_channel ch) {{
    (void)ch;
    fic_dropped++;
    {dropped}
}}
#else
#define fic_drop(ch) ((void)(ch))
#endif

/* Divergence (Omega): report once, then make no further progress. */
static void fic_hang(void) {{
    {hang}
    for (;;) {{}}
}}

"
    )
}

/// Forward declarations for the generated functions, so definition order
/// never matters.
fn prototypes(names: CView<'_>) -> String {
    let mut out = String::from("/* ── Forward declarations ── */\n");
    for (id, evt) in names.body().events.iter_enumerated() {
        let _ = writeln!(
            out,
            "static void {}({});",
            names.spelling.event(&evt.sig.name),
            params(names, id)
        );
    }
    out.push_str("static void fic_run(enum fic_loc_t at);\n\n");
    out
}

/// Render a computation event as a C function. Carriers become
/// parameters; the body's assignments and calls translate directly, a
/// `dbg` through the platform's debug calls.
fn evt_fn(names: CView<'_>, id: EventId) -> String {
    let evt = &names.body().events[id];
    let mut body = String::new();
    for stmt in &evt.body {
        let line = match stmt {
            Stmt::Decl(id) => {
                let local = &evt.body_vars[*id];
                // Aggregates (structs, arrays) zero-init with `{0}`; scalars `0`.
                let init = if matches!(local.ty, Ty::Prim(_) | Ty::Addr(_)) {
                    "0"
                } else {
                    "{0}"
                };
                let decl = c_decl(names.view.tenv, &local.ty, &names.c_body_var(local));
                format!("{decl} = {init};")
            }
            Stmt::Assign { target, rhs, .. } => format!(
                "{} = {};",
                names.c_var(&evt.body_vars, *target),
                c_expr(names, &evt.body_vars, rhs)
            ),
            Stmt::Call(call) => format!("{};", c_call(names, &evt.body_vars, call)),
            Stmt::Dbg { args, .. } => {
                let args: Vec<Print> = args
                    .iter()
                    .map(|arg| match arg {
                        DbgArg::Text(t) => Print::Text(t.clone()),
                        DbgArg::Expr(e) => {
                            let c = c_expr(names, &evt.body_vars, e);
                            match e.ty.integer() {
                                None => Print::Bool(c),
                                Some(p) if p.is_signed() => Print::Int(c),
                                Some(_) => Print::Uint(c),
                            }
                        }
                    })
                    .collect();
                line(&args).join("\n")
            }
        };
        body.push_str(&line);
        body.push('\n');
    }
    if body.is_empty() {
        body.push_str("/* no statements */\n");
    }
    format!(
        "static void {}({}) {{\n{}}}\n",
        names.spelling.event(&names.body().events[id].sig.name),
        params(names, id),
        indent(&body, 1)
    )
}

/// Render an event's carrier list as a C parameter list.
fn params(names: CView<'_>, id: EventId) -> String {
    let carriers = names.body().events[id].sig.carriers.len();
    if carriers == 0 {
        return "void".to_string();
    }
    names.body().events[id]
        .body_vars
        .iter()
        .take(carriers)
        .map(|carrier| c_decl(names.view.tenv, &carrier.ty, &names.c_body_var(carrier)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Pancake memory per PD, in bytes: the `@base` heap, then the Pancake stack
/// (au-ts/sddf's sizes).
const PANCAKE_HEAP_BYTES: usize = 10 * 1024;
const PANCAKE_STACK_BYTES: usize = 10 * 1024;

/// The C side of a PD's Pancake imports: prototypes for the exports the
/// program calls (a `.pnk` has no header to include), and the runtime
/// contract `cml_main` expects — its memory, and `cml_exit`/`cml_err`.
fn pancake_section(names: ProgramView<'_>, foreign: &ForeignModules) -> String {
    let body = names.body();
    let mut out =
        String::from("/* ── Pancake imports: compiled by CakeML, linked alongside ── */\n");
    let mut declared = HashSet::new();
    for site in call_sites(body) {
        let f = &names.tenv.ffis[site.callee];
        if foreign.function(site.callee).0.lang() != ForeignLang::Pancake {
            continue;
        }
        let name = f.name.as_str();
        if !declared.insert(name) {
            continue;
        }
        let sig = &f.sig;
        let ret = sig
            .ret
            .as_ref()
            .map_or_else(|| "void".to_string(), |t| c_ty(names.tenv, t));
        let params = if sig.params.is_empty() {
            "void".to_string()
        } else {
            sig.params
                .iter()
                .map(|t| c_ty(names.tenv, t))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(out, "{ret} {name}({params});");
    }

    let exited = message("Pancake exited");
    let error = message("Pancake runtime error");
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
         {exited}\n    \
         __builtin_trap();\n\
         }}\n\
         __attribute__((noreturn)) void cml_err(int code) {{\n    \
         (void)code;\n    \
         {error}\n    \
         __builtin_trap();\n\
         }}\n\n"
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use anyhow::anyhow;

    use crate::ast::RawAst;
    use crate::ccfg::build as build_ccfg;
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::frontend::data_layer;
    use crate::parser::parse_foreign;
    use crate::rast::build as build_rast;
    use crate::rast::env::ast_of;
    use crate::tast::build as build_tast;

    /// A Fiducia project from inline sources, every protection domain
    /// given no program implemented by an empty one.
    fn project(fis: &str, programs: &[(&str, &str)]) -> RawAst {
        ast_of(fis, programs)
    }

    /// The front end over `foreign`, then the C files.
    fn generated(rawast: &RawAst, mut foreign: ForeignModules) -> Result<Vec<CFile>> {
        foreign.bind(rawast);
        let (env, tenv) = data_layer(rawast).expect("data layer");
        let (rast, _) = build_rast(rawast, env, &mut foreign).expect("resolved AST");
        let (tast, _) = build_tast(rast, tenv).map_err(|e| anyhow!("{e}"))?;
        let ccfg = build_ccfg(&tast)?;
        generate(&tast, &ccfg, &foreign)
    }

    /// The C files of a project that imports nothing.
    fn emit(rawast: &RawAst) -> Result<Vec<CFile>> {
        generated(rawast, ForeignModules::new())
    }

    /// As [`emit`], with `io.pnk` read as a Pancake module, as the driver
    /// would.
    fn emit_with_pancake(rawast: &mut RawAst, pnk: &str) -> Result<Vec<CFile>> {
        emit_with(rawast, "io.pnk", pnk)
    }

    /// As [`emit`], with `source` read as the imported file `path` (a
    /// `.pnk` by the Pancake reader, a `.c` or `.h` through libclang), as
    /// the driver would.
    fn emit_with(rawast: &mut RawAst, path: &str, source: &str) -> Result<Vec<CFile>> {
        let written = PathBuf::from(path);
        let lang = if written.extension().is_some_and(|x| x == "pnk") {
            ForeignLang::Pancake
        } else {
            ForeignLang::C
        };
        let mut store = ForeignModules::new();
        store.insert(
            parse_foreign(source, &written, written.clone(), lang, &[])
                .unwrap_or_else(|e| panic!("failed to read {path} (a .c needs libclang): {e}")),
        );
        generated(rawast, store)
    }

    /// A PD calling a Pancake module in all three positions: a statement, an
    /// assigned value, and a guard.
    const PANCAKE_PD: &str = "x: uint;\n\
         evt hello: io.say();\n\
         evt bump: x = io.inc(x);\n\
         import \"io.pnk\" as io;\n\
         @bind(microkit.init)\n\
         proc Init() { Skip; }\n\
         @bind(microkit.notified)\n\
         proc Notified() {\n\
             o2d? -> Handle();\n\
             Notified();\n\
         }\n\
         proc Handle() {\n\
             hello -> bump -> Skip;\n\
             [io.more(x) != 0] d2i! -> Skip\n\
          default Skip;\n\
         }";

    #[test]
    fn a_name_c_already_has_is_renamed() {
        let mut rawast = project(
            "ProtectionDomain a(10);\nProtectionDomain b(20);\nChan c = a <-> b;",
            &[(
                "a",
                "import \"io.pnk\" as io;\n\
                 inc: uint;\n\
                 n: uint;\n\
                 evt bump.|return: uint|: inc = io.inc(return);\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { c? -> bump.n -> Notified(); }",
            )],
        );
        let files = emit_with_pancake(
            &mut rawast,
            "export fun 1 inc(1 r) { return r + 1; }\nexport fun 1 evt_bump() { return 0; }\n",
        )
        .unwrap();
        let c = unit(&files, "a.c");
        // A global named like an imported function.
        assert!(c.contains("static uint64_t var_inc;"), "{c}");
        // A carrier named like a C keyword.
        assert!(
            c.contains("static void var_evt_bump(uint64_t var_return)"),
            "{c}"
        );
        assert!(c.contains("var_inc = inc(var_return);"), "{c}");
        // An event whose function name an import already has.
        assert!(c.contains("var_evt_bump(n);"), "{c}");
    }

    /// Each value prints through filib by its type, an integer at full
    /// width, signed or unsigned, then the line ends; the text escaped for C.
    #[test]
    fn dbg_prints_through_filib_by_type() {
        let rawast = project(
            "ProtectionDomain a(10);",
            &[(
                "a",
                "n: int;\n\
                 b: byte;\n\
                 u: uint64;\n\
                 evt tick: { dbg(\"n=\\\"\", n, b, u, n > 0); n = n + 1; }\n\
                 @bind(microkit.init)\n\
                 proc Init() { tick -> Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { Skip; }",
            )],
        );
        let files = emit(&rawast).unwrap();
        let c = unit(&files, "a.c");
        // Signed and unsigned at full width, a bool by value, then the end.
        assert!(
            c.contains(
                "fi_dbg_str(\"n=\\\"\", 3);\n    \
                 fi_dbg_int((int64_t)(n));\n    \
                 fi_dbg_uint((uint64_t)(b));\n    \
                 fi_dbg_uint((uint64_t)(u));\n    \
                 if ((n) > (0)) fi_dbg_str(\"true\", 4); else fi_dbg_str(\"false\", 5);\n    \
                 fi_dbg_end();\n    \
                 n = (n) + (1);"
            ),
            "{c}"
        );
        // The unit declares filib's calls, and prints its own lines with them.
        assert!(c.contains("void fi_dbg_int(int64_t v);"), "{c}");
        assert!(c.contains("fi_dbg_str(\"init\", 4); fi_dbg_end();"), "{c}");
        assert!(!c.contains("microkit_dbg"), "{c}");
    }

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

    /// [`FORWARDER_FIS`] with both channels buffered, each carrying a
    /// `uint8`.
    const BUFFERED_FORWARDER_FIS: &str = "MemoryRegion ring_a(0x1000);\n\
                                          MemoryRegion ring_b(0x1000);\n\
                                          ProtectionDomain a(10);\n\
                                          ProtectionDomain b(20);\n\
                                          ProtectionDomain dd(30);\n\
                                          Chan o2d = a --> dd via ring_a<uint8>;\n\
                                          Chan d2i = dd --> b via ring_b<uint8>;";

    /// Two buffered channels into `dd`, each carrying a `uint8`.
    const BUFFERED_JOIN_FIS: &str = "MemoryRegion ring_a(0x1000);\n\
                                     MemoryRegion ring_b(0x1000);\n\
                                     ProtectionDomain a(10);\n\
                                     ProtectionDomain b(20);\n\
                                     ProtectionDomain dd(30);\n\
                                     Chan left = a --> dd via ring_a<uint8>;\n\
                                     Chan right = b --> dd via ring_b<uint8>;";

    #[test]
    fn forwarder_machine() {
        let files = emit(&project(
            BUFFERED_FORWARDER_FIS,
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
        // A buffered receive tests the ring, not the notification.
        assert!(dispatch.contains("if (fi_recv(o2d, &pkt, sizeof pkt)) {"));
        assert!(dispatch.contains("fic_run(FIC_LOC_2);"));
        // The send runs inline, then back to the head.
        let l2 = run_case_of(c, "FIC_LOC_2");
        assert!(l2.contains("(void)fi_send(d2i, &fic_v, sizeof fic_v);"));
        assert!(l2.contains("at = FIC_LOC_0; continue;"));
        // Σ(o2d) is its buffer's type.
        assert!(c.contains("static uint8_t pkt; /* receive binder on o2d */"));
        // init runs its graph.
        assert!(c.contains("void init(void)"));
        assert!(c.contains("fic_run(FIC_LOC_INIT_0);"));
        // Channel ids are globals defined with this PD's ids.
        assert!(c.contains("uint64_t o2d = 0; /* channel id */"));
        assert!(c.contains("uint64_t d2i = 1; /* channel id */"));
    }

    /// `client` calls `server` on the `Sync` channel `req`.
    #[test]
    fn a_sync_send_is_a_ppcall_and_protected_answers_it() {
        let files = emit(&project(
            "ProtectionDomain client(10);\n\
             ProtectionDomain server(20);\n\
             Sync Chan req = client --> server;",
            &[
                (
                    "client",
                    "@bind(microkit.init) proc Init() { Skip; }\n\
                     @bind(microkit.notified) proc Notified() { req! -> Skip; }",
                ),
                (
                    "server",
                    "evt served: dbg(\"served\");\n\
                     @bind(microkit.init) proc Init() { Skip; }\n\
                     @bind(microkit.notified) proc Notified() { Skip; }\n\
                     @bind(microkit.protected) proc Serve() { req? -> served -> Serve(); }",
                ),
            ],
        ))
        .unwrap();
        let client = unit(&files, "client.c");
        assert!(
            client.contains("microkit_ppcall((microkit_channel)req, microkit_msginfo_new(0, 0));"),
            "{client}"
        );
        assert!(!client.contains("fic_notify(req)"), "{client}");
        assert!(!client.contains("protected("), "{client}");

        let server = unit(&files, "server.c");
        let entry = server
            .split("microkit_msginfo protected(microkit_channel ch, microkit_msginfo msginfo) {")
            .nth(1)
            .unwrap_or_else(|| panic!("no protected entry:\n{server}"));
        assert!(
            entry.contains("if (ch == (microkit_channel)req) {"),
            "{entry}"
        );
        assert!(entry.contains("fic_run(FIC_LOC_PROT_2);"), "{entry}");
        assert!(
            entry.contains("return microkit_msginfo_new(0, 0);"),
            "{entry}"
        );
        // `serve` loops back to the head, which returns: notified's resume
        // point stays where it was.
        assert!(run_case_of(server, "FIC_LOC_PROT_2").contains("at = FIC_LOC_PROT_0; continue;"));
        let head = run_case_of(server, "FIC_LOC_PROT_0");
        assert!(head.contains("return;"), "{head}");
        assert!(!head.contains("fic_loc"), "{head}");
        let exit = run_case_of(server, "FIC_LOC_PROT_1");
        assert!(!exit.contains("fic_loc"), "{exit}");
    }

    /// `client` sends a `Pair` on the `Sync Chan<Pair>` `ask`: two message
    /// registers out, and back into the binder in `protected()`.
    #[test]
    fn a_sync_value_goes_in_the_message_registers() {
        let files = emit(&project(
            "struct Pair { a: int32; b: int64; }\n\
             ProtectionDomain client(10);\n\
             ProtectionDomain server(20);\n\
             Sync Chan<Pair> ask = client --> server;",
            &[
                (
                    "client",
                    "p: Pair;\n\
                     @bind(microkit.init) proc Init() { Skip; }\n\
                     @bind(microkit.notified) proc Notified() { ask!p -> Skip; }",
                ),
                (
                    "server",
                    "@bind(microkit.init) proc Init() { Skip; }\n\
                     @bind(microkit.notified) proc Notified() { Skip; }\n\
                     @bind(microkit.protected) proc Serve() { ask?q -> Serve(); }",
                ),
            ],
        ))
        .unwrap();
        let client = unit(&files, "client.c");
        for line in [
            "struct Pair fic_v = p;",
            "uint64_t fic_mr[2] = {0};",
            "char *fic_p = (char *)fic_mr;",
            // `a`, then `b` past `a`'s 4 bytes of padding, which stay zero.
            "__builtin_memcpy(fic_p + 0, &(fic_v.a), 4);",
            "__builtin_memcpy(fic_p + 8, &(fic_v.b), 8);",
            "microkit_mr_set(0, fic_mr[0]);",
            "microkit_mr_set(1, fic_mr[1]);",
            "(void)microkit_ppcall((microkit_channel)ask, microkit_msginfo_new(0, 2));",
        ] {
            assert!(client.contains(line), "missing {line:?} in\n{client}");
        }
        let server = unit(&files, "server.c");
        // The binder is a static, and protected() fills it before running.
        assert!(
            server.contains("static struct Pair q; /* receive binder on ask */"),
            "{server}"
        );
        let entry = server.split("microkit_msginfo protected(").nth(1).unwrap();
        for line in [
            "fic_mr[0] = microkit_mr_get(0);",
            "fic_mr[1] = microkit_mr_get(1);",
            "__builtin_memcpy(&q, fic_mr, 16);",
        ] {
            assert!(entry.contains(line), "missing {line:?} in\n{entry}");
        }
    }

    /// An array of padded structs is copied in a loop, field by field; a
    /// value with no padding is one copy.
    #[test]
    fn a_sync_value_skips_its_padding() {
        let send = |payload: &str, decl: &str| {
            let files = emit(&project(
                &format!(
                    "struct Pair {{ a: int32; b: int64; }}\n\
                     ProtectionDomain client(10);\n\
                     ProtectionDomain server(20);\n\
                     Sync Chan<{payload}> ask = client --> server;"
                ),
                &[
                    (
                        "client",
                        &format!(
                            "{decl}\n\
                             @bind(microkit.init) proc Init() {{ Skip; }}\n\
                             @bind(microkit.notified) proc Notified() {{ ask!p -> Skip; }}"
                        ),
                    ),
                    (
                        "server",
                        "@bind(microkit.init) proc Init() { Skip; }\n\
                         @bind(microkit.notified) proc Notified() { Skip; }\n\
                         @bind(microkit.protected) proc Serve() { ask?q -> Serve(); }",
                    ),
                ],
            ))
            .unwrap();
            unit(&files, "client.c").to_string()
        };
        let pairs = send("Pair[2]", "p: Pair[2];");
        for line in [
            "for (size_t fic_i0 = 0; fic_i0 < 2; fic_i0++) {",
            "__builtin_memcpy(fic_p + fic_i0 * 16 + 0, &((p)[fic_i0].a), 4);",
            "__builtin_memcpy(fic_p + fic_i0 * 16 + 8, &((p)[fic_i0].b), 8);",
        ] {
            assert!(pairs.contains(line), "missing {line:?} in\n{pairs}");
        }
        let word = send("int64", "p: int64;");
        assert!(
            word.contains("__builtin_memcpy(fic_p + 0, &(fic_v), 8);"),
            "{word}"
        );
    }

    #[test]
    fn an_exit_returns_at_the_notified_head() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d? -> d2i! -> Skip; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(run_case_of(c, "FIC_LOC_INIT_1").contains("fic_loc = FIC_LOC_0; return;"));
        assert!(run_case_of(c, "FIC_LOC_1").contains("fic_loc = FIC_LOC_0; return;"));
        // A receive-headed notified dispatches straight away.
        assert!(!notified_of(c).contains("fic_run(FIC_LOC_0)"), "{c}");
    }

    /// A notified with no receive runs once per notification, and returns.
    #[test]
    fn a_notified_without_a_receive_runs_once_and_returns() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "evt tick: {}\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { tick -> Skip; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(
            run_case_of(c, "FIC_LOC_INIT_1").contains("fic_loc = FIC_LOC_0; return;"),
            "{c}"
        );
        assert!(
            run_case_of(c, "FIC_LOC_1").contains("fic_loc = FIC_LOC_0; return;"),
            "{c}"
        );
        let entry = notified_of(c);
        assert!(
            entry.contains(
                "if (fic_loc == FIC_LOC_0) {\n        fic_run(FIC_LOC_0);\n        return;\n    }"
            ),
            "{entry}"
        );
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
                   MemoryRegion ring_a(0x1000);\n\
                   MemoryRegion ring_b(0x1000);\n\
                   Chan o2d = a --> dd via ring_a<Slot>;\n\
                   Chan d2i = dd --> b via ring_b<Slot>;";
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
        assert!(c.contains("if (fi_recv(o2d, &pkt, sizeof pkt)) {"));
        assert!(c.contains("struct Slot fic_v = pkt;"));
        // Slot has padding (after `flags`, and after `msg.length`), so it
        // goes field by field into a zeroed buffer: none of dd's stack
        // reaches the ring.
        for line in [
            "static char fic_b[12];",
            "__builtin_memset(fic_b, 0, sizeof fic_b);",
            "__builtin_memcpy(fic_b + 0, &(fic_v.flags), 2);",
            "__builtin_memcpy(fic_b + 4, &(fic_v.msg.length), 2);",
            "__builtin_memcpy(fic_b + 8, &(fic_v.msg.offset), 4);",
            "(void)fi_send(d2i, fic_b, sizeof fic_b);",
        ] {
            assert!(c.contains(line), "missing {line:?} in\n{c}");
        }
        // 0x1000 bytes: the 16-byte header, then 340 slots of the 12-byte
        // Slot (msg at 4), in the rings table at o2d's id (0).
        assert!(c.contains("const struct fi_ring fic_rings[64] = {\n    [0] = { (void *)0x"));
        assert!(c.contains(", 340u, 12u }, /* o2d in `ring_a` */"));
        assert!(c.contains("fic_trace(FIC_EV_SEND, d2i, 0);"));
        assert!(!c.contains("(uint64_t)(pkt)"));
    }

    #[test]
    fn binder_reused_at_another_type_is_rejected() {
        let fis = "struct Slot { flags: uint16; }\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain b(20);\n\
                   ProtectionDomain dd(30);\n\
                   MemoryRegion ring_a(0x1000);\n\
                   MemoryRegion ring_b(0x1000);\n\
                   Chan o2d = a --> dd via ring_a<Slot>;\n\
                   Chan d2i = dd --> b via ring_b<uint8>;";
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
        // The typed AST rejects it before the C backend's own check.
        assert!(
            err.contains("receive binder 'm' is bound on 'o2d' as 'Slot' but on 'd2i' as 'uint8'"),
            "got: {err}"
        );
    }

    #[test]
    fn a_buffer_region_has_no_loader_symbols() {
        let fis = "struct Slot { flags: uint16; }\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain dd(30);\n\
                   ProtectionDomain other(40);\n\
                   MemoryRegion ring(0x1000);\n\
                   Chan o2d = a --> dd via ring<Slot>;\n\
                   Chan x = dd <-> other;";
        let on_o2d = "@bind(microkit.init)\n\
                      proc Init() { Skip; }\n\
                      @bind(microkit.notified)\n\
                      proc Notified() { o2d?p -> Notified(); }";
        let on_x = "@bind(microkit.init)\n\
                    proc Init() { Skip; }\n\
                    @bind(microkit.notified)\n\
                    proc Notified() { x? -> Notified(); }";
        // `a` sends on `o2d` but never uses it: the symbols follow the
        // declaration.
        let on_a = "@bind(microkit.init)\n\
                    proc Init() { Skip; }\n\
                    @bind(microkit.notified)\n\
                    proc Notified() { Skip; }";
        let files = emit(&project(
            fis,
            &[("a", on_a), ("dd", on_o2d), ("other", on_x)],
        ))
        .unwrap();

        // The buffer is filib's alone: its ring is in `fic_rings`, and no
        // `_vaddr`/`_size` symbol names it for a driver.
        for endpoint in ["a.c", "dd.c", "other.c"] {
            let c = unit(&files, endpoint);
            assert!(
                !c.contains("ring_vaddr") && !c.contains("ring_size"),
                "{endpoint}: {c}"
            );
        }
        assert!(unit(&files, "dd.c").contains("/* o2d in `ring` */"));
    }

    #[test]
    fn a_program_without_both_entry_points_has_no_unit() {
        // `a` binds nothing: every PD is a Microkit PD and must.
        let err = emit(&project(FORWARDER_FIS, &[("a", "")]))
            .expect_err("rejected")
            .to_string();
        assert!(
            err.contains("`a` is missing mandatory kernel entry point(s)"),
            "{err}"
        );
    }

    #[test]
    fn a_mapping_vaddr_is_its_symbol_defined_with_the_laid_out_address() {
        let fis = format!("MemoryRegion mr(0x1000);\n{FORWARDER_FIS}");
        let files = emit(&project(
            &fis,
            &[(
                "dd",
                "Mapping m(mr, \"rw\");\n\
                 x: Address;\n\
                 evt a: x = m.vaddr;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d? -> a -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("x = m_vaddr;"), "{c}");
        assert!(c.contains("uintptr_t m_vaddr = 0x"), "{c}");
        assert!(c.contains("uint64_t m_size = 0x1000;"), "{c}");
        assert!(!c.contains("(m).vaddr"), "{c}");
    }

    #[test]
    fn a_mapping_paddr_is_the_load_patched_symbol_declared_only_when_read() {
        let fis = format!("MemoryRegion mr(0x1000);\n{FORWARDER_FIS}");
        let fi = |body: &str| {
            format!(
                "Mapping m(mr, \"rw\");\n\
                 x: Address;\n\
                 evt a: {body};\n\
                 @bind(microkit.init)\n\
                 proc Init() {{ Skip; }}\n\
                 @bind(microkit.notified)\n\
                 proc Notified() {{ o2d? -> a -> Notified(); }}"
            )
        };
        let files = emit(&project(&fis, &[("dd", &fi("x = m.paddr"))])).unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("uintptr_t m_paddr;"), "{c}");
        assert!(c.contains("x = m_paddr;"), "{c}");

        let files = emit(&project(&fis, &[("dd", &fi("x = m.vaddr"))])).unwrap();
        assert!(!unit(&files, "dd.c").contains("m_paddr"));
    }

    #[test]
    fn computational_choice_with_default() {
        let mut rawast = project(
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
                     o2d? -> Handle();\n\
                     Notified();\n\
                 }\n\
                 proc Handle() {\n\
                     probe -> Skip;\n\
                     [rx] d2i! -> Skip\n\
                  [] [!rx] Div\n\
                  default Skip;\n\
                 }",
            )],
        );
        let files = emit_with(
            &mut rawast,
            "ext.c",
            "#include <stdbool.h>\nbool poll(void);\n",
        )
        .unwrap();
        let c = unit(&files, "dd.c");

        // The helper is inlined at the location its reference reaches.
        assert!(c.contains("FIC_LOC_2, /* Handle */"));
        assert!(run_case_of(c, "FIC_LOC_2").contains("evt_probe();"));
        // The choice is a guard chain with Lean's default guard, then hang.
        let choice = run_case_of(c, "FIC_LOC_3");
        assert!(choice.contains("if (rx) {"), "{choice}");
        assert!(choice.contains("fic_notify(d2i);"));
        assert!(choice.contains("if (!(rx)) {"));
        assert!(choice.contains("if (!(((rx) && (true)) || (((!(rx)) && (true)) || (false)))) {"));
        assert!(choice.contains("at = FIC_LOC_0; continue;"));
        assert!(choice.contains("fic_hang(); /* no edge enabled */"));
        assert!(c.contains("rx = poll();"));
        assert!(c.contains("#include <ext.c>"));
    }

    /// An inlined `.c` import is in the unit's translation unit, so the
    /// unit declares filib's ring and its calls only after it: a driver
    /// reaches a channel only through `!` and `?`.
    #[test]
    fn the_ring_calls_are_declared_after_the_imports() {
        let mut rawast = project(
            BUFFERED_FORWARDER_FIS,
            &[(
                "dd",
                "rx: bool;\n\
                 evt probe: rx = extc.poll();\n\
                 import \"ext.c\" as extc;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> probe -> d2i!pkt -> Notified(); }",
            )],
        );
        let files = emit_with(
            &mut rawast,
            "ext.c",
            "#include <stdbool.h>\nbool poll(void);\n",
        )
        .unwrap();
        let c = unit(&files, "dd.c");
        let import = c.find("#include <ext.c>").expect("imports");
        assert!(import < c.find("struct fi_ring {").expect("declares the ring"));
        assert!(import < c.find("bool fi_send(").expect("declares fi_send"));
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
                 proc Notified() { o2d? -> Div; }",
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
                 proc Notified() { o2d? -> Drain(); Notified(); }\n\
                 proc Drain() {\n\
                     [done] Skip\n\
                  default (d2i! -> Drain());\n\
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
                 proc Notified() { o2d? -> Step(); Notified(); }\n\
                 proc Step() { a -> Skip [] [b] d2i! -> Skip default Skip; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let step = run_case_of(c, "FIC_LOC_2");
        assert!(
            step.contains("evt_a();\n            at = FIC_LOC_0; continue;"),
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
                 proc Loop() { [g] o2d? -> Loop() [] [!g] a -> Loop(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let head = run_case_of(c, "FIC_LOC_0");
        assert!(head.contains("if (!(g)) {"));
        assert!(
            head.contains("evt_a();\n                at = FIC_LOC_0; continue;"),
            "{head}"
        );
        assert!(head.contains("/* mixed location: park after the computation */"));
        assert!(head.contains("fic_loc = FIC_LOC_0; return;"));
        // The receive's guard is evaluated at dispatch time.
        assert!(notified_of(c).contains("if ((g) && ch == (microkit_channel)o2d) {"));
    }

    /// filib's precondition: every `fi_send`/`fi_recv` names a channel whose
    /// `fic_rings` entry the unit fills, and an unbuffered send is
    /// `fic_notify`.
    #[test]
    fn every_channel_call_has_its_ring() {
        let files = emit(&project(
            BUFFERED_FORWARDER_FIS,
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
        let table = c.split("fic_rings[64] = {").nth(1).expect("table");
        let table = table.split("};").next().unwrap();
        let mut calls = 0;
        for call in ["fi_send(", "fi_recv("] {
            for rest in c.split(call).skip(1) {
                let chan = rest.split(',').next().unwrap();
                if chan.contains("microkit_channel") {
                    continue; // the prototype
                }
                calls += 1;
                assert!(
                    table.contains(&format!("/* {chan} in `")),
                    "{chan}: {table}"
                );
            }
        }
        assert_eq!(calls, 2, "{c}");
    }

    /// `c.ready` in the guard of a receive the PD waits on asks on an empty
    /// ring (`fi_ready_or_ask`), so a send wakes the PD; as a value it only
    /// looks (`fi_ready`).
    #[test]
    fn a_ready_in_the_guard_of_a_wait_asks_and_elsewhere_looks() {
        let files = emit(&project(
            BUFFERED_JOIN_FIS,
            &[(
                "dd",
                "seen: bool;
                 evt note: seen = left.ready;
                 @bind(microkit.init)
                 proc Init() { Skip; }
                 @bind(microkit.notified)
                 proc Notified() {
                     [left.ready && right.ready] left?x -> right?y -> note -> Notified();
                 }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(
            notified_of(c).contains(
                "if (((fi_ready_or_ask(left)) && (fi_ready_or_ask(right))) && fi_recv(left, &x, sizeof x)) {"
            ),
            "{c}"
        );
        assert!(c.contains("seen = fi_ready(left);"), "{c}");
    }

    /// A take is a step: its location reads the ring once for all its
    /// guards, takes inline, and is no resume point; a join's later receive
    /// is a take too.
    #[test]
    fn a_take_runs_inline_on_one_look_at_its_ring() {
        let files = emit(&project(
            BUFFERED_JOIN_FIS,
            &[(
                "dd",
                "evt drop: {}\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { left?x -> Have(); }\n\
                 proc Have() {\n\
                         [right.ready] right?y -> Notified()\n\
                      [] [!right.ready] drop -> Notified();\n\
                 }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let have = run_case_of(c, "FIC_LOC_2");
        assert_eq!(have.matches("fi_ready(right)").count(), 1, "{have}");
        assert!(
            have.contains("bool fic_ready_right = fi_ready(right);"),
            "{have}"
        );
        assert!(have.contains("if (fic_ready_right) {"), "{have}");
        assert!(
            have.contains("if (!fi_recv(right, &y, sizeof y)) {"),
            "{have}"
        );
        assert!(have.contains("if (!(fic_ready_right)) {"), "{have}");
        assert!(!have.contains("fic_loc = FIC_LOC_2"), "{have}");
        assert!(!notified_of(c).contains("case FIC_LOC_2:"), "{c}");

        let files = emit(&project(
            BUFFERED_JOIN_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { [left.ready && right.ready] left?x -> right?y -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let second = run_case_of(c, "FIC_LOC_2");
        assert!(
            second.contains("if (!fi_recv(right, &y, sizeof y)) {"),
            "{second}"
        );
        assert!(!notified_of(c).contains("case FIC_LOC_2:"), "{c}");
    }

    /// A buffered receive beside a `default` is a receive as any other: with
    /// no guard of its own it closes the `default`, and the PD parks there.
    #[test]
    fn a_buffered_receive_beside_a_default_parks() {
        let files = emit(&project(
            BUFFERED_JOIN_FIS,
            &[(
                "dd",
                "evt drop: {}\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { left?x -> Pair(); }\n\
                 proc Pair() { right?y -> Notified() default drop -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(!c.contains("fi_ready(right)"), "{c}");
        let pair = run_case_of(c, "FIC_LOC_2");
        assert!(pair.contains("if (!((true) || (false))) {"), "{pair}");
        assert!(pair.contains("fic_loc = FIC_LOC_2; return;"), "{pair}");
        assert!(
            notified_of(c).contains("if (fi_recv(right, &y, sizeof y)) {"),
            "{c}"
        );
    }

    #[test]
    fn a_buffered_receiver_drains_its_ring_and_keeps_waiting_values() {
        let files = emit(&project(
            BUFFERED_FORWARDER_FIS,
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

        // Each end is in the rings table, over its own mapping; nothing is
        // bound in init().
        assert!(c.contains("    [0] = { (void *)0x"));
        assert!(c.contains(", 4080u, 1u }, /* d2i in `ring_b` */"));
        let init = c.split("void init(void) {").nth(1).expect("init");
        assert!(
            !c.contains("fi_bind") && !init.split("fic_run(").next().unwrap().contains("fic_rings")
        );
        // The dispatch repeats until nothing fires. No arm here tests the
        // notification, so none takes it.
        let notified = notified_of(c);
        assert!(notified.contains("microkit_channel fic_ev = ch;"));
        assert!(notified.contains("} while (fic_more);"));
        assert!(!notified.contains("fic_ev = (microkit_channel)-1;"));
        // A value waiting for a receive is not a dropped event.
        assert!(notified
            .contains("if (fic_ev != (microkit_channel)-1 && !(ch == (microkit_channel)o2d)) {"));
        // A send notifies only if it went in; it traces the value it copied.
        let l2 = run_case_of(c, "FIC_LOC_2");
        assert!(l2.contains("uint8_t fic_v = pkt;"));
        assert!(l2.contains("fic_trace(FIC_EV_SEND, d2i, (uint64_t)fic_v);"));
        assert!(l2.contains("(void)fi_send(d2i, &fic_v, sizeof fic_v);"));
    }

    /// #635: a buffered arm listed first, with a value waiting, fires before
    /// the notification's arm.
    #[test]
    fn a_notification_stays_until_its_arm_takes_it() {
        let files = emit(&project(
            "MemoryRegion ring_a(0x1000);\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain b(20);\n\
             ProtectionDomain dd(30, 42);\n\
             Chan data = a --> dd via ring_a<uint8>;\n\
             Chan poke = b <-> dd;",
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() {\n\
                     data?x -> Skip [] irq?42 -> irq!42 -> Skip [] poke? -> Skip;\n\
                     Notified();\n\
                 }",
            )],
        ))
        .unwrap();
        let notified: String = notified_of(unit(&files, "dd.c"))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        // Source order: the buffered arm is tried first.
        let ring = notified
            .find("if (fi_recv(data, ")
            .expect("the buffered arm");
        let irq = "if (fic_ev == (microkit_channel)irq) { fic_ev = (microkit_channel)-1;";
        let poke = "if (fic_ev == (microkit_channel)poke) { fic_ev = (microkit_channel)-1;";
        assert!(
            ring < notified.find(irq).expect("the IRQ arm takes it"),
            "{notified}"
        );
        assert!(notified.contains(poke), "{notified}");
        // Nothing else clears it: no pass ends by forgetting it.
        assert_eq!(
            notified.matches("fic_ev = (microkit_channel)-1;").count(),
            2
        );
        // One that no arm took is dropped; a debug build reports it.
        assert!(notified.contains(
            "#ifdef FIC_DEBUG /* Not taken: dropped, unless a ring's, whose value waits there. */ \
             if (fic_ev != (microkit_channel)-1 && !(ch == (microkit_channel)data)) \
             { fic_drop(ch); } #endif"
        ));
        // A release build has no counter and no call.
        let c = unit(&files, "dd.c");
        assert!(c.contains("#ifdef FIC_DEBUG\nstatic unsigned fic_dropped;"));
        assert!(c.contains("#else\n#define fic_drop(ch) ((void)(ch))\n#endif"));
    }

    #[test]
    fn an_unbuffered_unit_has_no_ring() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d? -> d2i! -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(
            !c.contains("fi_send")
                && c.contains("void fic_notify(")
                && c.contains("fic_rings[64] = {{0}};")
        );
        assert!(!c.contains("fic_ev") && !c.contains("fic_more"));
        assert!(notified_of(c).contains("if (ch == (microkit_channel)o2d)"));
        assert!(notified_of(c).contains("fic_run(FIC_LOC_2); return;"));
    }

    #[test]
    fn blocking_choice_dispatches_both_channels() {
        let files = emit(&project(
            BUFFERED_JOIN_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() {\n\
                     left?x -> Skip\n\
                  [] right?y -> Skip;\n\
                     Notified();\n\
                 }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (fi_recv(left, "));
        assert!(dispatch.contains("if (fi_recv(right, "));
        // Both arms live under the one resume point.
        assert_eq!(dispatch.matches("case FIC_LOC_").count(), 1);
        assert!(c.contains("static uint8_t x; /* receive binder on left */"));
        assert!(c.contains("static uint8_t y; /* receive binder on right */"));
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
                 proc Notified() { Wait(); d2i! -> Skip; }\n\
                 proc Wait() { o2d? -> Skip; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(notified_of(c).contains("fic_run(FIC_LOC_2); return;"));
        let after = run_case_of(c, "FIC_LOC_2");
        assert!(after.contains("fic_notify(d2i);"));
        assert!(after.contains("at = FIC_LOC_1; continue;"));
    }

    #[test]
    fn receive_in_init_is_rejected() {
        let err = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { o2d? -> Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d? -> Notified(); }",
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
                 proc Notified() { o2d? -> bump.total -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("static uint16_t total;"));
        assert!(c.contains("static void evt_bump(uint16_t n);"));
        assert!(c.contains("static void evt_bump(uint16_t n) {"));
        assert!(run_case_of(c, "FIC_LOC_2").contains("evt_bump(total);"));
    }

    #[test]
    fn units_include_the_data_layer() {
        let rawast = project(
            "struct Rbd { flags: uint16; length: uint16; addr: uint32; }\n\
             const RBD_COUNT: uint = 64;\n\
             ProtectionDomain a(10);",
            &[(
                "a",
                "@bind(microkit.init) proc Init() { Skip; }\n\
                 @bind(microkit.notified) proc Notified() { Skip; }",
            )],
        );
        let files = emit(&rawast).unwrap();
        // Units include the data layer; it is not one of their files.
        assert!(unit(&files, "a.c").contains("#include \"gen/types.h\""));
        assert!(files
            .iter()
            .all(|f| Path::new(&f.name).extension().is_some_and(|x| x == "c")));
    }

    #[test]
    fn system_header_is_gen_types_h_whatever_the_fis_is_named() {
        let mut rawast = project(
            "struct Packet { id: uint32; }\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain dd(30);\n\
             Chan o2d = a <-> dd;",
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d? -> Notified(); }",
            )],
        );
        rawast.system.filename = "proj/dd.fis".into();
        let files = emit(&rawast).unwrap();
        // Stub and program units both pull in the one system header.
        assert!(unit(&files, "a.c").contains("#include \"gen/types.h\""));
        assert!(unit(&files, "dd.c").contains("#include \"gen/types.h\""));
    }

    #[test]
    fn bind_selects_entry() {
        // `@bind(microkit.notified)` — not the process name or declaration
        // order — selects the notification handler. Here the bound handler
        // is declared second and named `Handler`; `Other` is never
        // referenced, so nothing of it is generated.
        let files = emit(&project(
            BUFFERED_JOIN_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 proc Other() { left?x -> Other(); }\n\
                 @bind(microkit.notified)\n\
                 proc Handler() { right?y -> Handler(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("FIC_LOC_0, /* Handler */"));
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (fi_recv(right, "));
        assert!(!dispatch.contains("fi_recv(left, "));
        assert!(c.contains("static uint8_t y; /* receive binder on right */"));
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
                 proc Notified() { irq?42 -> o2d! -> irq!42 -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "eth.c");
        // The IRQ takes the PD's first id; the channel the next.
        assert!(c.contains("uint64_t irq = 0; /* IRQ channel id */"));
        assert!(c.contains("uint64_t o2d = 1; /* channel id */"));
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (ch == (microkit_channel)irq)"));
        assert!(dispatch.contains("fic_trace(FIC_EV_IRQ_AWAIT, irq, 42);"));
        assert!(c.contains("microkit_irq_ack((microkit_channel)irq);"));
    }

    #[test]
    fn init_graph_runs_before_the_handler() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { d2i! -> Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d? -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let boot = run_case_of(c, "FIC_LOC_INIT_0");
        assert!(boot.contains("fic_notify(d2i);"));
        assert!(boot.contains("at = FIC_LOC_INIT_1; continue;"));
    }

    #[test]
    fn pancake_import_declares_the_called_exports_and_sets_up_cakeml() {
        let mut rawast = project(FORWARDER_FIS, &[("dd", PANCAKE_PD)]);
        let files = emit_with_pancake(
            &mut rawast,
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
}
