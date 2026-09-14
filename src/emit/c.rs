//! Direct Fiducia AST → C backend (the interim walk sanctioned in #190).
//!
//! Generates one freestanding C translation unit per protection domain,
//! driving Microkit's event loop: each PD becomes a run-to-completion
//! state machine whose *locations* are the blocking points (channel
//! receives and IRQ awaits) and whose code between locations executes
//! atomically inside `notified()`.
//!
//! This is deliberately the symmetric twin of the AST → XTA walk in
//! `uppaal/lower.rs` — same control-flow flattening, different printer.
//! When the typed EFSM IR (#190) lands, both walks move behind it and
//! become the migration trace-oracle (#104).
//!
//! ## Translation scheme
//!
//! | Fiducia construct | C |
//! |---|---|
//! | `@bind(microkit.init)` process | body of `void init(void)`, then arms the event loop |
//! | `@bind(microkit.notified)` process | location enum + `void notified(microkit_channel)` dispatch |
//! | `c?x -> ρ` | location; on `notified(ch == c)`: bind, run ρ to the next location |
//! | `c!e -> ρ` | `microkit_notify(c)` inline (async send never blocks) |
//! | `irq?N -> ρ` | location; dispatch on the PD's `irq_ch` |
//! | `irq!N -> ρ` | `microkit_irq_ack(irq_ch)` inline |
//! | `evt -> ρ` | call to the generated `fic_evt_<name>()` function |
//! | `[g] ρ₁ [] ... default ρd` | `if / else if / else` chain (WF3 disjointness) |
//! | `[g] ρ` (bare) | `if (g) { ρ } else { fic_hang(); }` — a false guard blocks |
//! | `Div` | `fic_hang()` — diagnostic print, then spin (Ω) |
//! | `Skip` | fall through to the continuation |
//! | computational `proc P` | `static void fic_proc_P(void)`; tail self-recursion → loop |
//! | blocking `proc P` (tail-called) | `static void fic_run_P(void)` re-arming its head location |
//!
//! ## Design restrictions (interim)
//!
//! - A process containing a receive (a *blocking* process) may only be
//!   invoked in tail position — its continuation would otherwise need a
//!   return stack across activations (deferred to the EFSM IR).
//! - Unbuffered `Chan` carries no payload at runtime (Microkit notify is
//!   a bare signal); receive binders are bound to `0`. This matches the
//!   XTA backend, which also drops payloads on rendezvous channels, so
//!   differential testing over the channel alphabet `Σ_c` stays aligned.
//!   Payload transport arrives with buffered channels (Algorithm 1 rings).
//! - Imported C files are textually `#include`d into the generated unit
//!   (single translation unit): driver functions need no hand-written
//!   prototypes and argument types are checked by the C compiler against
//!   the real definitions. The prefixes `fic_`, `fic_evt_`, `fic_proc_`,
//!   and `fic_run_` are reserved for generated code.
//! - Imported Pancake files (`.pnk`) are compiled separately by `cake` and
//!   linked in. Their `export fun`s take up to four machine words and
//!   return one, so the unit declares `extern uint64_t f(uint64_t, …)` per
//!   called function (no header needed), carries the small `CakeML` runtime
//!   glue, and calls `cml_main()` once at the top of `init()` — only then
//!   may exported functions be called (`--main_return=true`).
//! - Emitted C stays in the `CompCert` subset (assignments, `switch`,
//!   calls, fixed-size types) to keep the verified-backend door open.
//!
//! ## Trace hook (#104)
//!
//! Compiling with `-DFIC_TRACE` enables a ring log of
//! `(kind, channel, value)` observable events — the shared alphabet for
//! execution-vs-UPPAAL differential testing.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{anyhow, bail, Result};

use crate::ast::{
    BinaryOp, CExpr, CommKind, Event, EvtDecl, Expr, ExprKind, Fiducia, Import, IrqKind, Lit,
    PdProgram, PrimitiveType, Process, ProcessDecl, Program, ProtectionDomainDecl, Statement,
    StructDecl, System, Type, UnaryOp, VarDecl,
};
use crate::eval::fold::ConstValue;
use crate::pancake::calls::collect_calls;
use crate::pancake::{has_pancake_imports, pancake_imports, types_pnk, types_pnk_name};
use crate::pass::data::DataEnv;
use crate::platform::microkit::EntryPoints;

/// Continuation marking the termination of a handler process: the
/// machine parks and subsequent events are dropped.
const DONE: &str = "fic_loc = FIC_LOC_DONE;\n";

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
/// program declares local structs (#239).
///
/// Kernel entry points are selected by `@bind` (see
/// [`crate::platform::microkit`]): the process bound to `microkit.init`
/// becomes `init()`, and the one bound to `microkit.notified` becomes the
/// `notified()` event loop. The process *name* is not special. Both are
/// mandatory for the Microkit C target; the requirement is enforced by
/// [`crate::platform::microkit::require_entry_points`] in the emit path
/// (not here, so unit tests may call [`generate`] on partial fixtures).
///
/// # Errors
///
/// Returns an error on constructs outside the interim subset (see the
/// module docs): non-tail calls to blocking processes, mixed
/// blocking/computational choices, receives in the boot process, or Rust
/// imports.
pub fn generate(fiducia: &Fiducia, env: &DataEnv) -> Result<Vec<CFile>> {
    let mut files = Vec::new();

    let has_data = !fiducia.system.structs.is_empty() || !fiducia.system.consts.is_empty();
    let stem = system_header_stem(&fiducia.system);
    let data_header = has_data.then(|| format!("{stem}_types.h"));
    if let Some(name) = &data_header {
        files.push(CFile {
            name: name.clone(),
            content: types_header(&fiducia.system, env, &stem),
        });
    }
    // The data layer for Pancake: `#define`s a `.pnk` can `#include`.
    if has_pancake_imports(fiducia) {
        files.push(CFile {
            name: types_pnk_name(&fiducia.system),
            content: types_pnk(&fiducia.system, env),
        });
    }

    for pd in &fiducia.system.protection_domains {
        let program = fiducia.programs.iter().find(|p| p.pd_name == pd.name);
        if let Some(p) = program {
            if !p.program.structs.is_empty() {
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
                    content: pd_types_header(&pd.name, &p.program, env, data_header.as_deref()),
                });
            }
        }
        let content = match program {
            Some(p) => pd_unit(pd, p, &fiducia.system, data_header.as_deref())?,
            None => stub_unit(&pd.name, data_header.as_deref()),
        };
        files.push(CFile {
            name: format!("{}.c", pd.name),
            content,
        });
    }

    Ok(files)
}

