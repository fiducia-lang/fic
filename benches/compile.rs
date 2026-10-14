use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use fic::ast::{Fiducia, PdProgram};
use fic::ccfg::{build as build_ccfg, System as CcfgSystem};
use fic::foreign::{extract, ForeignLang, ForeignModules};
use fic::parser::{parse_foreign, parse_program, parse_system};
use fic::rast::Rast;
use fic::rast::{build as build_rast, Decls};
use fic::tast::build as build_tast;
use fic::tast::check::infoflow::infoflow;
use fic::tast::{Tast, Tcx};
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashSet;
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

fn parse_project(demo: &str) -> (fic::ast::System, Vec<PdProgram>) {
    let dir = demo_dir(demo);
    let fis_path = dir.join(format!("{demo}.fis"));
    let fis_input = fs::read_to_string(&fis_path).unwrap();
    let mut system = parse_system(&fis_input).unwrap();
    system.filename = fis_path.display().to_string();

    let mut fi_files: Vec<_> = fs::read_dir(&dir)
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
    fi_files.sort();

    let mut programs = Vec::new();
    for fi_path in &fi_files {
        let content = fs::read_to_string(fi_path).unwrap();
        let pd_name = fi_path.file_stem().unwrap().to_str().unwrap().to_string();
        let mut program = parse_program(&content).unwrap();
        program.filename = fi_path.display().to_string();
        for import in &mut program.imports {
            let path = import.path().to_path_buf();
            import.set_resolved(path);
        }
        programs.push(PdProgram { pd_name, program });
    }

    (system, programs)
}

/// The C files the demo imports, read once: (on-disk location, the path as
/// written — what `parse_project` records on each `Import` — language,
/// source).
fn read_headers(demo: &str) -> Vec<(PathBuf, PathBuf, ForeignLang, String)> {
    let dir = demo_dir(demo);
    let (_, programs) = parse_project(demo);
    let mut seen = HashSet::new();
    let mut headers = Vec::new();
    for pd in &programs {
        for import in &pd.program.imports {
            let written = import.path().to_path_buf();
            if !seen.insert(written.clone()) {
                continue;
            }
            let file = dir.join(&written);
            let src = fs::read_to_string(&file).unwrap();
            headers.push((file, written, import.lang(), src));
        }
    }
    headers
}

/// The loaded-modules store, built outside the timed loops: the checkpoints
/// after `load` exercise the foreign paths without libclang's time.
fn load_foreign(demo: &str) -> ForeignModules {
    // The include path the image build compiles with (`foreign::load`).
    let dir = demo_dir(demo);
    let includes = [dir.clone(), dir.join("include")];
    let mut store = ForeignModules::new();
    for (file, path, lang, src) in read_headers(demo) {
        store.insert(parse_foreign(&src, &file, path, lang, &includes).expect("libclang"));
    }
    store
}

