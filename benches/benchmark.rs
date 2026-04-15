use criterion::{black_box, criterion_group, criterion_main, Criterion};
use fic::config::init_config;
use fic::lower::lower;
use fic::parser::{parse_program, parse_system, Fiducia, PdProgram};
use fic::typecheck::typecheck;
use fic::validate::validate;
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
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

fn bench_parse_fis(c: &mut Criterion) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode/datadiode.fis");
    let input = fs::read_to_string(&path).unwrap();

    let (_, peak) = measure_memory(|| parse_system(&input).unwrap());
    println!(
        "parse .fis            peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("parse .fis (datadiode)", |b| {
        b.iter(|| parse_system(black_box(&input)).unwrap());
    });
}

fn bench_parse_fi(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    let fi_files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            if p.extension()? == "fi" {
                Some(fs::read_to_string(&p).unwrap())
            } else {
                None
            }
        })
        .collect();

    let (_, peak) = measure_memory(|| {
        for content in &fi_files {
            parse_program(content).unwrap();
        }
    });
    println!(
        "parse .fi (3 files)   peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("parse .fi files (datadiode, 3 files)", |b| {
        b.iter(|| {
            for content in &fi_files {
                parse_program(black_box(content)).unwrap();
            }
        });
    });
}

fn parse_project() -> (fic::parser::ast::System, Vec<PdProgram>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    let fis_path = dir.join("datadiode.fis");
    let fis_input = fs::read_to_string(&fis_path).unwrap();
    let mut system = parse_system(&fis_input).unwrap();
    system.filename = fis_path.display().to_string();

    let mut programs = Vec::new();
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
    for fi_path in &fi_files {
        let content = fs::read_to_string(fi_path).unwrap();
        let pd_name = fi_path.file_stem().unwrap().to_str().unwrap().to_string();
        let mut program = parse_program(&content).unwrap();
        program.filename = fi_path.display().to_string();
        programs.push(PdProgram { pd_name, program });
    }

    (system, programs)
}

fn bench_validate(c: &mut Criterion) {
    let (system, programs) = parse_project();

    let (_, peak) = measure_memory(|| validate(&system, &mut programs.clone()));
    println!(
        "validate              peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("validate (datadiode)", |b| {
        b.iter(|| validate(black_box(&system), &mut black_box(programs.clone())));
    });
}

fn bench_typecheck(c: &mut Criterion) {
    let (system, programs) = parse_project();

    let (_, peak) = measure_memory(|| typecheck(&system, &programs));
    println!(
        "typecheck             peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("typecheck (datadiode)", |b| {
        b.iter(|| typecheck(black_box(&system), black_box(&programs)));
    });
}

fn bench_lower(c: &mut Criterion) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode/datadiode.fis");
    let input = fs::read_to_string(&path).unwrap();
    let system = parse_system(&input).unwrap();
    let fiducia = Fiducia {
        system,
        programs: Vec::new(),
    };
    let config =
        fic::config::init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();

    let (_, peak) = measure_memory(|| lower(&config, &fiducia));
    println!(
        "lower                 peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("lower (datadiode)", |b| {
        b.iter(|| lower(black_box(&config), black_box(&fiducia)));
    });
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
                if p.extension()? == "fi" { Some(p) } else { None }
            })
            .collect();
        paths.sort();
        paths.iter().map(|p| fs::read_to_string(p).unwrap()).collect()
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

/// Pipeline checkpoint: parse + validate (equivalent to --emit=ast)
fn bench_checkpoint_ast(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, mut programs) = parse_project();
        validate(&system, &mut programs).unwrap();
    });
    println!(
        "checkpoint ast        peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: ast (datadiode)", |b| {
        b.iter(|| {
            let (system, mut programs) = parse_project();
            validate(black_box(&system), black_box(&mut programs)).unwrap();
        });
    });
}

/// Pipeline checkpoint: parse + validate + typecheck
fn bench_checkpoint_typecheck(c: &mut Criterion) {
    let (_, peak) = measure_memory(|| {
        let (system, mut programs) = parse_project();
        validate(&system, &mut programs).unwrap();
        typecheck(&system, &programs).unwrap();
    });
    println!(
        "checkpoint typecheck  peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("checkpoint: typecheck (datadiode)", |b| {
        b.iter(|| {
            let (system, mut programs) = parse_project();
            validate(black_box(&system), black_box(&mut programs)).unwrap();
            typecheck(black_box(&system), black_box(&programs)).unwrap();
        });
    });
}

criterion_group!(
    benches,
    bench_parse_fis,
    bench_parse_fi,
    bench_validate,
    bench_typecheck,
    bench_lower,
    bench_checkpoint_rawast,
    bench_checkpoint_ast,
    bench_checkpoint_typecheck,
);
criterion_main!(benches);