/// Stem of the system types header: the `.fis` file's stem (project
/// `datadiode.fis` → `datadiode_types.h`), so the shared header carries the
/// project's name and a PD's local header can only collide when the PD is
/// named after the project itself — rejected in [`generate`]. Falls back to
/// `fic` when the system carries no filename (unit-test fixtures).
pub(crate) fn system_header_stem(system: &System) -> String {
    Path::new(&system.filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("fic")
        .to_string()
}

/// `#include` guard for a generated types header. Filename stems may contain
/// characters that are invalid in a macro name (e.g. `-`); map them to `_`.
pub(crate) fn header_guard(stem: &str) -> String {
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
// <project>_types.h — the data layer (#69)
// ============================================================================

/// Render the shared data-layer header: struct declarations and folded
/// constants from the `.fis`, used by generated units and importable by
/// hand-written driver code. Named after the `.fis` stem (see
/// [`system_header_stem`]).
fn types_header(system: &System, env: &DataEnv, stem: &str) -> String {
    let guard = header_guard(stem);
    let mut out = String::new();
    out.push_str("/* Generated by fic — the system data layer. Do not edit. */\n");
    let _ = writeln!(out, "#ifndef {guard}\n#define {guard}\n");
    out.push_str("#include <stdbool.h>\n#include <stdint.h>\n\n");

    for s in &system.structs {
        render_struct(&mut out, s, env.struct_sizes.get(&s.name));
    }

    for c in &system.consts {
        match env.const_values.get(&c.name) {
            Some(ConstValue::Int(v)) => {
                let _ = writeln!(out, "#define {} {v}", c.name);
            }
            Some(ConstValue::Bool(b)) => {
                let _ = writeln!(out, "#define {} {b}", c.name);
            }
            None => {}
        }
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
    // The compiler computed the packed size (pass/data.rs); if the C
    // ABI pads differently the layouts diverge silently, so fail the
    // C build instead (#122 tracks explicit layout control).
    if let Some(size) = size {
        let _ = writeln!(
            out,
            "_Static_assert(sizeof(struct {}) == {size}, \"fic: struct {} layout\");\n",
            s.name, s.name
        );
    }
}

/// Render one PD's program-local types header (#239): structs declared at
/// the top level of the PD's `.fi`, included by the PD's generated unit and
/// importable by that PD's hand-written driver code. Includes the system
/// types header (`data_header`) when the system declares a data layer, since
/// local struct fields may reference system structs.
fn pd_types_header(
    pd_name: &str,
    program: &Program,
    env: &DataEnv,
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

/// Translation context for one protection domain.
struct PdCtx<'a> {
    pd_name: &'a str,
    /// Declared processes by name.
    procs: HashMap<&'a str, &'a ProcessDecl>,
    /// Names of processes that contain a receive or IRQ await,
    /// transitively through process references.
    blocking: HashSet<String>,
    /// Name of the process bound to `microkit.init` (the `init()` body).
    init_name: &'a str,
    /// Channel name → declared payload type (`via buf<T>`). Receives and
    /// sends on these channels are typed `T` rather than scalar (#201).
    payloads: HashMap<&'a str, &'a Type>,
    /// The PD imports Pancake: `init()` must start the `CakeML` runtime.
    has_pancake: bool,
}

/// The state machine accumulated while walking blocking processes.
#[derive(Default)]
struct Machine {
    /// Locations in creation order. Rendered as `enum fic_loc_t` members
    /// and `switch` cases in `notified()`.
    locations: Vec<Location>,
    /// Bodies of `fic_run_<name>` functions, one per walked blocking
    /// process, in creation order.
    run_fns: Vec<(String, String)>,
    /// Blocking processes already walked (or being walked) — guards the
    /// recursion in `ensure_run`.
    walked: HashSet<String>,
}

/// One blocking point: where `notified()` resumes the machine.
struct Location {
    /// Enum member name, e.g. `FIC_LOC_Notified_0`.
    name: String,
    /// Dispatch arms tried in declaration order.
    arms: Vec<Arm>,
}

/// One dispatch arm of a location.
struct Arm {
    trigger: Trigger,
    /// Optional guard, rendered C expression. Conjoined with the
    /// channel test.
    guard: Option<String>,
    /// Receive binder variable (`c?x`), if any.
    binder: Option<String>,
    /// IRQ number for trace logging (`irq?N`).
    irq: Option<u32>,
    /// Straight-line C running this activation (indent level 0).
    body: String,
}

enum Trigger {
    /// Channel receive: compare `ch` against the patched channel id.
    Chan(String),
    /// IRQ await: compare `ch` against the PD's `irq_ch`.
    Irq,
}

impl Trigger {
    fn test(&self) -> String {
        match self {
            Trigger::Chan(c) => format!("ch == (microkit_channel){c}"),
            Trigger::Irq => "ch == (microkit_channel)irq_ch".to_string(),
        }
    }
}

/// Generate the full C translation unit for one PD.
/// Map channel name → declared payload type, for channels that carry a
/// typed payload (`via buf<T>`). Receive binders on these channels are
/// typed `T` instead of the default `uint64_t` (#201, resolves #154).
fn channel_payloads(system: &System) -> HashMap<&str, &Type> {
    system
        .channels
        .iter()
        .filter_map(|c| {
            let payload = c.buffer.as_ref()?.payload.as_ref()?;
            Some((c.name.as_str(), payload))
        })
        .collect()
}

fn pd_unit(
    pd: &ProtectionDomainDecl,
    program: &PdProgram,
    system: &System,
    data_header: Option<&str>,
) -> Result<String> {
    let p = &program.program;

    // Entry points come from `@bind` (name-agnostic): `microkit.init` is the
    // boot body, `microkit.notified` is the event loop. Both are mandatory —
    // `resolve` errors if either is unbound, so codegen consumes a complete
    // record and never has to reason about a missing entry point.
    let EntryPoints {
        init: init_proc,
        notified: entry,
    } = EntryPoints::resolve(&pd.name, p)?;
    let ctx = PdCtx {
        pd_name: &pd.name,
        procs: p.processes.iter().map(|d| (d.name.as_str(), d)).collect(),
        blocking: classify_blocking(&p.processes),
        init_name: &init_proc.name,
        payloads: channel_payloads(system),
        has_pancake: !pancake_imports(p).is_empty(),
    };

    // ── Walk the processes into machine + computational functions ──────
    let mut machine = Machine::default();
    if ctx.blocking.contains(&entry.name) {
        ensure_run(&ctx, &mut machine, &entry.name)?;
    }

    let mut comp_fns = String::new();
    for decl in &p.processes {
        // The init body is emitted inline in `init()`, not as a comp fn.
        if ctx.init_name == decl.name || ctx.blocking.contains(&decl.name) {
            continue;
        }
        comp_fns.push_str(&comp_fn(&ctx, &mut machine, decl)?);
        comp_fns.push('\n');
    }

    // All walks happen before rendering: init may reference processes,
    // and the location enum must be complete.
    let init_code = init_entry(&ctx, &mut machine, init_proc, entry)?;

    // ── Assemble the unit ───────────────────────────────────────────────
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

    out.push_str(&loader_symbols(pd, program, system));
    out.push_str(&machine_state(&machine, p, &ctx.payloads));
    out.push_str(&runtime(&pd.name));
    out.push_str(&prototypes(&p.events, &p.processes, &ctx, &machine));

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
                    // Legacy inlined form: textually include the driver
                    // source into this translation unit. Angle form:
                    // resolved against -I (the project directory), never
                    // against the generated-sources directory — an import
                    // may share the PD's name.
                    let _ = writeln!(out, "#include <{}>", path.display());
                }
                Import::RustFile { path, .. } => {
                    bail!(
                        "{}: Rust import \"{}\" is not supported by the C backend",
                        pd.name,
                        path.display()
                    );
                }
                Import::PancakeFile { path, alias } => {
                    // Pancake leaf: compiled separately by cake and linked in;
                    // prototypes and runtime glue follow the import list.
                    let _ = writeln!(
                        out,
                        "/* Pancake leaf `{alias}`: {} (compiled by cake, linked in) */",
                        path.display()
                    );
                }
            }
        }
        if ctx.has_pancake {
            out.push_str(&pancake_glue(&pd.name, p)?);
        }
        out.push('\n');
    }

    if !p.events.is_empty() {
        out.push_str("/* ── Computation events ── */\n");
        for ev in &p.events {
            out.push_str(&evt_fn(ev));
            out.push('\n');
        }
    }

    if !comp_fns.is_empty() {
        out.push_str("/* ── Computational processes ── */\n");
        out.push_str(&comp_fns);
    }

    if !machine.run_fns.is_empty() {
        out.push_str("/* ── Blocking processes: re-arm their head location ── */\n");
        for (name, body) in &machine.run_fns {
            let _ = writeln!(out, "static void fic_run_{name}(void) {{");
            out.push_str(&indent(body, 1));
            out.push_str("}\n\n");
        }
    }

    out.push_str("/* ── Microkit entry points ── */\n");
    out.push_str(&init_code);
    out.push('\n');
    out.push_str(&notified_entry(&machine, &ctx.payloads));

    Ok(out)
}