/// Checkpoint `load`: the foreign readers alone (libclang for C, the
/// Pancake scanner), sources in memory, as `foreign::load` runs them after
/// parsing. Peak heap is the Rust side only: libclang allocates through
/// its own allocator.
fn bench_checkpoint_load(c: &mut Criterion) {
    let headers = read_headers(DEMO);
    let ((), peak) = measure_memory(|| {
        for (file, path, lang, src) in &headers {
            parse_foreign(src, file, path.clone(), *lang, &[]).expect("libclang");
        }
    });
    print_peak("load", peak);

    c.bench_function(&format!("checkpoint: load ({DEMO})"), |b| {
        b.iter(|| {
            for (file, path, lang, src) in &headers {
                parse_foreign(black_box(src), file, path.clone(), *lang, &[]).expect("libclang");
            }
        });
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

/// Checkpoint `rast`: `ast` + resolution, layout, ids, the system rules.
fn bench_checkpoint_rast(c: &mut Criterion) {
    let foreign = load_foreign(DEMO);
    let store = foreign.clone();
    let ((), peak) = measure_memory(|| {
        let (system, programs) = parse_project(DEMO);
        let fiducia = Fiducia { system, programs };
        build_rast(&fiducia, store).unwrap();
    });
    print_peak("rast", peak);

    c.bench_function(&format!("checkpoint: rast ({DEMO})"), |b| {
        b.iter_batched(
            || foreign.clone(),
            |foreign| {
                let (system, programs) = parse_project(DEMO);
                let fiducia = Fiducia { system, programs };
                black_box(build_rast(&fiducia, foreign).unwrap());
            },
            BatchSize::SmallInput,
        );
    });
}

/// Pipeline checkpoint: parse + rast + tast (every declaration and body
/// typed, constants folded, structs laid out).
fn bench_checkpoint_tast(c: &mut Criterion) {
    let foreign = load_foreign(DEMO);
    let store = foreign.clone();
    let ((), peak) = measure_memory(|| {
        let (system, programs) = parse_project(DEMO);
        let fiducia = Fiducia { system, programs };
        let (decls, rast, _) = build_rast(&fiducia, store).unwrap();
        typing(decls, rast);
    });
    print_peak("tast", peak);

    c.bench_function(&format!("checkpoint: tast ({DEMO})"), |b| {
        b.iter_batched(
            || foreign.clone(),
            |foreign| {
                let (system, programs) = parse_project(DEMO);
                let fiducia = Fiducia { system, programs };
                let (decls, rast, _) = build_rast(&fiducia, foreign).unwrap();
                black_box(typing(decls, rast));
            },
            BatchSize::SmallInput,
        );
    });
}

/// The `tcx`, then each program typed over it.
fn typing(decls: Decls, rast: Rast) -> (Tcx, Tast) {
    let (tcx, _) = Tcx::build(decls).unwrap();
    let (tast, _) = build_tast(&tcx, rast).unwrap();
    (tcx, tast)
}

/// The front end, then the Ccfg built from the typed AST, with no
/// backend after it.
fn front_end_and_ccfg(foreign: ForeignModules) -> CcfgSystem {
    let (system, programs) = parse_project(DEMO);
    let fiducia = Fiducia { system, programs };
    let (decls, rast, _) = build_rast(&fiducia, foreign).unwrap();
    let (tcx, tast) = typing(decls, rast);
    infoflow(&tcx.decls).unwrap();
    build_ccfg(&tcx, &tast).unwrap()
}

/// Checkpoint `ccfg`: the front end + building the Ccfg.
fn bench_checkpoint_ccfg(c: &mut Criterion) {
    let foreign = load_foreign(DEMO);
    let store = foreign.clone();
    let (_, peak) = measure_memory(|| front_end_and_ccfg(store));
    print_peak("ccfg", peak);

    c.bench_function(&format!("checkpoint: ccfg ({DEMO})"), |b| {
        b.iter_batched(
            || foreign.clone(),
            |foreign| black_box(front_end_and_ccfg(foreign)),
            BatchSize::SmallInput,
        );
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
fn typed(demo: &str, foreign: ForeignModules) -> (Tcx, Tast) {
    let (system, programs) = parse_project(demo);
    let fiducia = Fiducia { system, programs };
    let (decls, rast, _) = build_rast(&fiducia, foreign).unwrap();
    typing(decls, rast)
}

/// Checkpoint `contract`: every import's contracts lifted
/// (`foreign::extract`: Frama-C's `fic-acsl` once per annotated C file,
/// `pancake2viper` per Pancake block) over a `tast` built outside the
/// timed loop, on pingpong, the demo with C contracts (`rounds.c`).
/// Seconds per iteration, so the `contracts` group samples ten times;
/// skipped where Frama-C is not available.
fn bench_checkpoint_contract(c: &mut Criterion) {
    if !frama_c_available() {
        println!("checkpoint contract  skipped: frama-c not found");
        return;
    }
    let (tcx, tast) = typed("pingpong", load_foreign("pingpong"));
    let (_, peak) = measure_memory(|| extract(&tcx.decls, &tast).unwrap());
    print_peak("contract", peak);

    c.bench_function("checkpoint: contract (pingpong)", |b| {
        b.iter(|| black_box(extract(&tcx.decls, &tast).unwrap()));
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
