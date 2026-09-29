//! Preprocess a project's Pancake imports for `pancake2viper`.
//!
//! `fic` reads a `.pnk` file's exported signatures and contracts straight
//! off the source — no preprocessing, no toolchain (see `fic::foreign::pnk`).
//! `pancake2viper` is pickier: it wants the file `cake` will actually
//! compile, `#include`/`#define` expanded, in one PD's declaration order.
//! `fire verify` is the one place that needs that expanded form, so it does
//! the preprocessing itself — this is the established Pancake practice
//! (sDDF builds run `cat … | cpp -P`).
//!
//! Discovering which `.fi` files import which `.pnk` files is a light text
//! scan, not a `fic` parse: `fire` never links against the compiler, only
//! shells out to it (see `fic.rs`), and this is the one place that needs to
//! know an import's *path*, not its meaning.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

/// Suffix of the preprocessed per-PD Pancake program `fire` writes to the
/// generated-sources directory: `<pd>_pancake.pnk`. This is what
/// `pancake2viper` is run on.
pub const PREPROCESSED_SUFFIX: &str = "_pancake.pnk";

/// Preprocess every PD's `.pnk` imports and write `<pd>_pancake.pnk` into
/// `gen_dir` (created if missing). Returns the written paths, in PD name
/// order. A project with no `.pnk` imports writes nothing and returns an
/// empty list — no toolchain is touched.
///
/// # Errors
///
/// A `.pnk` import that does not exist, or the C preprocessor failing.
pub fn write_pancake_programs(src_dir: &Path, gen_dir: &Path) -> Result<Vec<PathBuf>> {
    let by_pd = discover_pnk_imports(src_dir)?;
    if by_pd.is_empty() {
        return Ok(Vec::new());
    }
    fs::create_dir_all(gen_dir)
        .with_context(|| format!("failed to create {}", gen_dir.display()))?;

    let mut out = Vec::new();
    for (pd, imports) in by_pd {
        let mut text = String::new();
        for rel in &imports {
            let file = src_dir.join(rel);
            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read Pancake import {}", file.display()))?;
            text.push_str(&source);
            if !text.ends_with('\n') {
                text.push('\n');
            }
        }
        let concat = gen_dir.join(format!("{pd}.cat.pnk"));
        fs::write(&concat, &text)
            .with_context(|| format!("failed to write {}", concat.display()))?;

        let preprocessed = gen_dir.join(format!("{pd}{PREPROCESSED_SUFFIX}"));
        preprocess(&concat, &[src_dir, gen_dir], &preprocessed)?;
        out.push(preprocessed);
    }
    out.sort();
    Ok(out)
}

/// Every `.fi` file's `import "*.pnk" as alias;` paths, in source order, PD
/// name from the file stem (fic's own convention).
fn discover_pnk_imports(src_dir: &Path) -> Result<Vec<(String, Vec<String>)>> {
    let mut out = Vec::new();
    let entries =
        fs::read_dir(src_dir).with_context(|| format!("failed to read {}", src_dir.display()))?;
    let mut fi_files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "fi"))
        .collect();
    fi_files.sort();

    for fi in fi_files {
        let pd = fi
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_string();
        let content =
            fs::read_to_string(&fi).with_context(|| format!("failed to read {}", fi.display()))?;
        let imports = pnk_import_paths(&content);
        if !imports.is_empty() {
            out.push((pd, imports));
        }
    }
    Ok(out)
}

/// The `.pnk` paths named by `import "X.pnk" as alias;` lines, in order.
fn pnk_import_paths(fi_source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in fi_source.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("import") else {
            continue;
        };
        let Some(open) = rest.find('"') else { continue };
        let rest = &rest[open + 1..];
        let Some(close) = rest.find('"') else {
            continue;
        };
        let path = &rest[..close];
        if Path::new(path).extension().is_some_and(|e| e == "pnk") {
            out.push(path.to_string());
        }
    }
    out
}

/// Run the C preprocessor over `input`, writing the result to `output`.
/// Uses `$GCC` when set (the same cross-compiler build/run already needs),
/// otherwise the host `cc`. `-nostdinc` keeps system headers out;
/// `include_dirs` resolve `#include "…"` (the project directory, so a
/// `.pnk` can sit beside a header it also names, and the generated-sources
/// directory, for `<project>_types.pnk`).
fn preprocess(input: &Path, include_dirs: &[&Path], output: &Path) -> Result<()> {
    let (cpp, label) = match std::env::var("GCC") {
        Ok(gcc) => (PathBuf::from(gcc), "$GCC".to_string()),
        Err(_) => (PathBuf::from("cc"), "cc".to_string()),
    };
    let mut cmd = Command::new(&cpp);
    cmd.args(["-E", "-P", "-x", "c", "-nostdinc"]);
    for dir in include_dirs {
        cmd.arg(format!("-I{}", dir.display()));
    }
    cmd.arg(input);
    let result = cmd.output().with_context(|| {
        format!(
            "failed to run the C preprocessor ({label} = {})",
            cpp.display()
        )
    })?;
    if !result.status.success() {
        anyhow::bail!(
            "the C preprocessor failed on {}: {}",
            input.display(),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    fs::write(output, &result.stdout)
        .with_context(|| format!("failed to write {}", output.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_pnk_imports_and_ignores_others() {
        let src = "import \"pingpong.pnk\" as io;\n\
                   import \"c/util.h\" as util;\n\
                   // import \"nope.pnk\" as skip;\n\
                   import \"driver.rs\" as drv;\n";
        assert_eq!(pnk_import_paths(src), vec!["pingpong.pnk".to_string()]);
    }

    #[test]
    fn preprocessing_expands_includes_and_defines() {
        let dir = std::env::temp_dir().join(format!("fire-pancake-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("types.pnk"), "#define ROUNDS 5\n").unwrap();
        std::fs::write(
            dir.join("a.pnk"),
            "#include \"types.pnk\"\nexport fun 1 f() { return ROUNDS; }\n",
        )
        .unwrap();
        let out = dir.join("out.pnk");
        preprocess(&dir.join("a.pnk"), &[&dir], &out).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.contains("return 5;"), "{text}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