/// Loader-patched globals: channel ids, the IRQ channel id, and mapping
/// address/size symbols. Non-`static` so the Microkit loader can patch
/// them; `<m>_paddr` is left to driver code to declare on demand
/// (`prune_missing_setvars` keeps only symbols present in the ELF).
fn loader_symbols(pd: &ProtectionDomainDecl, program: &PdProgram, system: &System) -> String {
    let mut out = String::from("/* ── Loader-patched symbols ── */\n");
    for ch in &system.channels {
        if ch.sender == pd.name || ch.receiver == pd.name {
            let _ = writeln!(out, "uint64_t {}; /* channel id */", ch.name);
            // The buffer region is implicitly mapped into both endpoints
            // (#239); its symbols are named after the region.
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
    for m in &program.program.mappings {
        let _ = writeln!(
            out,
            "uintptr_t {0}_vaddr; /* mapping `{0}` */\nuint64_t {0}_size;",
            m.name
        );
    }
    out.push('\n');
    out
}

/// The location enum, current-location variable, and all static state:
/// top-level variables, hoisted process-body declarations, and receive
/// binders.
fn machine_state(machine: &Machine, p: &Program, payloads: &HashMap<&str, &Type>) -> String {
    let mut out = String::from("/* ── Machine state ── */\n");

    out.push_str("enum fic_loc_t { FIC_LOC_DONE");
    for loc in &machine.locations {
        let _ = write!(out, ", {}", loc.name);
    }
    out.push_str(" };\nstatic enum fic_loc_t fic_loc;\n");

    // Variables: top-level declarations, then process-body declarations
    // (hoisted — they survive across activations), then receive binders.
    let mut seen: HashSet<&str> = HashSet::new();
    for v in &p.vars {
        if seen.insert(&v.var_name) {
            let _ = writeln!(out, "static {};", c_decl(&v.type_name, &v.var_name));
        }
    }
    for decl in &p.processes {
        for v in collect_decls(&decl.body) {
            if seen.insert(&v.var_name) {
                let _ = writeln!(out, "static {};", c_decl(&v.type_name, &v.var_name));
            }
        }
    }
    for decl in &p.processes {
        for (chan, binder) in collect_binders(&decl.body) {
            if seen.insert(binder) {
                match payloads.get(chan) {
                    // Typed channel (`via buf<T>`): bind the binder to `T`.
                    Some(ty) => {
                        let _ = writeln!(
                            out,
                            "static {}; /* receive binder on {chan} */",
                            c_decl(ty, binder)
                        );
                    }
                    None => {
                        let _ = writeln!(out, "static uint64_t {binder}; /* receive binder */");
                    }
                }
            }
        }
    }
    out.push('\n');
    out
}

/// The tiny generated runtime: trace ring (#104), unexpected-event
/// drop counter, and the divergence sink.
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

/// Forward declarations for every generated function, so definition
/// order never matters (mutual process references, dispatch arms).
fn prototypes(
    events: &[EvtDecl],
    processes: &[ProcessDecl],
    ctx: &PdCtx,
    machine: &Machine,
) -> String {
    let mut out = String::new();
    for ev in events {
        let _ = writeln!(out, "static void fic_evt_{}({});", ev.name, params(ev));
    }
    for decl in processes {
        if ctx.init_name != decl.name && !ctx.blocking.contains(&decl.name) {
            let _ = writeln!(out, "static void fic_proc_{}(void);", decl.name);
        }
    }
    for (name, _) in &machine.run_fns {
        let _ = writeln!(out, "static void fic_run_{name}(void);");
    }
    if out.is_empty() {
        out
    } else {
        format!("/* ── Forward declarations ── */\n{out}\n")
    }
}

/// Render a computation event as a C function. Carriers become
/// parameters; the body's assignments and calls translate directly.
fn evt_fn(ev: &EvtDecl) -> String {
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
    format!(
        "static void fic_evt_{}({}) {{\n{}}}\n",
        ev.name,
        params(ev),
        indent(&body, 1)
    )
}

/// Render an event's carrier list as a C parameter list.
fn params(ev: &EvtDecl) -> String {
    if ev.carriers.is_empty() {
        return "void".to_string();
    }
    ev.carriers
        .iter()
        .map(|(ty, name)| c_decl(ty, name))
        .collect::<Vec<_>>()
        .join(", ")
}

// ============================================================================
// Pancake leaves
// ============================================================================

/// Pancake's limit on exported-function arguments (all machine words).
const PANCAKE_MAX_EXPORT_ARGS: usize = 4;

/// Prototypes for every Pancake function the program calls, plus the `CakeML`
/// runtime glue: static heap/stack memory, the `cml_*` symbols the Pancake
/// object links against, and `fic_pancake_init()`, which points the runtime
/// at that memory and runs `cml_main()` once (`init()` calls it first).
///
/// Argument counts come from the call sites — every exported Pancake
/// parameter is a word, so no header is needed. The Pancake object itself
/// (`build/<pd>_pnk.o`) is produced by `compile::compile_pancake_unit`.
fn pancake_glue(pd_name: &str, program: &Program) -> Result<String> {
    let aliases: HashSet<&str> = pancake_imports(program)
        .into_iter()
        .map(|(alias, _)| alias)
        .collect();

    // fn name → arity, in first-call order.
    let mut arities: Vec<(&str, usize)> = Vec::new();
    for site in collect_calls(program) {
        if !aliases.contains(site.call.alias.as_str()) {
            continue;
        }
        let name = site.call.fn_name.as_str();
        let arity = site.call.args.len();
        if arity > PANCAKE_MAX_EXPORT_ARGS {
            bail!(
                "{pd_name}: `{}.{name}` is called with {arity} arguments, but an exported \
                 Pancake function takes at most {PANCAKE_MAX_EXPORT_ARGS}",
                site.call.alias
            );
        }
        match arities.iter().find(|(n, _)| *n == name) {
            Some((_, seen)) if *seen != arity => bail!(
                "{pd_name}: `{}.{name}` is called with both {seen} and {arity} arguments",
                site.call.alias
            ),
            Some(_) => {}
            None => arities.push((name, arity)),
        }
    }

    let mut out = String::from("/* Exported Pancake functions (word in, word out) */\n");
    for (name, arity) in &arities {
        let params = if *arity == 0 {
            "void".to_string()
        } else {
            vec!["uint64_t"; *arity].join(", ")
        };
        let _ = writeln!(out, "extern uint64_t {name}({params});");
    }

    let _ = write!(
        out,
        r#"
/* ── Pancake runtime (CakeML) ── */
/* The PD's Pancake program (its .pnk imports, concatenated) is compiled by
 * cake with --main_return=true and linked in. cml_main() runs its `main`
 * once and returns; only then may the exported functions be called. The
 * runtime needs a heap and a stack, carved from one static buffer. */
#ifndef FIC_PANCAKE_HEAP_BYTES
#define FIC_PANCAKE_HEAP_BYTES (8 * 1024)
#endif
#ifndef FIC_PANCAKE_STACK_BYTES
#define FIC_PANCAKE_STACK_BYTES (8 * 1024)
#endif
static char fic_cml_memory[FIC_PANCAKE_HEAP_BYTES + FIC_PANCAKE_STACK_BYTES]
    __attribute__((aligned(16)));
extern void *cml_heap;
extern void *cml_stack;
extern void *cml_stackend;
extern void cml_main(void);
/* Called back by the Pancake runtime. */
void cml_exit(int code) {{
    (void)code;
    microkit_dbg_puts("{pd_name}: pancake exit\n");
}}
void cml_err(int code) {{
    (void)code;
    microkit_dbg_puts("{pd_name}: pancake runtime error (hang)\n");
    for (;;) {{}}
}}
void cml_clear(void) {{}}
static void fic_pancake_init(void) {{
    cml_heap = fic_cml_memory;
    cml_stack = fic_cml_memory + FIC_PANCAKE_HEAP_BYTES;
    cml_stackend = fic_cml_memory + FIC_PANCAKE_HEAP_BYTES + FIC_PANCAKE_STACK_BYTES;
    cml_main();
}}
"#
    );
    Ok(out)
}

// ============================================================================
// Process classification and entry selection
// ============================================================================

/// Compute the set of *blocking* processes: those containing a channel
/// receive or IRQ await, directly or through process references.
fn classify_blocking(processes: &[ProcessDecl]) -> HashSet<String> {
    // Iterate to a fixed point — the reference graph is tiny.
    let mut blocking: HashSet<String> = processes
        .iter()
        .filter(|d| directly_blocks(&d.body))
        .map(|d| d.name.clone())
        .collect();
    loop {
        let before = blocking.len();
        for d in processes {
            if !blocking.contains(&d.name) && refs(&d.body).iter().any(|r| blocking.contains(*r)) {
                blocking.insert(d.name.clone());
            }
        }
        if blocking.len() == before {
            return blocking;
        }
    }
}

/// Does this process expression itself contain a receive or IRQ await?
fn directly_blocks(p: &Process) -> bool {
    match p {
        Process::Prefix(event, rest) => event_blocks(event) || directly_blocks(rest),
        Process::Seq(parts) => parts.iter().any(directly_blocks),
        Process::Choice { branches, default } => {
            branches.iter().any(directly_blocks) || default.as_deref().is_some_and(directly_blocks)
        }
        Process::Guard(_, inner) => directly_blocks(inner),
        Process::Skip | Process::Div | Process::ProcessRef { .. } | Process::Decl(_) => false,
    }
}

/// All process names referenced from `p`.
fn refs(p: &Process) -> Vec<&str> {
    let mut out = Vec::new();
    refs_inner(p, &mut out);
    out
}

fn refs_inner<'a>(p: &'a Process, out: &mut Vec<&'a str>) {
    match p {
        Process::ProcessRef { name, .. } => out.push(name),
        Process::Prefix(_, rest) | Process::Guard(_, rest) => refs_inner(rest, out),
        Process::Seq(parts) => {
            for q in parts {
                refs_inner(q, out);
            }
        }
        Process::Choice { branches, default } => {
            for b in branches {
                refs_inner(b, out);
            }
            if let Some(d) = default {
                refs_inner(d, out);
            }
        }
        Process::Skip | Process::Div | Process::Decl(_) => {}
    }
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

/// Collect all receive binders as `(channel, var)` pairs (`c?x` → `("c", "x")`).
fn collect_binders(p: &Process) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    collect_binders_inner(p, &mut out);
    out
}

fn collect_binders_inner<'a>(p: &'a Process, out: &mut Vec<(&'a str, &'a str)>) {
    match p {
        Process::Prefix(event, rest) => {
            if let Event::CMEvent {
                channel,
                kind: CommKind::Recv { var },
            } = event
            {
                out.push((channel, var));
            }
            collect_binders_inner(rest, out);
        }
        Process::Guard(_, rest) => collect_binders_inner(rest, out),
        Process::Seq(parts) => {
            for q in parts {
                collect_binders_inner(q, out);
            }
        }
        Process::Choice { branches, default } => {
            for b in branches {
                collect_binders_inner(b, out);
            }
            if let Some(d) = default {
                collect_binders_inner(d, out);
            }
        }
        Process::Skip | Process::Div | Process::ProcessRef { .. } | Process::Decl(_) => {}
    }
}

