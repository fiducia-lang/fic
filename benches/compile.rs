use criterion::{criterion_group, criterion_main, Criterion};
use fic::ast::{Fiducia, PdProgram};
use fic::codegen::lower;
use fic::compile::{compile_c_file, generate_image, paired_driver_sources};
use fic::emit::c::generate as generate_c;
use fic::emit::dot::render as render_dot;
use fic::foreign::pnk::ContractTable;
use fic::foreign::{ForeignLang, ForeignModules};
use fic::parser::{parse_foreign, parse_program, parse_system};
use fic::pass::const_eval::eval as eval_consts;
use fic::pass::layout::layout;
use fic::pass::resolve::resolve;
use fic::pass::symtab::build as build_symtab;
use fic::pass::tyctx::build as build_tyctx;
use fic::pass::typecheck::typecheck;
use fic::uppaal::render as render_uppaal;
use microkit_tool::argparse::Args;
use microkit_tool::sel4::Config;
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashSet;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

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

/// Run a closure and return (result, peak_bytes) during its execution.
fn measure_memory<T>(f: impl FnOnce() -> T) -> (T, usize) {
    ALLOC.reset();
    let baseline = ALLOC.current();
    let result = f();
    let peak = ALLOC.peak();
    (result, peak - baseline)
}

fn parse_project() -> (fic::ast::System, Vec<PdProgram>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let fis_path = dir.join("datadiode.fis");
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

/// The C files the demo imports, read once: (on-disk location, identity,
/// language, source). Identity = the path as written, which is already
/// normal for the demo — the same value `parse_project` records on each
/// `Import`, so the store and the imports line up as the driver's would.
fn read_headers() -> Vec<(PathBuf, PathBuf, ForeignLang, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let (_, programs) = parse_project();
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

/// The loaded-modules store the pipeline checkpoints consume — built once,
/// *outside* their timed loops, so `symtab`/`resolve`/... exercise the real
/// foreign paths (declarations, alias namespace, call-site resolution)
/// without libclang's time inside them. The reader is timed on its own in
/// `imports`.
fn load_foreign() -> ForeignModules {
    let mut store = ForeignModules::new();
    for (file, path, lang, src) in read_headers() {
        store.insert(parse_foreign(&src, &file, path, lang).expect("libclang"));
    }
    store
}

/// Pipeline checkpoint: read the imported C files with libclang, as
/// `main::load_imports` does after parsing — the reader alone, sources
/// already in memory. This is where the FFI's cost lives (a real
/// preprocessor pass per header); `parse` stays the fic parser alone.
/// Peak heap here is the Rust side only — libclang allocates through its
/// own allocator, which the tracking allocator does not see.
/// METRICS.md folds this row into its `parse` column (benchmark.yml).
fn bench_checkpoint_imports(c: &mut Criterion) {
    let headers = read_headers();
    let (_, peak) = measure_memory(|| {
        for (file, path, lang, src) in &headers {
            parse_foreign(src, file, path.clone(), *lang).expect("libclang");
        }
    });
    println!(
        "checkpoint imports    peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: imports (datadiode)", |b| {
        b.iter(|| {
            for (file, path, lang, src) in &headers {
                parse_foreign(black_box(src), file, path.clone(), *lang).expect("libclang");
            }
        });
    });
}

/// Pipeline checkpoint: parse .fis + all .fi files (equivalent to --emit=rawast).
fn bench_checkpoint_parse(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let fis_path = dir.join("datadiode.fis");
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

    let (_, peak) = measure_memory(|| {
        parse_system(&fis_input).unwrap();
        for content in &fi_contents {
            parse_program(content).unwrap();
        }
    });
    println!(
        "checkpoint parse      peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: parse (datadiode)", |b| {
        b.iter(|| {
            parse_system(black_box(&fis_input)).unwrap();
            for content in &fi_contents {
                parse_program(black_box(content)).unwrap();
            }
        });
    });
}

/// Pipeline checkpoint: parse + symbol table (the declare phase).
fn bench_checkpoint_symtab(c: &mut Criterion) {
    let foreign = load_foreign();
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        build_symtab(&fiducia, &foreign).unwrap();
    });
    println!(
        "checkpoint symtab     peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: symtab (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            build_symtab(black_box(&fiducia), &foreign).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + symtab + resolve + const_eval.
fn bench_checkpoint_resolve(c: &mut Criterion) {
    let foreign = load_foreign();
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        let symtab = build_symtab(&fiducia, &foreign).unwrap();
        resolve(&symtab).unwrap();
        eval_consts(&symtab).unwrap();
    });
    println!(
        "checkpoint resolve    peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: resolve (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            let symtab = build_symtab(&fiducia, &foreign).unwrap();
            resolve(&symtab).unwrap();
            eval_consts(&symtab).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + symtab + resolve + const_eval + layout + typecheck
/// (the full front-end, equivalent to `fic --check`).
fn bench_checkpoint_typecheck(c: &mut Criterion) {
    let foreign = load_foreign();
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        let symtab = build_symtab(&fiducia, &foreign).unwrap();
        resolve(&symtab).unwrap();
        eval_consts(&symtab).unwrap();
        layout(&symtab).unwrap();
        typecheck(&symtab).unwrap();
    });
    println!(
        "checkpoint typecheck  peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: typecheck (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            let symtab = build_symtab(&fiducia, &foreign).unwrap();
            resolve(&symtab).unwrap();
            eval_consts(&symtab).unwrap();
            layout(&symtab).unwrap();
            typecheck(&symtab).unwrap();
        });
    });
}

