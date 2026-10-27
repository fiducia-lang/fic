use criterion::{criterion_group, criterion_main, Criterion};
use fic::ast::Fiducia;
use fic::ccfg::{build as build_ccfg, System as CcfgSystem};
use fic::foreign::{export, extract, load, ForeignModules};
use fic::frontend::parse_sources;
use fic::parser::{parse_program, parse_system};
use fic::rast::{build as build_rast, build_common, Rast};
use fic::tast::check::infoflow::infoflow;
use fic::tast::Tast;
use fic::tast::{build as build_tast, build_common as build_tast_common};
use std::alloc::{GlobalAlloc, Layout, System};
use std::env;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// A global allocator wrapper that tracks current and peak heap usage.
struct TrackingAllocator {
    current: AtomicUsize,
    peak: AtomicUsize,
}

impl TrackingAllocator {
    const fn new() -> Self {
        Self {
            current: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }

    fn reset(&self) {
        self.peak
            .store(self.current.load(Ordering::Relaxed), Ordering::Relaxed);
    }

    fn current(&self) -> usize {
        self.current.load(Ordering::Relaxed)
    }

    fn peak(&self) -> usize {
        self.peak.load(Ordering::Relaxed)
    }
}

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let current = self.current.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            self.peak.fetch_max(current, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.current.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }
}

#[global_allocator]
static ALLOC: TrackingAllocator = TrackingAllocator::new();

/// Run a closure and return (result, `peak_bytes`) during its execution.
fn measure_memory<T>(f: impl FnOnce() -> T) -> (T, usize) {
    ALLOC.reset();
    let baseline = ALLOC.current();
    let result = f();
    let peak = ALLOC.peak();
    (result, peak - baseline)
}

/// The peak-heap line `benchmark.yml` reads: `checkpoint <name>  peak heap: <n> bytes (<k> KB)`.
fn print_peak(name: &str, peak: usize) {
    #[allow(
        clippy::cast_precision_loss,
        reason = "heap peaks are far below 2^52 bytes"
    )]
    let kb = peak as f64 / 1024.0;
    println!("checkpoint {name:<10} peak heap: {peak} bytes ({kb:.1} KB)");
}

/// The fixture every IR checkpoint runs on.
const DEMO: &str = "datadiode";

/// The project directory of `demo`.
fn demo_dir(demo: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("demo")
        .join(demo)
}

/// The demo parsed as the front end parses it.
fn parse_project(demo: &str) -> Fiducia {
    parse_sources(&demo_dir(demo)).expect("parses")
}

/// The demo's include directory, its common's headers (`include/gen/`)
/// written first, as the front end writes them before reading the imports.
fn include_dir(demo: &str) -> PathBuf {
    let fiducia = parse_project(demo);
    let (env, _) = fic::rast::build_common(&fiducia).expect("resolves");
    let (tenv, _) = fic::tast::build_common(&env).expect("types");
    export(&demo_dir(demo), &fiducia, &tenv).expect("exports")
}

/// The loaded-modules store, built outside the timed loops: the checkpoints
/// after `load` exercise the foreign paths without libclang's time.
fn load_foreign(demo: &str) -> ForeignModules {
    let include = include_dir(demo);
    let fiducia = parse_project(demo);
    load(&demo_dir(demo), &include, &fiducia).expect("libclang")
}

/// Checkpoint `load`: `foreign::load` over the parsed programs, as the
/// front end runs it: each imported file read from disk and by its
/// language's reader, one libclang for all the C files. Peak heap is the
/// Rust side only: libclang allocates through its own allocator.
fn bench_checkpoint_load(c: &mut Criterion) {
    let dir = demo_dir(DEMO);
    let include = include_dir(DEMO);
    let fiducia = parse_project(DEMO);
    let (_, peak) = measure_memory(|| load(&dir, &include, &fiducia).expect("libclang"));
    print_peak("load", peak);

    c.bench_function(&format!("checkpoint: load ({DEMO})"), |b| {
        b.iter(|| load(&dir, &include, black_box(&fiducia)).expect("libclang"));
    });
}

/// Checkpoint `ast`: parse the `.fis` and every `.fi` (`--emit=ast`).
fn bench_checkpoint_ast(c: &mut Criterion) {
    let dir = demo_dir(DEMO);
    let fis_path = dir.join(format!("{DEMO}.fis"));
    let fis_input = fs::read_to_string(&fis_path).unwrap();
    let fi_contents: Vec<_> = {
        let mut paths: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| {
                let p = e.ok()?.path();
                if p.extension()? == "fi" {
                    Some(p)
                } else {
                    None
                }
            })
            .collect();
        paths.sort();
        paths
            .iter()
            .map(|p| fs::read_to_string(p).unwrap())
            .collect()
    };

    let ((), peak) = measure_memory(|| {
        parse_system(&fis_input).unwrap();
        for content in &fi_contents {
            parse_program(content).unwrap();
        }
    });
    print_peak("ast", peak);

    c.bench_function(&format!("checkpoint: ast ({DEMO})"), |b| {
        b.iter(|| {
            parse_system(black_box(&fis_input)).unwrap();
            for content in &fi_contents {
                parse_program(black_box(content)).unwrap();
            }
        });
    });
}