// ============================================================================
// The walk
// ============================================================================

/// Walk a blocking process into its `fic_run_<name>` body (creating its
/// locations), memoized so each process is walked exactly once.
fn ensure_run(ctx: &PdCtx, machine: &mut Machine, name: &str) -> Result<()> {
    if machine.walked.contains(name) {
        return Ok(());
    }
    machine.walked.insert(name.to_string());
    let decl = ctx
        .procs
        .get(name)
        .copied()
        .ok_or_else(|| anyhow!("{}: unknown process `{name}`", ctx.pd_name))?;
    let body = walk(ctx, machine, name, &decl.body, DONE)?;
    machine.run_fns.push((name.to_string(), body));
    Ok(())
}

/// Walk one process expression into straight-line C. `k` is the
/// continuation code to run when the expression terminates (`Skip`).
/// Receives close the current activation: they allocate a location,
/// stash the continuation walk as a dispatch arm, and arm the location.
fn walk(ctx: &PdCtx, machine: &mut Machine, cur: &str, p: &Process, k: &str) -> Result<String> {
    match p {
        // Declarations are hoisted to static state — no control flow.
        Process::Skip | Process::Decl(_) => Ok(k.to_string()),
        Process::Div => Ok("fic_hang();\n".to_string()),
        Process::Seq(parts) => {
            let mut code = k.to_string();
            for part in parts.iter().rev() {
                code = walk(ctx, machine, cur, part, &code)?;
            }
            Ok(code)
        }
        Process::Prefix(event, rest) => {
            if let Some(action) = prefix_action(event, &ctx.payloads) {
                let rest_code = walk(ctx, machine, cur, rest, k)?;
                return Ok(format!("{action}{rest_code}"));
            }
            // Blocking event: close this activation into a location.
            let body = walk(ctx, machine, cur, rest, k)?;
            let arm = match event {
                Event::CMEvent {
                    channel,
                    kind: CommKind::Recv { var },
                } => Arm {
                    trigger: Trigger::Chan(channel.clone()),
                    guard: None,
                    binder: Some(var.clone()),
                    irq: None,
                    body,
                },
                Event::IEVENT { irq, .. } => Arm {
                    trigger: Trigger::Irq,
                    guard: None,
                    binder: None,
                    irq: Some(*irq),
                    body,
                },
                _ => unreachable!("prefix_action covers all non-blocking events"),
            };
            Ok(add_location(machine, cur, arm))
        }
        Process::Guard(expr, inner) => {
            let inner_code = walk(ctx, machine, cur, inner, k)?;
            Ok(format!(
                "if ({}) {{\n{}}} else {{\n    fic_hang(); /* blocked guard */\n}}\n",
                c_expr(expr),
                indent(&inner_code, 1)
            ))
        }
        Process::Choice { branches, default } => {
            walk_choice(ctx, machine, cur, branches, default.as_deref(), k)
        }
        Process::ProcessRef { name, .. } => {
            if ctx.init_name == name.as_str() {
                bail!(
                    "{}: the `microkit.init` entry point `{name}` cannot be invoked as a process",
                    ctx.pd_name
                );
            }
            if ctx.blocking.contains(name.as_str()) {
                if !k.is_empty() && k != DONE {
                    bail!(
                        "{}: process `{name}` contains a receive and may only be \
                         invoked in tail position (its continuation would need a \
                         return stack — deferred to the EFSM IR, #190)",
                        ctx.pd_name
                    );
                }
                ensure_run(ctx, machine, name)?;
                Ok(format!("fic_run_{name}();\n"))
            } else if ctx.procs.contains_key(name.as_str()) {
                Ok(format!("fic_proc_{name}();\n{k}"))
            } else {
                bail!("{}: unknown process `{name}`", ctx.pd_name)
            }
        }
    }
}

