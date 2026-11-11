//! `fire build demo/<DEMO>`, timed: three runs from an empty build
//! directory with the release binaries in `target/release`, the median wall
//! time and the image's size. A build that fails is reported as `null`, and
//! its log's tail printed; the job goes on.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::DEMO;

#[derive(Serialize, Deserialize)]
pub struct Image {
    pub build_s: f64,
    pub img_bytes: u64,
}

pub fn measure(out: &Path) -> Result<()> {
    let image = build().inspect_err(|e| println!("::warning::fire build demo/{DEMO} failed: {e}"));
    fs::write(out, serde_json::to_string(&image.ok())?)?;
    Ok(())
}

fn build() -> Result<Image> {
    let dir = Path::new("demo").join(DEMO);
    let mut times = Vec::new();
    for _ in 0..3 {
        let _ = fs::remove_dir_all(dir.join("build"));
        let start = Instant::now();
        let run = Command::new("target/release/fire")
            .arg("build")
            .arg(&dir)
            .output()?;
        if !run.status.success() {
            let log = String::from_utf8_lossy(&run.stdout) + String::from_utf8_lossy(&run.stderr);
            let tail: Vec<_> = log.lines().rev().take(15).collect();
            for line in tail.iter().rev() {
                println!("{line}");
            }
            anyhow::bail!("{}", run.status);
        }
        times.push(start.elapsed().as_secs_f64());
    }
    times.sort_by(f64::total_cmp);
    Ok(Image {
        build_s: times[1],
        img_bytes: fs::metadata(dir.join("build").join(format!("{DEMO}.img")))?.len(),
    })
}

/// A side's image report.
pub enum Report {
    Missing,
    Failed,
    Built(Image),
}

pub fn read(path: &str) -> Report {
    let Some(text) = fs::read_to_string(path).ok() else {
        return Report::Missing;
    };
    match serde_json::from_str::<Option<Image>>(&text) {
        Ok(Some(i)) => Report::Built(i),
        Ok(None) => Report::Failed,
        Err(_) => Report::Missing,
    }
}
