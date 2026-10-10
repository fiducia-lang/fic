//! The front end: a project directory parsed ([`parse`]) and taken through
//! the declaration-level passes ([`front_end`]), printing the standard
//! progress lines. Contracts ([`contracts`]), information-flow typing and
//! WF2 are separate steps, run only by the targets that need them.

use std::fs::{read_dir, read_to_string};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};

use crate::ast::{Fiducia, PdProgram};
use crate::foreign::contract::ContractTable;
use crate::foreign::{export, extract as extract_contracts, load as load_foreign, ForeignModules};
use crate::parser::{format_errors, parse_program, parse_system};
use crate::pass::const_eval::{eval as eval_consts, ConstEnv};
use crate::pass::layout::{layout, VaddrLayout};
use crate::pass::resolve::resolve;
use crate::pass::symtab::build as build_symtab;
use crate::pass::tyctx::build as build_tyctx;
use crate::pass::welltyped::{check_default_recv_free, check_recv_headed, check_tail_rec};
use crate::rast::{build as build_rast, Rast};
use crate::symtab::SymbolTable;
use crate::ty::context::TypingContext;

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
/// declaration-level passes. Borrows the [`Fiducia`] it was built from, so
/// it is computed in the same scope right after [`parse`]:
///
/// ```ignore
/// let (fiducia, foreign) = fic::frontend::parse(input)?;
/// let front = fic::frontend::front_end(&fiducia, &foreign)?;
/// ```
pub struct Front<'s> {
    /// What every name denotes — built once, read by every later pass.
    pub table: SymbolTable<'s>,
    /// Folded constants and struct sizes.
    pub consts: ConstEnv,
    /// Every declared type, lowered: Σ, Γ, event signatures, Φ.
    pub types: TypingContext<'s>,
    /// Resolved mapping vaddrs plus the declaration-order PD/channel listing.
    pub layout: VaddrLayout<'s>,
    /// The resolved AST: every name an id. Built from the results above;
    /// no backend reads it yet.
    pub rast: Rast,
}

/// Run the passes in order: declare (symbol table), define (resolve), check
/// process bodies, evaluate constants, build the typing context, lay out
/// vaddrs, build the resolved AST.
pub fn front_end<'s>(fiducia: &'s Fiducia, foreign: &'s ForeignModules) -> Result<Front<'s>> {
    let table = build_symtab(fiducia, foreign)?;
    eprintln!("  \u{2713} Built symbol table");

    resolve(&table)?;
    eprintln!("  \u{2713} Resolved names");

    check_tail_rec(&table)?;
    check_default_recv_free(&table)?;
    check_recv_headed(&table)?;
    eprintln!("  \u{2713} Checked process bodies (tail references, default heads, receive-headed handlers)");

    let consts = eval_consts(&table)?;
    if !fiducia.system.structs.is_empty() || !fiducia.system.consts.is_empty() {
        eprintln!(
            "  \u{2713} Evaluated constants ({} structs, {} consts)",
            consts.struct_sizes.len(),
            consts.const_values.len()
        );
    }

    let types = build_tyctx(&table, &consts)?;
    eprintln!("  \u{2713} Built typing context (\u{393}, \u{3a3}, \u{3a6})");

    let layout = layout(&table)?;
    eprintln!("  \u{2713} Resolved mapping vaddrs");

    let (rast, warnings) = build_rast(fiducia, foreign, &layout)?;
    if !warnings.is_empty() {
        eprintln!("{warnings}");
    }
    eprintln!("  \u{2713} Built the resolved AST");

    Ok(Front {
        table,
        consts,
        types,
        layout,
        rast,
    })
}

/// Every imported function's contract, lifted from its notation, with the
/// call sites checked against them.
pub fn contracts(table: &SymbolTable<'_>) -> Result<ContractTable> {
    let contracts = extract_contracts(table)?;
    for (lang, n) in contracts.function_counts() {
        eprintln!("  \u{2713} Read {n} {lang} contract(s)");
    }
    Ok(contracts)
}
