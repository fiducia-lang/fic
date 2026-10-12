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
//!   `notified` graph is receive-headed (`pass::welltyped::check_recv_headed`),
//!   which keeps `fic_run` from spinning at the head.
//! - Unbuffered `Chan` carries no payload at runtime (Microkit notify is a
//!   bare signal); receive binders are bound to `0`, matching the XTA
//!   backend so differential testing over `Σ_c` stays aligned. Payload
//!   transport arrives with buffered channels.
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

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};

use crate::ast::Type;
use crate::ccfg::{flatten_pd, Orchestration};
use crate::foreign::c::header::{c_decl, c_decl_ty, c_ty, header_guard};
use crate::foreign::c::C;
use crate::foreign::calls::call_sites;
use crate::foreign::export::skeleton;
use crate::foreign::{ForeignLang, ForeignModules, Header};
use crate::pass::const_eval::ConstEnv;
use crate::rast::{self, Callee, EventDecl, LocalKind, ProgramView, Rast, Stmt};

use super::names::{CView, Spelling};
use crate::ty::context::TypingContext;
use crate::ty::Ty;

use super::machine::{
    binders, blocks, c_expr, graphs, indent, init_entry, member, notified_entry, run_fn,
};

/// One generated output file.
#[derive(Debug)]
pub struct CFile {
    /// File name relative to the generated-sources directory
    /// (e.g. `eth_outer.c`, `dd_types.h`).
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
/// translation unit per protection domain, and `<pd>_types.h` for each PD
/// whose program declares local structs. The units include [`DATA_HEADER`].
///
/// Kernel entry points are selected by `@bind` (see
/// [`crate::microkit`]): the process bound to `microkit.init`
/// becomes `init()`, and the one bound to `microkit.notified` becomes the
/// `notified()` event loop. The process *name* is not special.
///
/// # Errors
///
/// A PD that does not bind both entry points, an `init` process that
/// receives, a receive binder bound at two types, a Rust import,
/// or a variable whose type does not lower.
pub fn generate(
    rast: &Rast,
    foreign: &ForeignModules,
    env: &ConstEnv,
    types: &TypingContext,
) -> Result<Vec<CFile>> {
    let mut files = Vec::new();
    let has_data = !rast.structs.is_empty() || !rast.consts.is_empty();
    let data_header = has_data.then(|| DATA_HEADER.to_string());

    for (id, pd) in rast.pds.iter_enumerated() {
        let content = match rast.program(id) {
            Some(program) => {
                let names = ProgramView {
                    rast,
                    program,
                    foreign,
                };
                if !program.structs.is_empty() {
                    files.push(CFile {
                        name: format!("{}_types.h", pd.name),
                        content: pd_types_header(names, env, data_header.as_deref()),
                    });
                }
                pd_unit(names, data_header.as_deref(), env, types)?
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

/// How C includes the data layer ([`crate::foreign::export`] writes it).
pub const DATA_HEADER: &str = "gen/types.h";

/// Render one PD's program-local types header: structs declared at the top
/// level of the PD's `.fi`, included by the PD's generated unit and
/// importable by that PD's hand-written driver code. Includes the system
/// types header (`data_header`) when the system declares a data layer, since
/// local struct fields may reference system structs.
fn pd_types_header(names: ProgramView<'_>, env: &ConstEnv, data_header: Option<&str>) -> String {
    let pd_name = names.rast.pds[names.program.pd].name.as_str();
    let origin = format!("— types local to `{pd_name}`");
    skeleton(&C, &header_guard(pd_name), &origin, |out| {
        if let Some(h) = data_header {
            let _ = writeln!(out, "#include \"{h}\"\n");
        }
        let sizes = env.local_struct_sizes.get(pd_name);
        for s in names.program.structs.iter() {
            let decl = names.written_struct(s);
            C.structure(out, &decl, sizes.and_then(|m| m.get(&s.name)));
        }
    })
}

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

fn pd_unit(
    view: ProgramView<'_>,
    data_header: Option<&str>,
    env: &ConstEnv,
    types: &TypingContext,
) -> Result<String> {
    let spelling = Spelling::new(view);
    let names = CView {
        view,
        spelling: &spelling,
    };
    let (rast, resolved) = (names.rast, names.program);
    let pd = &rast.pds[resolved.pd];
    let imports = &resolved.imports;
    let orchestration = flatten_pd(rast, resolved)?;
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
    if !resolved.structs.is_empty() {
        let _ = writeln!(out, "#include \"{}_types.h\"", pd.name);
    }
    out.push('\n');

    out.push_str(&loader_symbols(names));
    out.push_str(&machine_state(names, &orchestration, env, types)?);
    out.push_str(&runtime(&pd.name));
    out.push_str(&prototypes(names, types)?);

    let mut includes = String::new();
    for import in imports.iter() {
        let path = import.path.display();
        let _ = match import.lang {
            // Separate driver: its `.c` is compiled and linked alongside.
            ForeignLang::C if import.header => writeln!(includes, "#include \"{path}\""),
            // Inlined driver. Angle form, so an import named like the PD
            // resolves to the project directory, not `build/gen/`.
            ForeignLang::C => writeln!(includes, "#include <{path}>"),
            // No `#include`: CakeML compiles it to its own object, declared
            // in `pancake_section`.
            ForeignLang::Pancake => continue,
        };
    }
    if !includes.is_empty() {
        let _ = write!(out, "/* ── Imported driver ── */\n{includes}\n");
    }

    let pancake = imports.iter().any(|i| i.lang == ForeignLang::Pancake);
    if pancake {
        out.push_str(&pancake_section(names.view, types)?);
    }

    if !resolved.events.is_empty() {
        out.push_str("/* ── Computation events ── */\n");
        for evt in resolved.events.iter() {
            out.push_str(&evt_fn(names, evt, types)?);
            out.push('\n');
        }
    }

    out.push_str(&run_fn(names, &orchestration, types));

    out.push_str("/* ── Microkit entry points ── */\n");
    out.push_str(&init_entry(&pd.name, &orchestration, pancake));
    out.push('\n');
    out.push_str(&notified_entry(names, &orchestration.notified, types));

    Ok(out)
}

/// The platform's symbols, non-`static` and non-`const` so drivers can
/// `extern` them: each channel's id in this PD (the channel's name), the
/// IRQ's (`irq`), each mapping's and buffer's `_vaddr`/`_size`, all defined
/// with the values fic allocated; and the one only the loader knows,
/// patched in: `m_paddr` for each mapping the program reads `m.paddr` of.
/// A symbol whose name C or the unit already has is `var_<name>`.
fn loader_symbols(names: CView<'_>) -> String {
    let (rast, id) = (names.rast, names.program.pd);
    let mut out = String::from("/* ── Platform symbols ── */\n");
    for (chan, ch) in rast.chans.iter_enumerated() {
        let end = if ch.sender.pd == id {
            ch.sender
        } else if ch.receiver.pd == id {
            ch.receiver
        } else {
            continue;
        };
        let _ = writeln!(
            out,
            "uint64_t {} = {}; /* channel id */",
            names.c_chan(chan),
            end.id
        );
        // The buffer region is mapped into both endpoints, at each end's own
        // vaddr; its symbols are named after the region.
        if let Some(buffer) = &ch.buffer {
            let _ = writeln!(
                out,
                "uintptr_t {} = {:#x}; /* buffer of `{}` */\nuint64_t {} = {:#x};",
                names.c_region(buffer.region, "vaddr"),
                end.vaddr.expect("a buffer is mapped at each end"),
                ch.name,
                names.c_region(buffer.region, "size"),
                rast.mrs[buffer.region].size.value()
            );
        }
    }
    if let Some(irq) = rast.irq_ids[id] {
        let _ = writeln!(out, "uint64_t irq = {irq}; /* IRQ channel id */");
    }
    let paddrs = names.program.paddrs();
    for (id, m) in names.program.mappings.iter_enumerated() {
        let _ = writeln!(
            out,
            "uintptr_t {} = {:#x}; /* mapping `{}` */\nuint64_t {} = {:#x};",
            names.c_mapping(id, "vaddr"),
            m.vaddr,
            m.name,
            names.c_mapping(id, "size"),
            rast.mrs[m.region].size.value()
        );
        if paddrs.contains(&id) {
            let _ = writeln!(
                out,
                "uintptr_t {}; /* its region's physical address */",
                names.c_mapping(id, "paddr")
            );
        }
    }
    out.push('\n');
    out
}

/// The location enum, the resume point, and all static state: globals (Γ),
/// hoisted process-body declarations, and receive binders (Σ(c)).
fn machine_state(
    names: CView<'_>,
    orchestration: &Orchestration,
    env: &ConstEnv,
    types: &TypingContext,
) -> Result<String> {
    let pd = names.rast.pds[names.program.pd].name.as_str();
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
    let mut seen: HashSet<String> = HashSet::new();
    for v in names.program.globals.iter() {
        let c = names.spelling.var(&v.name);
        if seen.insert(c.to_string()) {
            let ty = types
                .var_ty(pd, &v.name)
                .ok_or_else(|| anyhow!("{pd}: variable `{}` has no type", v.name))?;
            let _ = writeln!(out, "static {};", c_decl_ty(ty, &c));
        }
    }
    for decl in names.program.processes.iter() {
        for v in decl.locals.iter().filter(|v| v.kind == LocalKind::Decl) {
            let c = names.c_local(v);
            if seen.insert(c.to_string()) {
                let written = names.written(v.ty.as_ref().expect("a declaration has a type"));
                let ty = Ty::from_surface(&written, &env.const_values)
                    .map_err(|e| anyhow!("{pd}: variable `{}`: {e}", v.name))?;
                let _ = writeln!(out, "static {};", c_decl_ty(&ty, &c));
            }
        }
    }
    let mut bound: HashMap<&str, (&str, &Ty)> = HashMap::new();
    for (chan, binder) in binders(names, &orchestration.notified) {
        let var = binder.name.as_str();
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
                let c = names.c_local(binder);
                if seen.insert(c.to_string()) {
                    let _ = writeln!(
                        out,
                        "static {}; /* receive binder on {chan} */",
                        c_decl_ty(ty, &c)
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
fn prototypes(names: CView<'_>, types: &TypingContext) -> Result<String> {
    let mut out = String::from("/* ── Forward declarations ── */\n");
    for evt in names.program.events.iter() {
        let _ = writeln!(
            out,
            "static void {}({});",
            names.spelling.event(&evt.name),
            params(names, evt, types)?
        );
    }
    out.push_str("static void fic_run(enum fic_loc_t at);\n\n");
    Ok(out)
}

/// Render a computation event as a C function. Carriers become
/// parameters; the body's assignments and calls translate directly.
fn evt_fn(names: CView<'_>, evt: &EventDecl, types: &TypingContext) -> Result<String> {
    let mut body = String::new();
    for stmt in &evt.body {
        let line = match stmt {
            Stmt::Decl(id) => {
                let local = &evt.locals[*id];
                let ty = names.written(local.ty.as_ref().expect("a declaration has a type"));
                // Aggregates (structs, arrays) zero-init with `{0}`; scalars `0`.
                let init = if matches!(ty, Type::Primitive(_)) {
                    "0"
                } else {
                    "{0}"
                };
                format!("{} = {init};", c_decl(&ty, &names.c_local(local)))
            }
            Stmt::Assign { target, rhs, .. } => format!(
                "{} = {};",
                names.c_var(&evt.locals, *target),
                c_expr(names, &evt.locals, rhs)
            ),
            Stmt::Call(call) => format!("{};", c_expr(names, &evt.locals, call)),
        };
        body.push_str(&line);
        body.push('\n');
    }
    if body.is_empty() {
        body.push_str("/* no statements */\n");
    }
    Ok(format!(
        "static void {}({}) {{\n{}}}\n",
        names.spelling.event(&evt.name),
        params(names, evt, types)?,
        indent(&body, 1)
    ))
}

/// Render an event's carrier list as a C parameter list: names from the
/// declaration, types from the event's signature.
fn params(names: CView<'_>, evt: &EventDecl, types: &TypingContext) -> Result<String> {
    if evt.carriers.is_empty() {
        return Ok("void".to_string());
    }
    let pd = &names.rast.pds[names.program.pd].name;
    let sig = types
        .event_sig(pd, &evt.name)
        .ok_or_else(|| anyhow!("{pd}: event `{}` has no signature", evt.name))?;
    Ok(sig
        .iter()
        .zip(&evt.carriers)
        .map(|(ty, carrier)| c_decl_ty(ty, &names.c_local(&evt.locals[*carrier])))
        .collect::<Vec<_>>()
        .join(", "))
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
fn pancake_section(names: ProgramView<'_>, types: &TypingContext) -> Result<String> {
    let ProgramView {
        rast,
        program,
        foreign,
    } = names;
    let pd = rast.pds[program.pd].name.as_str();
    let pancake = |i: &&rast::Import| i.lang == ForeignLang::Pancake;
    // Over every export, called or not: cake compiles the whole file.
    for import in program.imports.iter().filter(pancake) {
        let alias = &import.alias;
        let Some(module) = foreign.get(&rast.modules[import.module]) else {
            continue;
        };
        for f in &module.ffi {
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
    for site in call_sites(program) {
        let Callee { import, function } = *site.callee;
        let import = &program.imports[import];
        if !pancake(&import) {
            continue;
        }
        let alias = &import.alias;
        let module = foreign
            .get(&rast.modules[function.module])
            .ok_or_else(|| anyhow!("{pd}: the Pancake module of `{alias}` was not loaded"))?;
        let name = &module.ffi[function.index as usize].name;
        if !declared.insert(name.as_str()) {
            continue;
        }
        let f = types
            .foreign_ty(pd, alias, name)
            .ok_or_else(|| anyhow!("{pd}: no C signature for Pancake function `{alias}.{name}`"))?;
        let ret = f.ret.as_ref().map_or_else(|| "void".to_string(), c_ty);
        let params = if f.params.is_empty() {
            "void".to_string()
        } else {
            f.params.iter().map(c_ty).collect::<Vec<_>>().join(", ")
        };
        let _ = writeln!(out, "{ret} {name}({params});");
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use crate::ast::{Fiducia, PdProgram};
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::parser::{parse_foreign, parse_program, parse_system};
    use crate::pass::const_eval::project as project_consts;
    use crate::pass::tyctx::project as project_types;
    use crate::rast::build as build_rast;
    use crate::tast::build as build_tast;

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

    /// The front end over `foreign`, then the C files.
    fn generated(fiducia: &Fiducia, foreign: &ForeignModules) -> Result<Vec<CFile>> {
        let (rast, _) = build_rast(fiducia, foreign).expect("resolved AST");
        let (tast, _) = build_tast(&rast, foreign).map_err(|e| anyhow!("{e}"))?;
        let env = project_consts(&tast);
        let types = project_types(&tast, foreign);
        generate(&rast, foreign, &env, &types)
    }

    /// The C files, every import resolved to its written path.
    fn emit(fiducia: &Fiducia) -> Result<Vec<CFile>> {
        let mut fiducia = fiducia.clone();
        for pd in &mut fiducia.programs {
            pd.program.resolve_imports_as_written();
        }
        generated(&fiducia, ForeignModules::none())
    }

    /// As [`emit`], with `io.pnk` read as a Pancake module and every
    /// import resolved to its written path, as the driver would.
    fn emit_with_pancake(fiducia: &mut Fiducia, pnk: &str) -> Result<Vec<CFile>> {
        emit_with(fiducia, "io.pnk", pnk)
    }

    /// As [`emit`], with `source` read as the imported file `path` (a
    /// `.pnk` by the Pancake reader, a `.c` or `.h` through libclang) and
    /// every import resolved to its written path, as the driver would.
    fn emit_with(fiducia: &mut Fiducia, path: &str, source: &str) -> Result<Vec<CFile>> {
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
        for pd in &mut fiducia.programs {
            for import in &mut pd.program.imports {
                import.set_resolved(import.path().to_path_buf());
            }
        }
        generated(fiducia, &store)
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
             o2d?pkt -> Handle(pkt);\n\
             Notified();\n\
         }\n\
         proc Handle(pkt: uint8) {\n\
             hello -> bump -> Skip;\n\
             [io.more(x) != 0] d2i!pkt -> Skip\n\
          default Skip;\n\
         }";

    #[test]
    fn a_name_c_already_has_is_renamed() {
        let mut fiducia = project(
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
                 proc Notified() { c?v -> bump.n -> Notified(); }",
            )],
        );
        let files = emit_with_pancake(
            &mut fiducia,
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
        // Channel ids are globals defined with this PD's ids.
        assert!(c.contains("uint64_t o2d = 0; /* channel id */"));
        assert!(c.contains("uint64_t d2i = 1; /* channel id */"));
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
                   MemoryRegion ring_a(0x1000);\n\
                   MemoryRegion ring_b(0x1000);\n\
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
                   MemoryRegion ring_a(0x1000);\n\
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
        // The typed AST rejects it before the C backend's own check.
        assert!(
            err.contains("receive binder 'm' is bound on 'o2d' as 'Slot' but on 'd2i' as 'uint8'"),
            "got: {err}"
        );
    }

    #[test]
    fn buffer_region_loader_symbols_on_endpoints_only() {
        let fis = "struct Slot { flags: uint16; }\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain dd(30);\n\
                   ProtectionDomain other(40);\n\
                   MemoryRegion ring(0x1000);\n\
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
            assert!(c.contains("uintptr_t ring_vaddr = 0x"), "{endpoint}: {c}");
            assert!(c.contains("/* buffer of `o2d` */"), "{endpoint}");
            assert!(c.contains("uint64_t ring_size = 0x1000;"), "{endpoint}");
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
                 proc Notified() { o2d?p -> a -> Notified(); }",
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
                 proc Notified() {{ o2d?p -> a -> Notified(); }}"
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
        let mut fiducia = project(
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
                     o2d?pkt -> Handle(pkt);\n\
                     Notified();\n\
                 }\n\
                 proc Handle(pkt: uint8) {\n\
                     probe -> Skip;\n\
                     [rx] d2i!pkt -> Skip\n\
                  [] [!rx] Div\n\
                  default Skip;\n\
                 }",
            )],
        );
        let files = emit_with(
            &mut fiducia,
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
                 proc Notified() { o2d?pkt -> Drain(pkt); Notified(); }\n\
                 proc Drain(pkt: uint8) {\n\
                     [done] Skip\n\
                  default (d2i!pkt -> Drain(pkt));\n\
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
                 proc Notified() { o2d?x -> Step(x); Notified(); }\n\
                 proc Step(x: uint8) { a -> Skip [] [b] d2i!x -> Skip default Skip; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let step = run_case_of(c, "FIC_LOC_2");
        assert!(
            step.contains("evt_a();\n            at = FIC_LOC_1; continue;"),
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
            head.contains("evt_a();\n                at = FIC_LOC_0; continue;"),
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
        assert!(c.contains("static void evt_bump(uint16_t n);"));
        assert!(c.contains("static void evt_bump(uint16_t n) {"));
        assert!(run_case_of(c, "FIC_LOC_2").contains("evt_bump(total);"));
    }

    #[test]
    fn units_include_the_data_layer() {
        let fiducia = project(
            "struct Rbd { flags: uint16; length: uint16; addr: uint32; }\n\
             const RBD_COUNT: uint = 64;\n\
             ProtectionDomain a(10);",
            &[],
        );
        let files = emit(&fiducia).unwrap();
        // Units include the data layer; it is not one of their files.
        assert!(unit(&files, "a.c").contains("#include \"gen/types.h\""));
        assert!(!files
            .iter()
            .any(|f| f.name.contains("types.h") && f.name != "a_types.h"));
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
        assert!(h.contains("#include \"gen/types.h\""));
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
        assert!(!h.contains("gen/types.h"));
        assert!(h.contains("_Static_assert(sizeof(struct Rbd) == 2"));
        let c = unit(&files, "dd.c");
        assert!(c.contains("#include \"dd_types.h\""));
        assert!(!c.contains("gen/types.h"));
    }

    #[test]
    fn system_header_is_gen_types_h_whatever_the_fis_is_named() {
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
        fiducia.system.filename = "proj/dd.fis".into();
        let files = emit(&fiducia).unwrap();
        // Stub and program units, plus the PD-local header, all pull in
        // the one system header.
        assert!(unit(&files, "a.c").contains("#include \"gen/types.h\""));
        assert!(unit(&files, "dd.c").contains("#include \"gen/types.h\""));
        assert!(unit(&files, "dd_types.h").contains("#include \"gen/types.h\""));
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