/// Does this event block the run-to-completion step? A receive or IRQ
/// await needs its own location; everything else renders inline.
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

/// Render the inline C for a non-blocking event prefix, or `None` when
/// the event blocks (receive / IRQ await) and needs a location.
fn prefix_action(event: &Event, payloads: &HashMap<&str, &Type>) -> Option<String> {
    match event {
        Event::CMEvent {
            channel,
            kind: CommKind::Send { expr },
        } => {
            // A typed channel carries a struct payload; it can't be traced
            // as a scalar, and the ring copy is a #201 follow-up. Trace the
            // event with 0 and just signal. Scalar channels keep the value.
            let val = if payloads.contains_key(channel.as_str()) {
                "0".to_string()
            } else {
                format!("(uint64_t)({})", c_expr(expr))
            };
            Some(format!(
                "fic_trace(FIC_EV_SEND, {channel}, {val});\n\
                 microkit_notify((microkit_channel){channel});\n"
            ))
        }
        Event::IEVENT {
            irq,
            kind: IrqKind::Ack,
        } => Some(format!(
            "fic_trace(FIC_EV_IRQ_ACK, irq_ch, {irq});\n\
             microkit_irq_ack((microkit_channel)irq_ch);\n"
        )),
        Event::CPEvent { name, carriers } => {
            Some(format!("fic_evt_{name}({});\n", carriers.join(", ")))
        }
        Event::CMEvent {
            kind: CommKind::Recv { .. },
            ..
        }
        | Event::IEVENT {
            kind: IrqKind::Await,
            ..
        } => None,
    }
}

/// Lower a choice. Two shapes are supported:
///
/// - **Blocking choice** — every branch is headed by a receive or IRQ
///   await (possibly under a guard): one location, one dispatch arm per
///   branch.
/// - **Computational choice** — every branch is headed by a guard and
///   contains no receive at its head: an `if / else if / else` chain;
///   the `default` arm (or `fic_hang()` if absent) is the synthesized
///   `!(g1 || ... || gn)` case, mirroring `uppaal/lower.rs`.
fn walk_choice(
    ctx: &PdCtx,
    machine: &mut Machine,
    cur: &str,
    branches: &[Process],
    default: Option<&Process>,
    k: &str,
) -> Result<String> {
    let heads: Vec<(Option<&Expr>, &Process)> = branches.iter().map(strip_guard).collect();
    let recv_headed = |p: &Process| matches!(p, Process::Prefix(event, _) if event_blocks(event));
    let recv_count = heads.iter().filter(|(_, h)| recv_headed(h)).count();

    if recv_count == heads.len() {
        // Blocking choice: one location, one arm per branch.
        if default.is_some() {
            // A default on an event-headed choice has no run-to-completion
            // reading (there is no moment when "no event" is decided).
            bail!(
                "{}: `default` on a choice of receives is not supported by the C backend",
                ctx.pd_name
            );
        }
        let mut arms = Vec::new();
        for (guard, head) in heads {
            let Process::Prefix(event, rest) = head else {
                unreachable!("recv_headed checked the shape");
            };
            let body = walk(ctx, machine, cur, rest, k)?;
            let arm = match event {
                Event::CMEvent {
                    channel,
                    kind: CommKind::Recv { var },
                } => Arm {
                    trigger: Trigger::Chan(channel.clone()),
                    guard: guard.map(c_expr),
                    binder: Some(var.clone()),
                    irq: None,
                    body,
                },
                Event::IEVENT { irq, .. } => Arm {
                    trigger: Trigger::Irq,
                    guard: guard.map(c_expr),
                    binder: None,
                    irq: Some(*irq),
                    body,
                },
                _ => unreachable!("recv_headed checked the shape"),
            };
            arms.push(arm);
        }
        let name = format!("FIC_LOC_{cur}_{}", machine.locations.len());
        machine.locations.push(Location {
            name: name.clone(),
            arms,
        });
        Ok(format!("fic_loc = {name};\n"))
    } else if recv_count == 0 {
        // Computational choice: WF3 guarantees disjoint guards.
        let mut out = String::new();
        for (i, (guard, inner)) in heads.iter().enumerate() {
            let Some(g) = guard else {
                bail!(
                    "{}: every branch of a computational choice must carry a \
                     guard (WF3 disjointness)",
                    ctx.pd_name
                );
            };
            let body = walk(ctx, machine, cur, inner, k)?;
            let kw = if i == 0 { "if" } else { "} else if" };
            let _ = writeln!(out, "{kw} ({}) {{", c_expr(g));
            out.push_str(&indent(&body, 1));
        }
        out.push_str("} else {\n");
        let default_code = match default {
            Some(d) => walk(ctx, machine, cur, d, k)?,
            None => "fic_hang(); /* no branch enabled, no default */\n".to_string(),
        };
        out.push_str(&indent(&default_code, 1));
        out.push_str("}\n");
        Ok(out)
    } else {
        bail!(
            "{}: a choice mixing receives with guarded computation is not \
             supported by the C backend (split the process)",
            ctx.pd_name
        )
    }
}

