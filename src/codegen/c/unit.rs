//! The interim C backend: each protection domain's `fir::Orchestration`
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
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};

use crate::ast::{EvtDecl, Import, Program, ProtectionDomainDecl, Statement, System, Type};
use crate::fir::{flatten_pd, Orchestration};
use crate::foreign::c::header::{c_decl, c_decl_ty, c_ty, header_guard};
use crate::foreign::c::C;
use crate::foreign::calls::collect_calls;
use crate::foreign::export::skeleton;
use crate::foreign::Header;
use crate::pass::const_eval::ConstEnv;

use super::machine::{
    binders, blocks, c_call, c_expr, graphs, indent, init_entry, member, notified_entry, run_fn,
};
use crate::symtab::{ProgramScope, Scope, SymbolTable};
use crate::ty::context::TypingContext;
use crate::ty::Ty;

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

    let has_data = !system.structs.is_empty() || !system.consts.is_empty();
    let data_header = has_data.then(|| DATA_HEADER.to_string());

    for pd in &system.protection_domains {
        let program = table.program(&pd.name);
        if let Some(p) = program {
            if !p.structs.is_empty() {
                files.push(CFile {
                    name: format!("{}_types.h", pd.name),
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

/// How C includes the data layer ([`crate::foreign::export`] writes it).
pub const DATA_HEADER: &str = "gen/types.h";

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
    let origin = format!("— types local to `{pd_name}`");
    skeleton(&C, &header_guard(pd_name), &origin, |out| {
        if let Some(h) = data_header {
            let _ = writeln!(out, "#include \"{h}\"\n");
        }
        let sizes = env.local_struct_sizes.get(pd_name);
        for s in &program.structs {
            C.structure(out, s, sizes.and_then(|m| m.get(&s.name)));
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
                // (`codegen/build.rs`); declared by `pancake_section` below.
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
        for v in decl.body.decls() {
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
