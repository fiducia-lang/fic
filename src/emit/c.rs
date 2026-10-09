//! `--emit=c`: the C backend's sources, written to `<project>/build/gen/`
//! (or `-o`). The image build writes them the same way before compiling.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::codegen::c::generate;
use crate::pass::const_eval::ConstEnv;
use crate::symtab::SymbolTable;
use crate::ty::context::TypingContext;

/// Write the generated C sources to `<dir>/build/gen/`, or `out_dir`, and
/// return the directory written to. Every PD with a program must bind
/// `microkit.init` and `microkit.notified`; [`generate`] reports a missing
/// one.
pub fn write(
    dir: &Path,
    table: &SymbolTable<'_>,
    env: &ConstEnv,
    types: &TypingContext<'_>,
    out_dir: Option<&PathBuf>,
) -> Result<PathBuf> {
    let gen_dir = out_dir.cloned().unwrap_or_else(|| dir.join("build/gen"));
    fs::create_dir_all(&gen_dir)
        .with_context(|| format!("failed to create {}", gen_dir.display()))?;
    let files = generate(table, env, types)?;
    for f in &files {
        let path = gen_dir.join(&f.name);
        fs::write(&path, &f.content)
            .with_context(|| format!("failed to write {}", path.display()))?;
    }
    eprintln!(
        "  \u{2713} Generated {} C file(s) in {}",
        files.len(),
        gen_dir.display()
    );
    Ok(gen_dir)
}