/// Split a branch into its head guard (if any) and the guarded process.
fn strip_guard(p: &Process) -> (Option<&Expr>, &Process) {
    match p {
        Process::Guard(e, inner) => (Some(e), inner),
        other => (None, other),
    }
}

/// Allocate a fresh single-arm location and return the code that arms it.
fn add_location(machine: &mut Machine, cur: &str, arm: Arm) -> String {
    let name = format!("FIC_LOC_{cur}_{}", machine.locations.len());
    machine.locations.push(Location {
        name: name.clone(),
        arms: vec![arm],
    });
    format!("fic_loc = {name};\n")
}

// ============================================================================
// Computational processes and entry points
// ============================================================================

/// Render a computational process as a C function. Tail self-references
/// become `continue` inside a `for (;;)` loop; references to other
/// computational processes are plain calls.
fn comp_fn(ctx: &PdCtx, machine: &mut Machine, decl: &ProcessDecl) -> Result<String> {
    let mut looped = false;
    let body = walk_comp(ctx, machine, decl, &decl.body, "return;\n", &mut looped)?;
    let inner = if looped {
        format!("for (;;) {{\n{}}}\n", indent(&body, 1))
    } else {
        body
    };
    Ok(format!(
        "static void fic_proc_{}(void) {{\n{}}}\n",
        decl.name,
        indent(&inner, 1)
    ))
}

/// `walk` specialised for computational bodies: a tail reference to the
/// process itself becomes a loop back-edge instead of a C call.
fn walk_comp(
    ctx: &PdCtx,
    machine: &mut Machine,
    decl: &ProcessDecl,
    p: &Process,
    k: &str,
    looped: &mut bool,
) -> Result<String> {
    match p {
        Process::Seq(parts) => {
            let mut code = k.to_string();
            for part in parts.iter().rev() {
                code = walk_comp(ctx, machine, decl, part, &code, looped)?;
            }
            Ok(code)
        }
        Process::Prefix(event, rest) => {
            // The process is computational, so the event cannot block;
            // recurse through walk_comp so a tail self-reference in the
            // continuation still becomes a back-edge.
            let action = prefix_action(event, &ctx.payloads)
                .ok_or_else(|| anyhow!("{}: receive in a computational process", ctx.pd_name))?;
            let rest_code = walk_comp(ctx, machine, decl, rest, k, looped)?;
            Ok(format!("{action}{rest_code}"))
        }
        Process::Guard(expr, inner) => {
            let inner_code = walk_comp(ctx, machine, decl, inner, k, looped)?;
            Ok(format!(
                "if ({}) {{\n{}}} else {{\n    fic_hang(); /* blocked guard */\n}}\n",
                c_expr(expr),
                indent(&inner_code, 1)
            ))
        }
        Process::Choice { branches, default } => {
            let heads: Vec<(Option<&Expr>, &Process)> = branches.iter().map(strip_guard).collect();
            let mut out = String::new();
            for (i, (guard, inner)) in heads.iter().enumerate() {
                let Some(g) = guard else {
                    bail!(
                        "{}: every branch of a computational choice must carry a \
                         guard (WF3 disjointness)",
                        ctx.pd_name
                    );
                };
                let body = walk_comp(ctx, machine, decl, inner, k, looped)?;
                let kw = if i == 0 { "if" } else { "} else if" };
                let _ = writeln!(out, "{kw} ({}) {{", c_expr(g));
                out.push_str(&indent(&body, 1));
            }
            out.push_str("} else {\n");
            let default_code = match default {
                Some(d) => walk_comp(ctx, machine, decl, d, k, looped)?,
                None => "fic_hang(); /* no branch enabled, no default */\n".to_string(),
            };
            out.push_str(&indent(&default_code, 1));
            out.push_str("}\n");
            Ok(out)
        }
        Process::ProcessRef { name, .. } if name == &decl.name => {
            // The back-edge replaces the continuation, so it is only
            // sound where the continuation is the function epilogue.
            if !k.is_empty() && k != "return;\n" {
                bail!(
                    "{}: process `{name}` recurses on itself in non-tail \
                     position (inlining is deferred to the EFSM IR, #190)",
                    ctx.pd_name
                );
            }
            *looped = true;
            Ok("continue;\n".to_string())
        }
        _ => walk(ctx, machine, &decl.name, p, k),
    }
}

/// Render `void init(void)`: the `microkit.init`-bound process body
/// (straight-line, no receives), then arm the entry process's machine.
fn init_entry(
    ctx: &PdCtx,
    machine: &mut Machine,
    init_proc: &ProcessDecl,
    entry: &ProcessDecl,
) -> Result<String> {
    let mut body = format!("microkit_dbg_puts(\"{}: init\\n\");\n", ctx.pd_name);
    if ctx.has_pancake {
        // Start the CakeML runtime before anything can call an export.
        body.push_str("fic_pancake_init();\n");
    }
    if ctx.blocking.contains(&init_proc.name) {
        bail!(
            "{}: the `microkit.init` process `{}` must not contain channel receives \
             or IRQ awaits (Microkit init runs before any event delivery)",
            ctx.pd_name,
            init_proc.name
        );
    }
    body.push_str(&walk(ctx, machine, &init_proc.name, &init_proc.body, "")?);
    if ctx.blocking.contains(&entry.name) {
        let _ = writeln!(body, "fic_run_{}();", entry.name);
    } else {
        // A handler with no blocking point runs once to completion.
        let _ = writeln!(body, "fic_proc_{}();", entry.name);
    }
    Ok(format!("void init(void) {{\n{}}}\n", indent(&body, 1)))
}

/// Render `void notified(microkit_channel ch)`: dispatch on the current
/// location, try each arm in order, fall through to the drop policy.
fn notified_entry(machine: &Machine, payloads: &HashMap<&str, &Type>) -> String {
    let mut out = String::from("void notified(microkit_channel ch) {\n    switch (fic_loc) {\n");
    for loc in &machine.locations {
        let _ = writeln!(out, "    case {}:", loc.name);
        for arm in &loc.arms {
            let test = match &arm.guard {
                Some(g) => format!("{} && ({g})", arm.trigger.test()),
                None => arm.trigger.test(),
            };
            let _ = writeln!(out, "        if ({test}) {{");
            match (&arm.trigger, &arm.binder) {
                (Trigger::Chan(c), Some(var)) => {
                    if payloads.contains_key(c.as_str()) {
                        // Typed channel: the binder is a struct living in the
                        // shared region. No scalar `= 0`; transport (the ring
                        // copy) is a #201 follow-up. Trace logs the event only.
                        let _ = writeln!(
                            out,
                            "            /* payload transport pending (#201): {var} aliases the shared {c} payload */\n            fic_trace(FIC_EV_RECV, {c}, 0);"
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "            {var} = 0; /* unbuffered channel: no payload (#190) */\n            fic_trace(FIC_EV_RECV, {c}, {var});"
                        );
                    }
                }
                (Trigger::Chan(c), None) => {
                    let _ = writeln!(out, "            fic_trace(FIC_EV_RECV, {c}, 0);");
                }
                (Trigger::Irq, _) => {
                    let irq = arm.irq.unwrap_or(0);
                    let _ = writeln!(
                        out,
                        "            fic_trace(FIC_EV_IRQ_AWAIT, irq_ch, {irq});"
                    );
                }
            }
            out.push_str(&indent(&arm.body, 3));
            out.push_str("            return;\n        }\n");
        }
        out.push_str("        break;\n");
    }
    out.push_str("    case FIC_LOC_DONE:\n        break;\n    }\n    fic_drop(ch);\n}\n");
    out
}