/// Emit checkpoint: full front-end + layout + typecheck + DOT graph
/// rendering (equivalent to `--emit=dot` minus the final `fs::write`, so
/// file-system noise stays out of the samples — #358).
fn bench_checkpoint_emit_dot(c: &mut Criterion) {
    let foreign = load_foreign();

    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        let symtab = build_symtab(&fiducia, &foreign).unwrap();
        resolve(&symtab).unwrap();
        eval_consts(&symtab).unwrap();
        let layout = layout(&symtab).unwrap();
        typecheck(&symtab).unwrap();
        render_dot(&fiducia, &layout).unwrap();
    });
    println!(
        "checkpoint emit_dot   peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: emit_dot (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            let symtab = build_symtab(&fiducia, &foreign).unwrap();
            resolve(&symtab).unwrap();
            eval_consts(&symtab).unwrap();
            let layout = layout(&symtab).unwrap();
            typecheck(&symtab).unwrap();
            black_box(render_dot(black_box(&fiducia), black_box(&layout)).unwrap());
        });
    });
}

/// Emit checkpoint: full front-end + UPPAAL XTA model rendering
/// (equivalent to `--emit=xta` minus the final `fs::write` — #358).
/// Layout now runs universally (#233), so this checkpoint includes it
/// even though UPPAAL itself doesn't read the resulting `VaddrLayout`.
/// `render` flattens each PD to its `fir::Orchestration` first, so this is
/// the checkpoint that measures the `Process → Ccfg` flattening.
fn bench_checkpoint_emit_xta(c: &mut Criterion) {
    let foreign = load_foreign();

    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        let symtab = build_symtab(&fiducia, &foreign).unwrap();
        resolve(&symtab).unwrap();
        let env = eval_consts(&symtab).unwrap();
        layout(&symtab).unwrap();
        typecheck(&symtab).unwrap();
        render_uppaal(&symtab, &env, &ContractTable::default()).unwrap();
    });
    println!(
        "checkpoint emit_xta   peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: emit_xta (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            let symtab = build_symtab(&fiducia, &foreign).unwrap();
            resolve(&symtab).unwrap();
            let env = eval_consts(&symtab).unwrap();
            layout(&symtab).unwrap();
            typecheck(&symtab).unwrap();
            black_box(
                render_uppaal(
                    black_box(&symtab),
                    black_box(&env),
                    &ContractTable::default(),
                )
                .unwrap(),
            );
        });
    });
}

