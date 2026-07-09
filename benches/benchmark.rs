use criterion::{criterion_group, criterion_main, Criterion};
use fic::ast::{Fiducia, PdProgram};
use fic::codegen::lower;
use fic::compile::{compile_c_file, generate_image, paired_driver_sources};
use fic::emit::c::generate as generate_c;
use fic::emit::dot::write_dot;
use fic::emit::sdf::lower as lower_sdf;
use fic::emit::xml::write_system_xml;
use fic::parser::{parse_program, parse_system};
use fic::pass::data::check_data;
use fic::pass::materialize::materialize;
use fic::pass::resolve::resolve;
use fic::pass::typecheck::typecheck;
use fic::uppaal::emit as emit_uppaal;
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
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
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
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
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

/// Pipeline checkpoint: parse + check_data + resolve (name resolution).
fn bench_checkpoint_resolve(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        check_data(&fiducia).unwrap();
        resolve(&fiducia.system, &fiducia.programs).unwrap();
    });
    println!(
        "checkpoint resolve    peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: resolve (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            check_data(black_box(&fiducia)).unwrap();
            resolve(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + check_data + resolve + layout + typecheck
/// (the full front-end, equivalent to `fic --check`).
fn bench_checkpoint_typecheck(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        check_data(&fiducia).unwrap();
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        materialize(&symtab, &fiducia).unwrap();
        typecheck(&fiducia.system, &fiducia.programs).unwrap();
    });
    println!(
        "checkpoint typecheck  peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: typecheck (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            check_data(black_box(&fiducia)).unwrap();
            let symtab = resolve(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            materialize(black_box(&symtab), black_box(&fiducia)).unwrap();
            typecheck(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
        });
    });
}

/// Emit checkpoint: full front-end + layout + typecheck + SDF XML emission
/// (equivalent to `--emit=sdf`).
fn bench_checkpoint_emit_sdf(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    fs::create_dir_all(dir.join("build")).unwrap();
    let out_path = dir
        .join("build/datadiode-sdf.xml")
        .to_string_lossy()
        .to_string();

    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        check_data(&fiducia).unwrap();
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        typecheck(&fiducia.system, &fiducia.programs).unwrap();
        let ir = lower_sdf(&fiducia, &layout).unwrap();
        write_system_xml(&ir, &out_path).unwrap();
    });
    println!(
        "checkpoint emit_sdf   peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: emit_sdf (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            check_data(black_box(&fiducia)).unwrap();
            let symtab = resolve(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            let layout = materialize(black_box(&symtab), black_box(&fiducia)).unwrap();
            typecheck(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            let ir = lower_sdf(black_box(&fiducia), black_box(&layout)).unwrap();
            write_system_xml(black_box(&ir), &out_path).unwrap();
        });
    });
}

/// Emit checkpoint: full front-end + layout + typecheck + DOT graph
/// emission (equivalent to `--emit=dot`).
fn bench_checkpoint_emit_dot(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    fs::create_dir_all(dir.join("build")).unwrap();
    let out_path = dir
        .join("build/datadiode.dot")
        .to_string_lossy()
        .to_string();

    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        check_data(&fiducia).unwrap();
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        typecheck(&fiducia.system, &fiducia.programs).unwrap();
        write_dot(&fiducia, &layout, &out_path).unwrap();
    });
    println!(
        "checkpoint emit_dot   peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: emit_dot (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            check_data(black_box(&fiducia)).unwrap();
            let symtab = resolve(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            let layout = materialize(black_box(&symtab), black_box(&fiducia)).unwrap();
            typecheck(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            write_dot(black_box(&fiducia), black_box(&layout), &out_path).unwrap();
        });
    });
}

/// Emit checkpoint: full front-end + UPPAAL XTA model emission
/// (equivalent to `--emit=xta`). Materialize now runs universally (#233),
/// so this checkpoint includes it even though UPPAAL itself doesn't read
/// the resulting `VaddrLayout`.
fn bench_checkpoint_emit_xta(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    fs::create_dir_all(dir.join("build")).unwrap();
    let out_path = dir
        .join("build/datadiode.xml")
        .to_string_lossy()
        .to_string();

    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        check_data(&fiducia).unwrap();
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        materialize(&symtab, &fiducia).unwrap();
        typecheck(&fiducia.system, &fiducia.programs).unwrap();
        emit_uppaal(&fiducia, &out_path).unwrap();
    });
    println!(
        "checkpoint emit_xta   peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: emit_xta (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            check_data(black_box(&fiducia)).unwrap();
            let symtab = resolve(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            materialize(black_box(&symtab), black_box(&fiducia)).unwrap();
            typecheck(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            emit_uppaal(black_box(&fiducia), &out_path).unwrap();
        });
    });
}

/// Pipeline checkpoint: full image generation (equivalent to --emit=img)
fn bench_checkpoint_gen_img(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    let board = "qemu_virt_aarch64".to_string();
    let profile = "debug".to_string();
    let sdk_dir =
        std::env::var("MICROKIT_SDK").expect("MICROKIT_SDK must be set for img benchmark");
    let config = Config::from_board_profile(&board, &profile, std::path::Path::new(&sdk_dir))
        .expect("failed to load Microkit config");
    let out = dir.join("build/datadiode.img");
    let report = dir.join("build/report.txt");

    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        let fiducia = Fiducia { system, programs };
        let env = check_data(&fiducia).unwrap();
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        typecheck(&fiducia.system, &fiducia.programs).unwrap();
        let mut sdf = lower(&config, &fiducia, &layout).unwrap();
        let gen_dir = dir.join("build/gen");
        fs::create_dir_all(&gen_dir).unwrap();
        for f in generate_c(&fiducia, &env).unwrap() {
            fs::write(gen_dir.join(&f.name), &f.content).unwrap();
        }
        let mut compiled = HashSet::new();
        for pd in sdf.protection_domains.as_slice() {
            let driver_sources = paired_driver_sources(&fiducia, &pd.name, &dir);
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
        generate_image(
            &config,
            &board,
            &profile,
            &mut sdf,
            search_paths,
            &out.to_string_lossy().to_string(),
            &report.to_string_lossy().to_string(),
        )
        .unwrap();
    });
    println!(
        "checkpoint gen_img    peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: gen_img (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let fiducia = Fiducia { system, programs };
            let env = check_data(black_box(&fiducia)).unwrap();
            let symtab = resolve(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            let layout = materialize(black_box(&symtab), black_box(&fiducia)).unwrap();
            typecheck(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            let mut sdf =
                lower(black_box(&config), black_box(&fiducia), black_box(&layout)).unwrap();
            let gen_dir = dir.join("build/gen");
            fs::create_dir_all(&gen_dir).unwrap();
            for f in generate_c(&fiducia, &env).unwrap() {
                fs::write(gen_dir.join(&f.name), &f.content).unwrap();
            }
            let mut compiled = HashSet::new();
            for pd in sdf.protection_domains.as_slice() {
                let driver_sources = paired_driver_sources(&fiducia, &pd.name, &dir);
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
            generate_image(
                black_box(&config),
                black_box(&board),
                black_box(&profile),
                &mut sdf,
                search_paths,
                &out.to_string_lossy().to_string(),
                &report.to_string_lossy().to_string(),
            )
            .unwrap();
        });
    });
}

criterion_group!(
    benches,
    bench_checkpoint_parse,
    bench_checkpoint_resolve,
    bench_checkpoint_typecheck,
    bench_checkpoint_emit_sdf,
    bench_checkpoint_emit_dot,
    bench_checkpoint_emit_xta,
    bench_checkpoint_gen_img,
);
criterion_main!(benches);