// ============================================================================
// Expression, statement, and type printers
// ============================================================================

/// Map a Fiducia type to its C spelling.
fn c_type(t: &Type) -> String {
    match t {
        Type::Primitive(p) => match p {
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
        .to_string(),
        Type::Struct(name) => format!("struct {name}"),
        // Valid inside `sizeof(...)`; declarations use `c_decl` so the
        // dimension lands on the declarator.
        Type::Array { elem, size } => format!("{}[{size}]", c_type(elem)),
    }
}

/// Render a C declarator `<type> <name>`, placing any fixed-size array
/// dimension after the name: `byte buf[N]` → `uint8_t buf[N]`. A `Named`
/// length emits the constant name, which the system types header `#define`s.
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
    use crate::parser::{parse_program, parse_system};
    use crate::pass::data::check_data;

    /// Build a Fiducia + DataEnv from inline sources.
    fn project(fis: &str, programs: &[(&str, &str)]) -> (Fiducia, DataEnv) {
        let system = parse_system(fis).expect("fis parses");
        let programs = programs
            .iter()
            .map(|(pd, src)| PdProgram {
                pd_name: (*pd).to_string(),
                program: parse_program(src).expect("fi parses"),
            })
            .collect();
        let fiducia = Fiducia { system, programs };
        let env = check_data(&fiducia).expect("data layer checks");
        (fiducia, env)
    }

    fn unit<'a>(files: &'a [CFile], name: &str) -> &'a str {
        &files
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("missing generated file {name}"))
            .content
    }

    const FORWARDER_FIS: &str = "ProtectionDomain a(10);\n\
                                 ProtectionDomain b(20);\n\
                                 ProtectionDomain dd(30);\n\
                                 Chan o2d = a <-> dd;\n\
                                 Chan d2i = dd <-> b;";

    const PINGPONG_FIS: &str = "const ROUNDS: int = 5;\n\
                                ProtectionDomain ping(100);\n\
                                ProtectionDomain pong(101);\n\
                                Chan ball = ping <-> pong;\n\
                                System = ping ||| pong;";

    const PING_PNK_FI: &str = r#"