/// The resolved AST of `ast`: its common, then the system and the
/// programs on it.
fn resolved(ast: &Fiducia, foreign: &mut ForeignModules) -> Rast {
    let (env, _) = build_common(ast).unwrap();
    build_rast(ast, env, foreign).unwrap().0
}

/// The typed AST of `ast`, every stage of both layers.
fn typed_ast(ast: &Fiducia, foreign: &mut ForeignModules) -> Tast {
    let (env, _) = build_common(ast).unwrap();
    let (tenv, _) = build_tast_common(&env).unwrap();
    let (rast, _) = build_rast(ast, env, foreign).unwrap();
    build_tast(rast, tenv).unwrap().0
}

/// Checkpoint `rast`: `ast` + resolution, layout, ids, the system rules.
fn bench_checkpoint_rast(c: &mut Criterion) {
    let mut foreign = load_foreign(DEMO);
    let ((), peak) = measure_memory(|| {
        let fiducia = parse_project(DEMO);
        resolved(&fiducia, &mut foreign);
    });
    print_peak("rast", peak);

    c.bench_function(&format!("checkpoint: rast ({DEMO})"), |b| {
        b.iter(|| {
            let fiducia = parse_project(DEMO);
            black_box(resolved(&fiducia, &mut foreign));
        });
    });
}

/// Pipeline checkpoint: parse + rast + tast (every declaration and body
/// typed, constants folded, structs laid out).
fn bench_checkpoint_tast(c: &mut Criterion) {
    let mut foreign = load_foreign(DEMO);
    let ((), peak) = measure_memory(|| {
        let fiducia = parse_project(DEMO);
        typed_ast(&fiducia, &mut foreign);
    });
    print_peak("tast", peak);

    c.bench_function(&format!("checkpoint: tast ({DEMO})"), |b| {
        b.iter(|| {
            let fiducia = parse_project(DEMO);
            black_box(typed_ast(&fiducia, &mut foreign));
        });
    });
}

/// The front end, then the Ccfg built from the typed AST, with no
/// backend after it.
fn front_end_and_ccfg(foreign: &mut ForeignModules) -> CcfgSystem {
    let fiducia = parse_project(DEMO);
    let tast = typed_ast(&fiducia, foreign);
    infoflow(&tast.tenv).unwrap();
    build_ccfg(&tast).unwrap()
}

/// Checkpoint `ccfg`: the front end + building the Ccfg.
fn bench_checkpoint_ccfg(c: &mut Criterion) {
    let mut foreign = load_foreign(DEMO);
    let (_, peak) = measure_memory(|| front_end_and_ccfg(&mut foreign));
    print_peak("ccfg", peak);

    c.bench_function(&format!("checkpoint: ccfg ({DEMO})"), |b| {
        b.iter(|| black_box(front_end_and_ccfg(&mut foreign)));
    });
}

/// Whether Frama-C with the `fic-acsl` plugin runs here, as
/// `foreign::extract` resolves it (`$FRAMAC`, `$FIC_ACSL_PLUGIN`).
fn frama_c_available() -> bool {
    let binary = env::var("FRAMAC").unwrap_or_else(|_| "frama-c".to_string());
    let mut cmd = Command::new(binary);
    if let Ok(plugin) = env::var("FIC_ACSL_PLUGIN") {
        cmd.arg("-load-module").arg(plugin);
    }
    cmd.arg("-fic-acsl-json")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// The resolved and typed project, built once for the checkpoints that
/// time a step after it.
fn typed(demo: &str, foreign: &mut ForeignModules) -> Tast {
    typed_ast(&parse_project(demo), foreign)
}

/// Checkpoint `contract`: every import's contracts lifted
/// (`foreign::extract`: Frama-C's `fic-acsl` once per annotated C file,
/// `pancake2viper` per Pancake block) over a `tast` built outside the
/// timed loop, on pingpong, the demo with C contracts (`pingpong.c`).
/// Seconds per iteration, so the `contracts` group samples ten times;
/// skipped where Frama-C is not available.
fn bench_checkpoint_contract(c: &mut Criterion) {
    if !frama_c_available() {
        println!("checkpoint contract  skipped: frama-c not found");
        return;
    }
    let mut foreign = load_foreign("pingpong");
    let tast = typed("pingpong", &mut foreign);
    let (_, peak) = measure_memory(|| extract(&tast, &foreign).unwrap());
    print_peak("contract", peak);

    c.bench_function("checkpoint: contract (pingpong)", |b| {
        b.iter(|| black_box(extract(&tast, &foreign).unwrap()));
    });
}

criterion_group!(
    benches,
    bench_checkpoint_ast,
    bench_checkpoint_load,
    bench_checkpoint_rast,
    bench_checkpoint_tast,
    bench_checkpoint_ccfg,
);
criterion_group! {
    name = contracts;
    config = Criterion::default()
        .sample_size(10)
        .measurement_time(Duration::from_secs(10));
    targets = bench_checkpoint_contract
}
criterion_main!(benches, contracts);
