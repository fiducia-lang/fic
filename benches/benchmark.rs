use criterion::{criterion_group, criterion_main, Criterion};
use fic::ast::{Fiducia, PdProgram};
use fic::codegen::lower;
use fic::compile::{compile_c_file, generate_image, paired_driver_sources};
use fic::emit::c::generate as generate_c;
use fic::emit::dot::write_dot;
use fic::parser::{parse_program, parse_system};
use fic::pass::const_eval::eval as eval_consts;
use fic::pass::materialize::materialize;
use fic::pass::resolve::resolve;
use fic::pass::symtab::build as build_symtab;
use fic::pass::typecheck::typecheck;
use fic::uppaal::emit as emit_uppaal;
use microkit_tool::argparse::Args;
use microkit_tool::sel4::Config;
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashSet;
use std::fs;
use std::hint::black_box;
use std::path::Path;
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
        programs.push(PdProgram { pd_name, program });
    }

    (system, programs)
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
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia {
            system,
            programs,
            foreign: Vec::new(),
        };
        build_symtab(&fiducia).unwrap();
    });
    println!(
        "checkpoint symtab     peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: symtab (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia {
                system,
                programs,
                foreign: Vec::new(),
            };
            build_symtab(black_box(&fiducia)).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + symtab + resolve + const_eval.
fn bench_checkpoint_resolve(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia {
            system,
            programs,
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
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
            let fiducia = Fiducia {
                system,
                programs,
                foreign: Vec::new(),
            };
            let symtab = build_symtab(&fiducia).unwrap();
            resolve(&symtab).unwrap();
            eval_consts(&symtab).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + symtab + resolve + const_eval + layout + typecheck
/// (the full front-end, equivalent to `fic --check`).
fn bench_checkpoint_typecheck(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia {
            system,
            programs,
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        eval_consts(&symtab).unwrap();
        materialize(&symtab).unwrap();
        typecheck(&symtab).unwrap();
    });
    println!(
        "checkpoint typecheck  peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: typecheck (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia {
                system,
                programs,
                foreign: Vec::new(),
            };
            let symtab = build_symtab(&fiducia).unwrap();
            resolve(&symtab).unwrap();
            eval_consts(&symtab).unwrap();
            materialize(&symtab).unwrap();
            typecheck(&symtab).unwrap();
        });
    });
}

/// Emit checkpoint: full front-end + layout + typecheck + DOT graph
/// emission (equivalent to `--emit=dot`).
fn bench_checkpoint_emit_dot(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    fs::create_dir_all(dir.join("build")).unwrap();
    let out_path = dir
        .join("build/datadiode.dot")
        .to_string_lossy()
        .to_string();

    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia {
            system,
            programs,
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        eval_consts(&symtab).unwrap();
        let layout = materialize(&symtab).unwrap();
        typecheck(&symtab).unwrap();
        write_dot(&fiducia, &layout, &out_path).unwrap();
    });
    println!(
        "checkpoint emit_dot   peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: emit_dot (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia {
                system,
                programs,
                foreign: Vec::new(),
            };
            let symtab = build_symtab(&fiducia).unwrap();
            resolve(&symtab).unwrap();
            eval_consts(&symtab).unwrap();
            let layout = materialize(&symtab).unwrap();
            typecheck(&symtab).unwrap();
            write_dot(black_box(&fiducia), black_box(&layout), &out_path).unwrap();
        });
    });
}

/// Emit checkpoint: full front-end + UPPAAL XTA model emission
/// (equivalent to `--emit=xta`). Materialize now runs universally (#233),
/// so this checkpoint includes it even though UPPAAL itself doesn't read
/// the resulting `VaddrLayout`.
fn bench_checkpoint_emit_xta(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    fs::create_dir_all(dir.join("build")).unwrap();
    let out_path = dir
        .join("build/datadiode.xml")
        .to_string_lossy()
        .to_string();

    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia {
            system,
            programs,
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        let env = eval_consts(&symtab).unwrap();
        materialize(&symtab).unwrap();
        typecheck(&symtab).unwrap();
        emit_uppaal(&symtab, &env, &out_path).unwrap();
    });
    println!(
        "checkpoint emit_xta   peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: emit_xta (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia {
                system,
                programs,
                foreign: Vec::new(),
            };
            let symtab = build_symtab(&fiducia).unwrap();
            resolve(&symtab).unwrap();
            let env = eval_consts(&symtab).unwrap();
            materialize(&symtab).unwrap();
            typecheck(&symtab).unwrap();
            emit_uppaal(&symtab, &env, &out_path).unwrap();
        });
    });
}

/// Pipeline checkpoint: full image generation (equivalent to --emit=img)
fn bench_checkpoint_gen_img(c: &mut Criterion) {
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
        let fiducia = Fiducia {
            system,
            programs,
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        let env = eval_consts(&symtab).unwrap();
        let layout = materialize(&symtab).unwrap();
        typecheck(&symtab).unwrap();
        let mut sdf = lower(&config, &fiducia, &layout).unwrap();
        let gen_dir = dir.join("build/gen");
        fs::create_dir_all(&gen_dir).unwrap();
        for f in generate_c(&symtab, &env).unwrap() {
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
            let fiducia = Fiducia {
                system,
                programs,
                foreign: Vec::new(),
            };
            let symtab = build_symtab(&fiducia).unwrap();
            resolve(&symtab).unwrap();
            let env = eval_consts(&symtab).unwrap();
            let layout = materialize(&symtab).unwrap();
            typecheck(&symtab).unwrap();
            let mut sdf =
                lower(black_box(&config), black_box(&fiducia), black_box(&layout)).unwrap();
            let gen_dir = dir.join("build/gen");
            fs::create_dir_all(&gen_dir).unwrap();
            for f in generate_c(&symtab, &env).unwrap() {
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
    bench_checkpoint_symtab,
    bench_checkpoint_resolve,
    bench_checkpoint_typecheck,
    bench_checkpoint_emit_dot,
    bench_checkpoint_emit_xta,
    bench_checkpoint_gen_img,
);
criterion_main!(benches);