import "pingpong.pnk" as io;
rounds: int;
evt say_ping: io.say_ping();
evt tally:    rounds = io.tally(rounds);
@bind(microkit.init)
proc Init() { ball!0 -> Skip; }
@bind(microkit.notified)
proc Notified() {
    ball?x -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds)] ball!0 -> Notified()
 default Skip;
}
"#;

    #[test]
    fn pancake_import_gets_prototypes_runtime_and_init_call() {
        let (fiducia, env) = project(PINGPONG_FIS, &[("ping", PING_PNK_FI)]);
        let files = generate(&fiducia, &env).unwrap();
        let c = unit(&files, "ping.c");

        assert!(c.contains("/* Pancake leaf `io`: pingpong.pnk"), "{c}");
        assert!(c.contains("extern uint64_t say_ping(void);"), "{c}");
        assert!(c.contains("extern uint64_t tally(uint64_t);"), "{c}");
        assert!(c.contains("extern uint64_t keep_playing(uint64_t);"), "{c}");
        assert!(c.contains("extern void cml_main(void);"), "{c}");
        assert!(c.contains("void cml_err(int code)"), "{c}");
        assert!(c.contains("static void fic_pancake_init(void)"), "{c}");

        // The runtime starts before the boot body runs anything.
        let init_at = c.find("void init(void) {").unwrap();
        let start_at = c[init_at..].find("fic_pancake_init();").unwrap();
        let notify_at = c[init_at..].find("microkit_notify").unwrap();
        assert!(start_at < notify_at, "{c}");

        // The call sites themselves are plain C calls.
        assert!(c.contains("rounds = tally(rounds);"), "{c}");
        assert!(c.contains("keep_playing(rounds)"), "{c}");

        // The Pancake data layer header is emitted alongside the C one.
        let pnk = unit(&files, "fic_types.pnk");
        assert!(pnk.contains("#define ROUNDS 5"), "{pnk}");
        assert!(!pnk.contains("#include"), "{pnk}");
        assert!(unit(&files, "fic_types.h").contains("#define ROUNDS 5"));

        // pong has no Pancake import: no runtime glue there.
        assert!(!unit(&files, "pong.c").contains("cml_main"));
    }

    #[test]
    fn no_pancake_import_means_no_runtime_glue() {
        let (fiducia, env) = project(
            PINGPONG_FIS,
            &[(
                "ping",
                r#"
import "pingpong.h" as io;
evt say_ping: io.say_ping();
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ball?x -> say_ping -> Skip; }
"#,
            )],
        );
        let files = generate(&fiducia, &env).unwrap();
        assert!(!unit(&files, "ping.c").contains("cml_main"));
        assert!(!unit(&files, "ping.c").contains("fic_pancake_init"));
        assert!(!files.iter().any(|f| f.name.ends_with(".pnk")));
    }

    #[test]
    fn pancake_call_arity_is_checked() {
        let (fiducia, env) = project(
            PINGPONG_FIS,
            &[(
                "ping",
                r#"
import "pingpong.pnk" as io;
x: int;
evt a: x = io.tally(x);
evt b: x = io.tally(x, x);
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ball?y -> a -> b -> Skip; }
"#,
            )],
        );
        let err = generate(&fiducia, &env).unwrap_err().to_string();
        assert!(err.contains("both 1 and 2 arguments"), "{err}");

        let (fiducia, env) = project(
            PINGPONG_FIS,
            &[(
                "ping",
                r#"
import "pingpong.pnk" as io;
evt a: io.many(1, 2, 3, 4, 5);
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ball?y -> a -> Skip; }
"#,
            )],
        );
        let err = generate(&fiducia, &env).unwrap_err().to_string();
        assert!(err.contains("at most 4"), "{err}");
    }

    #[test]
    fn forwarder_machine() {
        let (fiducia, env) = project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> d2i!pkt -> Notified(); }",
            )],
        );
        let files = generate(&fiducia, &env).unwrap();
        let c = unit(&files, "dd.c");

        // One location for the receive; dispatch + re-arm.
        assert!(c.contains("enum fic_loc_t { FIC_LOC_DONE, FIC_LOC_Notified_0 };"));
        assert!(c.contains("case FIC_LOC_Notified_0:"));
        assert!(c.contains("if (ch == (microkit_channel)o2d)"));
        assert!(c.contains("microkit_notify((microkit_channel)d2i);"));
        assert!(c.contains("fic_run_Notified();"));
        assert!(c.contains("static uint64_t pkt; /* receive binder */"));
        // init arms the machine.
        assert!(c.contains("void init(void)"));
        assert!(c.contains("fic_run_Notified();\n"));
        // Channel ids are loader-patched globals.
        assert!(c.contains("uint64_t o2d; /* channel id */"));
        assert!(c.contains("uint64_t d2i; /* channel id */"));
    }

    #[test]
    fn typed_channel_payload_types_binder() {
        // A channel declaring `via buf<Slot>` types the receive binder as
        // `struct Slot` (resolves #154) — a nested communication type, the
        // datadiode's message/slot pair. Transport is a #201 follow-up, so
        // the binder is neither zero-assigned (a struct can't take `= 0`)
        // nor traced/cast as a scalar — both fall back to a 0 trace.
        let fis = "struct Message { length: uint16; offset: uint32; }\n\
                   struct Slot { flags: uint16; msg: Message; }\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain b(20);\n\
                   ProtectionDomain dd(30);\n\
                   Chan o2d = a <-> dd via ring_a<Slot>;\n\
                   Chan d2i = dd <-> b via ring_b<Slot>;";
        let (fiducia, env) = project(
            fis,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> d2i!pkt -> Notified(); }",
            )],
        );
        let files = generate(&fiducia, &env).unwrap();
        let c = unit(&files, "dd.c");

        // Binder typed from the channel payload, not the scalar default.
        assert!(c.contains("static struct Slot pkt; /* receive binder on o2d */"));
        assert!(!c.contains("static uint64_t pkt"));
        // No scalar `= 0` on a struct binder; transport is deferred.
        assert!(!c.contains("pkt = 0;"));
        assert!(c.contains("payload transport pending (#201)"));
        // Send on a typed channel traces 0 rather than casting the struct.
        assert!(c.contains("fic_trace(FIC_EV_SEND, d2i, 0);"));
        assert!(!c.contains("(uint64_t)(pkt)"));
    }

    #[test]
    fn buffer_region_loader_symbols_on_endpoints_only() {
        let fis = "struct Slot { flags: uint16; }\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain dd(30);\n\
                   ProtectionDomain other(40);\n\
                   Chan o2d = a --> dd via ring<Slot>;\n\
                   Chan x = dd --> other;";
        let prog = "@bind(microkit.init)\n\
                    proc Init() { Skip; }\n\
                    @bind(microkit.notified)\n\
                    proc Notified() { Skip; }";
        let (fiducia, env) = project(fis, &[("a", prog), ("dd", prog), ("other", prog)]);
        let files = generate(&fiducia, &env).unwrap();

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
        let (fiducia, env) = project(FORWARDER_FIS, &[]);
        let files = generate(&fiducia, &env).unwrap();
        let c = unit(&files, "a.c");
        assert!(c.contains("no .fi program"));
        assert!(c.contains("void notified(microkit_channel ch)"));
    }

    #[test]
    fn computational_choice_with_default() {
        let (fiducia, env) = project(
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
        );
        let files = generate(&fiducia, &env).unwrap();
        let c = unit(&files, "dd.c");

        assert!(c.contains("static void fic_proc_Handle(void)"));
        assert!(c.contains("if (rx) {"));
        assert!(c.contains("} else if (!(rx)) {"));
        assert!(c.contains("fic_hang();"));
        assert!(c.contains("fic_evt_probe();"));
        assert!(c.contains("rx = poll();"));
        assert!(c.contains("#include <ext.c>"));
        // Handle terminates; the Seq continues into the recursion
        // (rendered inside the dispatch arm, hence indented).
        assert!(c.contains("fic_proc_Handle();"));
        assert!(c.contains("fic_run_Notified();"));
    }

    #[test]
    fn tail_self_recursion_loops() {
        let (fiducia, env) = project(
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
        );
        let files = generate(&fiducia, &env).unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("for (;;) {"));
        assert!(c.contains("continue;"));
    }

    #[test]
    fn blocking_choice_dispatches_both_channels() {
        let (fiducia, env) = project(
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
        );
        let files = generate(&fiducia, &env).unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("if (ch == (microkit_channel)o2d)"));
        assert!(c.contains("if (ch == (microkit_channel)d2i)"));
        // Both arms live under one location.
        assert!(c.contains("enum fic_loc_t { FIC_LOC_DONE, FIC_LOC_Notified_0 };"));
    }

    #[test]
    fn non_tail_blocking_call_is_rejected() {
        let (fiducia, env) = project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { Wait(); d2i!0 -> Skip; }\n\
                 proc Wait() { o2d?x -> Skip; }",
            )],
        );
        let err = generate(&fiducia, &env).unwrap_err().to_string();
        assert!(err.contains("tail position"), "got: {err}");
    }

    #[test]
    fn types_header_structs_and_consts() {
        let (fiducia, env) = project(
            "struct Rbd { flags: uint16; length: uint16; addr: uint32; }\n\
             const RBD_COUNT: int = 64;\n\
             const RING_BYTES: int = RBD_COUNT * sizeof(Rbd);\n\
             ProtectionDomain a(10);",
            &[],
        );
        let files = generate(&fiducia, &env).unwrap();
        let h = unit(&files, "fic_types.h");
        assert!(h.contains("struct Rbd {"));
        assert!(h.contains("    uint16_t flags;"));
        assert!(h.contains("_Static_assert(sizeof(struct Rbd) == 8"));
        assert!(h.contains("#define RBD_COUNT 64"));
        assert!(h.contains("#define RING_BYTES 512"));
        // Units include the data layer.
        assert!(unit(&files, "a.c").contains("#include \"fic_types.h\""));
    }

    #[test]
    fn pd_local_structs_emit_per_pd_header() {
        let (fiducia, env) = project(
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
        );
        let files = generate(&fiducia, &env).unwrap();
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
        let (fiducia, env) = project(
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
        );
        let files = generate(&fiducia, &env).unwrap();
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
        let (mut fiducia, env) = project(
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
        let files = generate(&fiducia, &env).unwrap();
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
        let (mut fiducia, env) = project(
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
        let err = generate(&fiducia, &env).unwrap_err();
        assert!(err.to_string().contains("would collide"));
    }

    #[test]
    fn bind_selects_entry() {
        // `@bind(microkit.notified)` — not the process name or declaration
        // order — selects the notification handler. Here the bound handler
        // is declared second and named `Handler`.
        let (fiducia, env) = project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 proc Other() { o2d?x -> Other(); }\n\
                 @bind(microkit.notified)\n\
                 proc Handler() { d2i?y -> Handler(); }",
            )],
        );
        let files = generate(&fiducia, &env).unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("fic_run_Handler();"));
        // The bound handler dispatches on its own channel (d2i), not `Other`'s.
        assert!(c.contains("if (ch == (microkit_channel)d2i)"));
    }

    #[test]
    fn irq_await_and_ack() {
        let (fiducia, env) = project(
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
        );
        let files = generate(&fiducia, &env).unwrap();
        let c = unit(&files, "eth.c");
        assert!(c.contains("uint64_t irq_ch; /* IRQ channel id */"));
        assert!(c.contains("if (ch == (microkit_channel)irq_ch)"));
        assert!(c.contains("microkit_irq_ack((microkit_channel)irq_ch);"));
    }
}
