//! The front end: a project parsed ([`parse`]), resolved ([`resolve`]) and
//! typed ([`front_end`]), printing the progress lines. Contracts
//! ([`contracts`]), information flow and WF2 run only for the targets that
//! need them.

use std::fs::{read_dir, read_to_string};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;

use crate::ast::{Fiducia, PdProgram};
use crate::foreign::contract::ContractTable;
use crate::foreign::{export, extract as extract_contracts, load as load_foreign, ForeignModules};
use crate::parser::{format_errors, parse_program, parse_system};
use crate::rast::{build as build_rast, Decls, Rast};
use crate::tast::check::welltyped::{check_default_recv_free, check_recv_headed, check_tail_rec};
use crate::tast::{build as build_tast, Tast, Tcx};

/// Discover the single `.fis` and all `.fi` files in a Fiducia directory.
fn discover_files(dir: &Path) -> Result<(PathBuf, Vec<PathBuf>)> {
    let entries =
        read_dir(dir).with_context(|| format!("failed to read directory {}", dir.display()))?;

    let mut fis_files = Vec::new();
    let mut fi_files = Vec::new();

    for entry in entries {
        let entry = entry.context("failed to read directory entry")?;
        let path = entry.path();
        match path.extension().and_then(|e| e.to_str()) {
            Some("fis") => fis_files.push(path),
            Some("fi") => fi_files.push(path),
            _ => {}
        }
    }

    if fis_files.is_empty() {
        bail!("no .fis file found in Fiducia directory");
    }
    if fis_files.len() > 1 {
        let names: Vec<_> = fis_files.iter().map(|p| p.display().to_string()).collect();
        bail!("multiple .fis files found: {}", names.join(", "));
    }

    fi_files.sort();
    Ok((fis_files.remove(0), fi_files))
}

/// Parse a Fiducia directory: discover files → parse .fis → parse .fi files.
pub fn parse(dir: &Path) -> Result<(Fiducia, ForeignModules)> {
    let (fis_path, fi_files) = discover_files(dir)?;

    let fis_content = read_to_string(&fis_path)
        .with_context(|| format!("failed to read {}", fis_path.display()))?;
    let fis_filename = fis_path.display().to_string();
    let mut system = parse_system(&fis_content)
        .map_err(|errors| anyhow!("{}", format_errors(&errors, &fis_filename)))?;
    system.filename = fis_filename;

    let mut programs = Vec::new();

    for fi_path in &fi_files {
        let content = read_to_string(fi_path)
            .with_context(|| format!("failed to read {}", fi_path.display()))?;

        let pd_name = fi_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        let fi_filename = fi_path.display().to_string();

        let mut program = parse_program(&content)
            .map_err(|errors| anyhow!("{}", format_errors(&errors, &fi_filename)))?;

        program.filename = fi_filename;
        programs.push(PdProgram { pd_name, program });
    }

    let mut fiducia = Fiducia { system, programs };
    let include = write_include(dir, &fiducia)?;
    let foreign = load_foreign(dir, &include, &mut fiducia.programs)?;

    eprintln!(
        "  \u{2713} Parsed 1 system + {} program files + {} foreign module(s)",
        fi_files.len(),
        foreign.len()
    );

    Ok((fiducia, foreign))
}

/// Write `include/gen/` ([`crate::foreign::export`]); return `<project>/include`.
fn write_include(dir: &Path, fiducia: &Fiducia) -> Result<PathBuf> {
    let include = export(dir, fiducia)?;
    if include.join("gen").is_dir() {
        eprintln!(
            "  \u{2713} Wrote the data-layer headers to {}",
            include.join("gen").display()
        );
    }
    Ok(include)
}

/// Everything the front end knows about a project once it has passed the
/// declaration-level passes, computed right after [`parse`]:
///
/// ```ignore
/// let (fiducia, foreign) = fic::frontend::parse(input)?;
/// let front = fic::frontend::front_end(&fiducia, foreign)?;
/// ```
#[derive(Serialize)]
pub struct Front {
    /// The declarations and their types (`--emit=tast`, with `tast`).
    #[serde(flatten)]
    pub tcx: Tcx,
    /// The typed programs.
    #[serde(flatten)]
    pub tast: Tast,
}

/// The resolved AST (`--emit=rast`): the declarations, and the bodies.
#[derive(Serialize)]
pub struct Resolved {
    /// The declarations.
    pub decls: Decls,
    /// The bodies.
    pub rast: Rast,
}

/// Build the resolved AST: declare, resolve, lay out vaddrs, check the
/// system rules.
pub fn resolve(fiducia: &Fiducia, foreign: ForeignModules) -> Result<Resolved> {
    let (decls, rast, warnings) = build_rast(fiducia, foreign)?;
    if !warnings.is_empty() {
        eprintln!("{warnings}");
    }
    eprintln!("  \u{2713} Resolved names");
    eprintln!("  \u{2713} Resolved mapping vaddrs");
    eprintln!("  \u{2713} Built the resolved AST");
    Ok(Resolved { decls, rast })
}

/// Run the passes in order: [`resolve`], the `tcx` (constants folded,
/// structs laid out, payloads typed), each program's declarations and
/// bodies typed, then the process bodies' shape checks.
pub fn front_end(fiducia: &Fiducia, foreign: ForeignModules) -> Result<Front> {
    let Resolved { decls, rast } = resolve(fiducia, foreign)?;
    let (tcx, warnings) = Tcx::build(decls)?;
    if !warnings.is_empty() {
        eprintln!("{warnings}");
    }
    let (tast, warnings) = build_tast(&tcx, rast)?;
    if !warnings.is_empty() {
        eprintln!("{warnings}");
    }
    eprintln!("  \u{2713} Built the typed AST");

    check_tail_rec(&tast)?;
    check_default_recv_free(&tcx.decls, &tast)?;
    check_recv_headed(&tast)?;
    eprintln!("  \u{2713} Checked process bodies (tail references, default heads, receive-headed handlers)");

    Ok(Front { tcx, tast })
}

/// Every imported function's contract, lifted from its notation, with the
/// call sites checked against them.
pub fn contracts(front: &Front) -> Result<ContractTable> {
    let contracts = extract_contracts(&front.tcx.decls, &front.tast)?;
    for (lang, n) in contracts.function_counts() {
        eprintln!("  \u{2713} Read {n} {lang} contract(s)");
    }
    Ok(contracts)
}