/// Pipeline checkpoint: full image generation (equivalent to --emit=img).
///
/// Unlike `emit_dot`/`emit_xta`, this one writes files and shells out to
/// the cross toolchain inside the timed loop by design — that *is* image
/// generation — so its samples are I/O-bound and its Δ is not an emitter
/// regression signal.
fn bench_checkpoint_gen_img(c: &mut Criterion) {
    let foreign = load_foreign();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let board = "qemu_virt_aarch64".to_string();
    let profile = "debug".to_string();
    let sdk = microkit_tool::sdk::Sdk::discover().unwrap();

    let report = dir.join("build/report.txt");
    let out = dir.join("build/datadiode.img");
    let search_paths = vec![dir.join("build")];
    let args = Args {
        sdf_path: Path::new("").to_path_buf(),
        board: board.clone(),
        config: profile.clone(),
        report_path: report,
        capdl_json_path: None,
        viper_output_dir: None,
        output_path: out,
        search_paths,
        requested_image_type: microkit_tool::argparse::RequestedImageType::Unspecified,
        override_kernel: None,
    };
    let config = Config::build_kernel_config(&args, &sdk).expect("failed to load Microkit config");
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        let symtab = build_symtab(&fiducia, &foreign).unwrap();
        resolve(&symtab).unwrap();
        let env = eval_consts(&symtab).unwrap();
        let types = build_tyctx(&symtab, &env).unwrap();
        let layout = layout(&symtab).unwrap();
        typecheck(&symtab).unwrap();
        let mut sdf = lower(&config, &fiducia, &layout).unwrap();
        let gen_dir = dir.join("build/gen");
        fs::create_dir_all(&gen_dir).unwrap();
        for f in generate_c(&symtab, &env, &types).unwrap() {
            fs::write(gen_dir.join(&f.name), &f.content).unwrap();
        }
        let mut compiled = HashSet::new();
        for pd in sdf.protection_domains.as_slice() {
            let driver_sources = paired_driver_sources(&symtab, &pd.name, &dir);
            compile_c_file(
                gen_dir.join(format!("{}.c", pd.name)).as_path(),
                &board,
                &profile,
                &[dir.as_path(), gen_dir.as_path()],
                dir.join("build").as_path(),
                &driver_sources,
                &[],
                &mut compiled,
            )
            .unwrap();
        }
        let search_paths = vec![dir.join("build")];
        generate_image(&config, &mut sdf, &args, &sdk).unwrap();
    });
    println!(
        "checkpoint gen_img    peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: gen_img (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            let symtab = build_symtab(&fiducia, &foreign).unwrap();
            resolve(&symtab).unwrap();
            let env = eval_consts(&symtab).unwrap();
            let types = build_tyctx(&symtab, &env).unwrap();
            let layout = layout(&symtab).unwrap();
            typecheck(&symtab).unwrap();
            let mut sdf =
                lower(black_box(&config), black_box(&fiducia), black_box(&layout)).unwrap();
            let gen_dir = dir.join("build/gen");
            fs::create_dir_all(&gen_dir).unwrap();
            for f in generate_c(&symtab, &env, &types).unwrap() {
                fs::write(gen_dir.join(&f.name), &f.content).unwrap();
            }
            let mut compiled = HashSet::new();
            for pd in sdf.protection_domains.as_slice() {
                let driver_sources = paired_driver_sources(&symtab, &pd.name, &dir);
                compile_c_file(
                    gen_dir.join(format!("{}.c", pd.name)).as_path(),
                    &board,
                    &profile,
                    &[dir.as_path(), gen_dir.as_path()],
                    dir.join("build").as_path(),
                    &driver_sources,
                    &[],
                    &mut compiled,
                )
                .unwrap();
            }
            let search_paths = vec![dir.join("build")];
            generate_image(&config, &mut sdf, &args, &sdk).unwrap();
        });
    });
}

criterion_group!(
    benches,
    bench_checkpoint_parse,
    bench_checkpoint_imports,
    bench_checkpoint_symtab,
    bench_checkpoint_resolve,
    bench_checkpoint_typecheck,
    bench_checkpoint_emit_dot,
    bench_checkpoint_emit_xta,
    bench_checkpoint_gen_img,
);
criterion_main!(benches);
