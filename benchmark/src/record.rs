//! METRICS.md's row for this version, one per minor series: a patch release
//! replaces its series' row. Each IR (ast, rast, tast, ccfg) and the image
//! (`gen_img`) is SLOC / time / peak heap, the image's size for `gen_img`; the
//! `load` checkpoint (the foreign readers) folds into ast, and `contract`
//! (the verifiers) is not recorded.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::Result;

use crate::criterion::{self, size};
use crate::{image, sloc, PR_IMAGE, PR_LOG};

const METRICS: &str = "METRICS.md";

/// A time to two decimals in its largest unit.
fn seconds(secs: f64) -> String {
    let (v, unit) = [(1.0, "s"), (1e-3, "ms"), (1e-6, "µs")]
        .into_iter()
        .find(|(scale, _)| secs >= *scale)
        .map_or((secs * 1e9, "ns"), |(scale, unit)| (secs / scale, unit));
    format!("{v:.2} {unit}")
}

pub fn write(build_secs: u64, date: &str) -> Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    let mut time: BTreeMap<String, f64> = criterion::read(Path::new("target/criterion"))
        .into_iter()
        .filter_map(|(k, c)| Some((k, c.pr? / 1e9)))
        .collect();
    let mut heap = criterion::heap(&fs::read_to_string(PR_LOG).unwrap_or_default());
    if let (Some(t), Some(a)) = (time.get("load").copied(), time.get_mut("ast")) {
        *a += t;
    }
    if let (Some(h), Some(a)) = (heap.get("load").copied(), heap.get_mut("ast")) {
        *a += h;
    }
    if let image::Report::Built(i) = image::read(PR_IMAGE) {
        time.insert("gen_img".into(), i.build_s);
        heap.insert("gen_img".into(), i.img_bytes);
    }
    let mut cells = vec![format!("{build_secs} / {}", sloc::count(&["src"])?)];
    for (name, paths) in sloc::BUCKETS {
        cells.push(format!(
            "{} / {} / {}",
            sloc::count(paths)?,
            time.get(name).map_or("—".into(), |s| seconds(*s)),
            heap.get(name).map_or("—".into(), |b| size(*b)),
        ));
    }
    let row = format!("| v{version} | {date} | {} |", cells.join(" | "));
    let text = fs::read_to_string(METRICS)?;
    fs::write(METRICS, upsert(&text, version, &row))?;
    println!("{version}");
    Ok(())
}

/// `text` with `row` replacing the last row when that is the same minor
/// series, else appended. Rows run in release order, so only the last can be.
fn upsert(text: &str, version: &str, row: &str) -> String {
    let series = |v: &str| v.rsplit_once('.').map(|(s, _)| s.to_owned());
    let mut lines: Vec<&str> = text.lines().collect();
    let last = lines.iter().rposition(|l| l.starts_with('|'));
    let same = last.is_some_and(|i| {
        let v = lines[i].trim_start_matches(['|', ' ', 'v']);
        series(v.split_whitespace().next().unwrap_or("")) == series(version)
    });
    match last {
        Some(i) if same => lines[i] = row,
        _ => lines.push(row),
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "# fic metrics\n\n| Version | Date |\n|---|---|\n| v2.70.0 | old |\n";

    #[test]
    fn a_new_series_appends_and_a_patch_replaces() {
        let added = upsert(TABLE, "2.71.0", "| v2.71.0 | new |");
        assert!(
            added.ends_with("| v2.70.0 | old |\n| v2.71.0 | new |\n"),
            "{added}"
        );
        let patched = upsert(&added, "2.71.1", "| v2.71.1 | patch |");
        assert!(
            patched.ends_with("| v2.70.0 | old |\n| v2.71.1 | patch |\n"),
            "{patched}"
        );
    }

    #[test]
    fn times_take_their_largest_unit() {
        assert_eq!(seconds(1.06), "1.06 s");
        assert_eq!(seconds(0.000_229_75), "229.75 µs");
        assert_eq!(seconds(0.002_71), "2.71 ms");
    }
}
