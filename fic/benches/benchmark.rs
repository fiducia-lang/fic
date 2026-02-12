use criterion::{black_box, criterion_group, criterion_main, Criterion};
use fic::lower::lower;
use fic::parser::{parse_system, parse_program};
use fic::project::parse_project;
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

fn bench_lower(c: &mut Criterion) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode/datadiode.fis");
    let input = fs::read_to_string(&path).unwrap();
    let system = parse_system(&input).unwrap();

    let (_, peak) = measure_memory(|| lower(&system));
    println!(
        "lower                 peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("lower (datadiode)", |b| {
        b.iter(|| lower(black_box(&system)));
    });
}

fn bench_project_end_to_end(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");

    let (_, peak) = measure_memory(|| parse_project(&dir).unwrap());
    println!(
        "project end-to-end    peak heap: {peak} bytes ({:.1} KB)",
        peak as f64 / 1024.0
    );

    c.bench_function("project end-to-end (datadiode)", |b| {
        b.iter(|| parse_project(black_box(&dir)).unwrap());
    });
}

criterion_group!(
    benches,
    bench_parse_fis,
    bench_parse_fi,
    bench_lower,
    bench_project_end_to_end,
);
criterion_main!(benches);
