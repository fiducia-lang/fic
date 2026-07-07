use criterion::{criterion_group, criterion_main, Criterion};
use fic::codegen::lower;
use fic::compile::{compile_c_file, generate_image};
use fic::emit::c::generate as generate_c;
use fic::parser::{parse_program, parse_system};
use fic::ast::{Fiducia, PdProgram};
use fic::pass::data::check_data;
use fic::pass::layout::Layout as FicLayout;
use fic::pass::resolve::resolve;
use fic::pass::typecheck::typecheck;
use fic::uppaal::emit as emit_uppaal;
use microkit_tool::sel4::Config;
use std::alloc::{GlobalAlloc, Layout, System};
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

/// Pipeline checkpoint: parse .fis + all .fi files (equivalent to --emit=rawast)
fn bench_checkpoint_rawast(c: &mut Criterion) {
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
        "checkpoint rawast     peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: rawast (datadiode)", |b| {
        b.iter(|| {
            parse_system(black_box(&fis_input)).unwrap();
            for content in &fi_contents {
                parse_program(black_box(content)).unwrap();
            }
        });
    });
}

/// Pipeline checkpoint: parse + check_data (data-layer validation).
fn bench_checkpoint_data(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, _) = parse_project();
        check_data(&system).unwrap();
    });
    println!(
        "checkpoint data       peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: data (datadiode)", |b| {
        b.iter(|| {
            let (system, _) = parse_project();
            check_data(black_box(&system)).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + check_data + resolve (name resolution).
fn bench_checkpoint_resolve(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        check_data(&system).unwrap();
        resolve(&system, &programs).unwrap();
    });
    println!(
        "checkpoint resolve    peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: resolve (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            check_data(black_box(&system)).unwrap();
            resolve(black_box(&system), black_box(&programs)).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + check_data + resolve (equivalent to
/// `--emit=ast`; stops before layout, so no derived ids/vaddrs).
fn bench_checkpoint_ast(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        check_data(&system).unwrap();
        resolve(&system, &programs).unwrap();
    });
    println!(
        "checkpoint ast        peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: ast (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            check_data(black_box(&system)).unwrap();
            resolve(black_box(&system), black_box(&programs)).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + check_data + resolve + layout (channel/IRQ
/// id allocation + mapping vaddr resolution).
fn bench_checkpoint_layout(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        check_data(&system).unwrap();
        resolve(&system, &programs).unwrap();
        let fiducia = Fiducia { system, programs };
        FicLayout::compute(&fiducia).unwrap();
    });
    println!(
        "checkpoint layout     peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: layout (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            check_data(black_box(&system)).unwrap();
            resolve(black_box(&system), black_box(&programs)).unwrap();
            let fiducia = Fiducia { system, programs };
            FicLayout::compute(black_box(&fiducia)).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + check_data + resolve + layout + typecheck
/// (the full front-end, equivalent to `fic --check`).
fn bench_checkpoint_typecheck(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        check_data(&system).unwrap();
        resolve(&system, &programs).unwrap();
        let fiducia = Fiducia { system, programs };
        FicLayout::compute(&fiducia).unwrap();
        typecheck(&fiducia.system, &fiducia.programs).unwrap();
    });
    println!(
        "checkpoint typecheck  peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: typecheck (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            check_data(black_box(&system)).unwrap();
            resolve(black_box(&system), black_box(&programs)).unwrap();
            let fiducia = Fiducia { system, programs };
            FicLayout::compute(black_box(&fiducia)).unwrap();
            typecheck(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
        });
    });
}

/// Emit checkpoint: full front-end + UPPAAL XTA model emission (--emit=xta).
/// WF2 is intentionally skipped — the diode topology is cyclic and the timed
/// model operates on it directly. No layout — uppaal doesn't touch ids/vaddrs.
fn bench_checkpoint_xta(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    fs::create_dir_all(dir.join("build")).unwrap();
    let xml = dir.join("build/datadiode.xml");
    let xml_path = xml.to_string_lossy().to_string();

    let (_, peak) = measure_memory(|| {
        let (system, programs) = parse_project();
        check_data(&system).unwrap();
        resolve(&system, &programs).unwrap();
        typecheck(&system, &programs).unwrap();
        let fiducia = Fiducia { system, programs };
        emit_uppaal(&fiducia, &xml_path).unwrap();
    });
    println!(
        "checkpoint xta        peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: xta (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            check_data(black_box(&system)).unwrap();
            resolve(black_box(&system), black_box(&programs)).unwrap();
            typecheck(black_box(&system), black_box(&programs)).unwrap();
            let fiducia = Fiducia { system, programs };
            emit_uppaal(black_box(&fiducia), &xml_path).unwrap();
        });
    });
}

/// Pipeline checkpoint: full image generation (equivalent to --emit=img)
fn bench_checkpoint_img(c: &mut Criterion) {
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
        let env = check_data(&system).unwrap();
        resolve(&system, &programs).unwrap();
        let fiducia = Fiducia { system, programs };
        let layout = FicLayout::compute(&fiducia).unwrap();
        typecheck(&fiducia.system, &fiducia.programs).unwrap();
        let mut sdf = lower(&config, &fiducia, &layout);
        let gen_dir = dir.join("build/gen");
        fs::create_dir_all(&gen_dir).unwrap();
        for f in generate_c(&fiducia, &env).unwrap() {
            fs::write(gen_dir.join(&f.name), &f.content).unwrap();
        }
        for pd in sdf.protection_domains.as_slice() {
            compile_c_file(
                gen_dir.join(format!("{}.c", pd.name)).as_path(),
                &board,
                &profile,
                &[dir.as_path(), gen_dir.as_path()],
                dir.join("build").as_path(),
                &[],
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
        "checkpoint img        peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: img (datadiode)", |b| {
        b.iter(|| {
            let (system, programs) = parse_project();
            let env = check_data(black_box(&system)).unwrap();
            resolve(black_box(&system), black_box(&programs)).unwrap();
            let fiducia = Fiducia { system, programs };
            let layout = FicLayout::compute(black_box(&fiducia)).unwrap();
            typecheck(black_box(&fiducia.system), black_box(&fiducia.programs)).unwrap();
            let mut sdf = lower(black_box(&config), black_box(&fiducia), black_box(&layout));
            let gen_dir = dir.join("build/gen");
            fs::create_dir_all(&gen_dir).unwrap();
            for f in generate_c(&fiducia, &env).unwrap() {
                fs::write(gen_dir.join(&f.name), &f.content).unwrap();
            }
            for pd in sdf.protection_domains.as_slice() {
                compile_c_file(
                    gen_dir.join(format!("{}.c", pd.name)).as_path(),
                    &board,
                    &profile,
                    &[dir.as_path(), gen_dir.as_path()],
                    dir.join("build").as_path(),
                    &[],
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
    bench_checkpoint_rawast,
    bench_checkpoint_data,
    bench_checkpoint_resolve,
    bench_checkpoint_ast,
    bench_checkpoint_layout,
    bench_checkpoint_typecheck,
    bench_checkpoint_xta,
    bench_checkpoint_img,
);
criterion_main!(benches);
