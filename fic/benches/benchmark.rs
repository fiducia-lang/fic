use criterion::{black_box, criterion_group, criterion_main, Criterion};
use fic::lower::lower;
use fic::parser::{parse, parse_program};
use fic::project::parse_project;
use std::fs;
use std::path::Path;

fn bench_parse_fis(c: &mut Criterion) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode/datadiode.fis");
    let input = fs::read_to_string(&path).unwrap();

    c.bench_function("parse .fis (datadiode)", |b| {
        b.iter(|| parse(black_box(&input)).unwrap());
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
    let system = parse(&input).unwrap();

    c.bench_function("lower (datadiode)", |b| {
        b.iter(|| lower(black_box(&system)));
    });
}

fn bench_project_end_to_end(c: &mut Criterion) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");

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
