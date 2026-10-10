//! The C backend end to end: inline projects through the front end to
//! `generate`, asserting on the C it writes.

use std::path::PathBuf;

use anyhow::Result;

use fic::ast::{Fiducia, PdProgram};
use fic::codegen::c::{generate, CFile};
use fic::foreign::{ForeignLang, ForeignModules};
use fic::parser::{parse_foreign, parse_program, parse_system};
use fic::pass::const_eval::eval;
use fic::pass::symtab::build;
use fic::pass::tyctx::build as build_tyctx;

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

// ----- the translation unit -----------------------------------------------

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
fn units_include_the_data_layer() {
    let fiducia = project(
        "struct Rbd { flags: uint16; length: uint16; addr: uint32; }\n\
         const RBD_COUNT: int = 64;\n\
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

// ----- the machine ---------------------------------------------------------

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
