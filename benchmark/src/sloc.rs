//! SLOC: the Rust code lines under some paths, by scc (in the dev shell),
//! leaving out comments, blanks and test code. Every file keeps its
//! `#[cfg(test)]` modules at its end, so a file counts up to the first: scc
//! reads copies cut there.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

use anyhow::{Context, Result};
use serde::Deserialize;

/// METRICS.md's buckets: the code each IR's checkpoint runs.
pub const BUCKETS: [(&str, &[&str]); 5] = [
    ("ast", &["src/ast", "src/parser"]),
    ("rast", &["src/rast"]),
    ("tast", &["src/tast", "src/ty"]),
    ("ccfg", &["src/ccfg", "src/wfcheck", "src/middle.rs"]),
    ("gen_img", &["src/c_backend", "src/microkit"]),
];

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Language {
    name: String,
    code: usize,
}

pub fn count(paths: &[&str]) -> Result<usize> {
    let dir = std::env::temp_dir().join(format!(
        "benchmark-sloc-{}-{}",
        process::id(),
        paths.join("+").replace('/', "_")
    ));
    fs::create_dir_all(&dir)?;
    let mut files = Vec::new();
    for p in paths {
        collect(Path::new(p), &mut files)?;
    }
    for (i, f) in files.iter().enumerate() {
        fs::write(
            dir.join(format!("{i}.rs")),
            untested(&fs::read_to_string(f)?),
        )?;
    }
    let out = Command::new("scc")
        .args(["--format", "json"])
        .arg(&dir)
        .output();
    fs::remove_dir_all(&dir)?;
    let out = out.context("running scc (it is in the dev shell)")?;
    let langs: Vec<Language> = serde_json::from_slice(&out.stdout).context("reading scc's JSON")?;
    Ok(langs
        .iter()
        .find(|l| l.name == "Rust")
        .map_or(0, |l| l.code))
}

fn collect(path: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            collect(&entry?.path(), files)?;
        }
    } else if path.extension().is_some_and(|e| e == "rs") {
        files.push(path.to_owned());
    }
    Ok(())
}

/// `text` up to the line holding its first `#[cfg(test)]`.
fn untested(text: &str) -> &str {
    let end = text
        .find("#[cfg(test)]")
        .map_or(text.len(), |i| text[..i].rfind('\n').map_or(0, |n| n + 1));
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_cut_at_its_tests() {
        let text = "fn f() {}\n// why\n#[cfg(test)]\nmod tests {}\n";
        assert_eq!(untested(text), "fn f() {}\n// why\n");
    }
}
