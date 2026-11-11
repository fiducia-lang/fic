//! What criterion leaves in `target/criterion`, per checkpoint: this run
//! (`new/`), the saved main baseline (`main/`), and the change between them
//! (`change/`); plus the peak heap the bench prints.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

/// One checkpoint's times, in nanoseconds, and the change of the mean.
#[derive(Default)]
pub struct Checkpoint {
    pub pr: Option<f64>,
    pub main: Option<f64>,
    pub change: Option<Change>,
}

/// The relative change of the mean, and whether its 95% interval leaves out 0.
pub struct Change {
    pub mean: f64,
    pub significant: bool,
}

#[derive(Deserialize)]
struct Benchmark {
    full_id: String,
}

#[derive(Deserialize)]
struct Estimates {
    mean: Estimate,
    slope: Option<Estimate>,
}

#[derive(Deserialize)]
struct Estimate {
    point_estimate: f64,
    confidence_interval: Interval,
}

#[derive(Deserialize)]
struct Interval {
    lower_bound: f64,
    upper_bound: f64,
}

fn json<T: for<'a> Deserialize<'a>>(path: &Path) -> Option<T> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// criterion's own time: the slope where it fits one, else the mean.
fn typical(path: &Path) -> Option<f64> {
    let e: Estimates = json(path)?;
    Some(e.slope.unwrap_or(e.mean).point_estimate)
}

/// The checkpoints under `dir`, by name (`checkpoint: ast (datadiode)` is
/// `ast`).
pub fn read(dir: &Path) -> BTreeMap<String, Checkpoint> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let d = entry.path();
        let Some(b) = ["new", "main"]
            .iter()
            .find_map(|side| json::<Benchmark>(&d.join(side).join("benchmark.json")))
        else {
            continue;
        };
        let Some(name) = b
            .full_id
            .strip_prefix("checkpoint: ")
            .and_then(|r| r.split(' ').next())
        else {
            continue;
        };
        let change = json::<Estimates>(&d.join("change/estimates.json")).map(|c| Change {
            mean: c.mean.point_estimate,
            significant: c.mean.confidence_interval.lower_bound > 0.0
                || c.mean.confidence_interval.upper_bound < 0.0,
        });
        out.insert(
            name.to_owned(),
            Checkpoint {
                pr: typical(&d.join("new/estimates.json")),
                main: typical(&d.join("main/estimates.json")),
                change,
            },
        );
    }
    out
}

/// The `checkpoint <name>  peak heap: <n> bytes` lines of a bench log.
pub fn heap(log: &str) -> BTreeMap<String, u64> {
    log.lines()
        .filter_map(|line| {
            let mut words = line.strip_prefix("checkpoint ")?.split_whitespace();
            let name = words.next()?;
            (words.next()? == "peak").then_some(())?;
            let bytes = words.nth(1)?.parse().ok()?;
            Some((name.to_owned(), bytes))
        })
        .collect()
}

/// A time as criterion prints one: four significant digits.
pub fn time(ns: f64) -> String {
    let (v, unit) = if ns < 1e3 {
        (ns, "ns")
    } else if ns < 1e6 {
        (ns / 1e3, "µs")
    } else if ns < 1e9 {
        (ns / 1e6, "ms")
    } else {
        (ns / 1e9, "s")
    };
    let digits = match v {
        v if v < 10.0 => 4,
        v if v < 100.0 => 3,
        v if v < 1000.0 => 2,
        _ => 1,
    };
    format!("{v:.digits$} {unit}")
}

/// A size in KB, or MB from one.
#[allow(clippy::cast_precision_loss, reason = "sizes are far below 2^52 bytes")]
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1024.0 * 1024.0 {
        format!("{:.2} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.1} KB", b / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heap_lines_are_read_and_criterion_lines_are_not() {
        let log = "checkpoint ast        peak heap: 23602 bytes (23.0 KB)\n\
                   checkpoint: ast (datadiode)\n\
                   checkpoint rast       peak heap: 80906 bytes (79.0 KB)\n";
        let h = heap(log);
        assert_eq!(h.len(), 2);
        assert_eq!(h["ast"], 23602);
        assert_eq!(h["rast"], 80906);
    }

    #[test]
    fn times_print_as_criterion_prints_them() {
        assert_eq!(time(163_510.0), "163.51 µs");
        assert_eq!(time(3_888_300.0), "3.8883 ms");
        assert_eq!(time(66_655.0), "66.655 µs");
        assert_eq!(size(23602), "23.0 KB");
        assert_eq!(size(2_818_828), "2.69 MB");
    }

    #[test]
    fn a_checkpoint_reads_both_sides_and_the_change() {
        let dir = std::env::temp_dir().join(format!("benchmark-criterion-{}", std::process::id()));
        let d = dir.join("checkpoint_ ast (datadiode)");
        let est = |slope: f64| {
            format!(
                r#"{{"mean":{{"point_estimate":1.0,"confidence_interval":{{"lower_bound":0.0,"upper_bound":2.0}}}},
                   "slope":{{"point_estimate":{slope},"confidence_interval":{{"lower_bound":0.0,"upper_bound":2.0}}}}}}"#
            )
        };
        for (side, slope) in [("new", 2.0), ("main", 1.0)] {
            fs::create_dir_all(d.join(side)).unwrap();
            fs::write(d.join(side).join("estimates.json"), est(slope)).unwrap();
            fs::write(
                d.join(side).join("benchmark.json"),
                r#"{"full_id":"checkpoint: ast (datadiode)"}"#,
            )
            .unwrap();
        }
        fs::create_dir_all(d.join("change")).unwrap();
        fs::write(
            d.join("change/estimates.json"),
            r#"{"mean":{"point_estimate":0.5,"confidence_interval":{"lower_bound":-0.1,"upper_bound":1.0}}}"#,
        )
        .unwrap();
        let read = read(&dir);
        fs::remove_dir_all(&dir).unwrap();
        let ast = &read["ast"];
        assert_eq!((ast.pr, ast.main), (Some(2.0), Some(1.0)));
        let change = ast.change.as_ref().unwrap();
        assert!((change.mean - 0.5).abs() < f64::EPSILON);
        assert!(!change.significant);
    }
}
