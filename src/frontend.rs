//! The front end: a project parsed ([`parse`]), resolved ([`resolve`]) and
//! typed ([`front_end`]), printing the progress lines. Contracts
//! ([`contracts`]), information flow and WF2 run only for the targets that
//! need them.
//!
//! The `.fis` is the project. [`parse_sources`] finds it (the one read of
//! the directory), parses it, binds each protection domain to its `.fi`
//! (`<name>.fi` beside the `.fis`), and parses those in PD order; a `.fi`
//! no PD names is never opened. The parser decides nothing about an
//! imported file: its kind follows from its extension, which
//! [`check_imports`] rejects or accepts as the program is bound.

use std::collections::HashSet;
use std::fs::{read_dir, read_to_string};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};

use crate::ast::{Fiducia, Program, System};
use crate::error::Diagnostic;
use crate::foreign::contract::ContractTable;
use crate::foreign::{
    export, extract as extract_contracts, load as load_foreign, ForeignKind, ForeignModules,
};
use crate::microkit::EntryPoints;
use crate::parser::{format_errors, parse_program, parse_system};
use crate::rast::{self, Env, Rast};
use crate::tast::check::welltyped::{check_default_recv_free, check_recv_headed, check_tail_rec};
use crate::tast::{self, Tast, TyEnv};

/// The one `.fis` of `dir`, and the stems of the `.fi` files beside it
/// (seen in the same listing, kept for the stray warning).
fn discover(dir: &Path) -> Result<(PathBuf, Vec<String>)> {
    let entries =
        read_dir(dir).with_context(|| format!("failed to read directory {}", dir.display()))?;
    let mut fis_files = Vec::new();
    let mut stems = Vec::new();
    for entry in entries {
        let path = entry.context("failed to read directory entry")?.path();
        match path.extension().and_then(|e| e.to_str()) {
            Some("fis") => fis_files.push(path),
            Some("fi") => {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    stems.push(stem.to_owned());
                }
            }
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
    stems.sort();
    Ok((fis_files.remove(0), stems))
}

/// Parse a project: the `.fis`, then each protection domain's `.fi`, in
/// PD order, each file read once.
///
/// # Errors
///
/// In this order, the first stopping the stage: the `.fis` does not
/// parse; a protection domain has no `<name>.fi` or is declared more than
/// once (all reported together); a `.fi` does not parse or imports a file
/// fic cannot read.
pub fn parse_sources(dir: &Path) -> Result<Fiducia> {
    let (fis_path, stems) = discover(dir)?;
    let fis_text = read_to_string(&fis_path)
        .with_context(|| format!("failed to read {}", fis_path.display()))?;
    let fis_filename = fis_path.display().to_string();
    let mut system = parse_system(&fis_text)
        .map_err(|errors| anyhow!("{}", format_errors(&errors, &fis_filename)))?;
    system.filename = fis_filename;
    bind(dir, &mut system, &fis_text)?;
    for stem in stems {
        if system.protection_domains.iter().all(|pd| pd.name != stem) {
            let file = dir.join(format!("{stem}.fi"));
            eprintln!(
                "{}",
                Diagnostic::warn_at(
                    format!("{stem}.fi implements no protection domain: not parsed"),
                    0..0,
                    file.display().to_string(),
                )
            );
        }
    }
    let mut programs = Vec::with_capacity(system.protection_domains.len());
    for pd in &system.protection_domains {
        let fi_filename = pd.fi.display().to_string();
        let text =
            read_to_string(&pd.fi).with_context(|| format!("failed to read {fi_filename}"))?;
        let program = parse_program(&text)
            .map_err(|errors| anyhow!("{}", format_errors(&errors, &fi_filename)))?;
        check_imports(&program, &text)
            .map_err(|errors| anyhow!("{}", format_errors(&errors, &fi_filename)))?;
        programs.push(program);
    }
    Ok(Fiducia { system, programs })
}

/// Bind each protection domain to `<name>.fi` beside the `.fis`. A PD
/// declared again is dropped from the list, so programs and PDs stay
/// one-to-one; it and a PD whose file does not exist are reported
/// together, at their declarations.
fn bind(dir: &Path, system: &mut System, fis_text: &str) -> Result<()> {
    let mut errors = Vec::new();
    let mut seen = HashSet::new();
    let mut pds = Vec::with_capacity(system.protection_domains.len());
    for mut pd in system.protection_domains.drain(..) {
        if !seen.insert(pd.name.clone()) {
            errors.push(Diagnostic::new(
                format!("protection domain '{}' declared more than once", pd.name),
                pd.span.clone(),
                fis_text.to_owned(),
            ));
            continue;
        }
        pd.fi = dir.join(format!("{}.fi", pd.name));
        if !pd.fi.is_file() {
            errors.push(Diagnostic::new(
                format!(
                    "protection domain '{}' has no program: no {}.fi",
                    pd.name, pd.name
                ),
                pd.span.clone(),
                fis_text.to_owned(),
            ));
        }
        pds.push(pd);
    }
    system.protection_domains = pds;
    if errors.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("{}", format_errors(&errors, &system.filename)))
    }
}

/// Check a program's imports are of files fic can read, by their
/// extension ([`ForeignKind::of`]): the one place that rejects one. `text`
/// is the program's source, for the diagnostics.
///
/// # Errors
///
/// An import of a file fic cannot read, at the import.
pub fn check_imports(program: &Program, text: &str) -> Result<(), Vec<Diagnostic>> {
    let mut errors = Vec::new();
    for import in &program.imports {
        if ForeignKind::of(&import.path).is_none() {
            errors.push(Diagnostic::new(
                format!(
                    "import \"{}\": not a C or Pancake file",
                    import.path.display()
                ),
                import.span.clone(),
                text.to_owned(),
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// A project's common types and consts, its structs and consts, built
/// once: the environment holding them (`rast::build_common`) and the same
/// typed (`tast::build_common`). The headers are written from them, and the
/// system and the programs are built on them.
#[derive(Debug)]
pub struct Common {
    env: Env,
    tenv: TyEnv,
}

impl Common {
    /// Build `fiducia`'s common types and consts, printing their warnings.
    ///
    /// # Errors
    ///
    /// A struct or const that does not resolve or type.
    pub fn build(fiducia: &Fiducia) -> Result<Self> {
        let (env, mut warnings) = rast::build_common(fiducia)?;
        let (tenv, more) = tast::build_common(&env)?;
        warnings.0.extend(more.0);
        if !warnings.is_empty() {
            eprintln!("{warnings}");
        }
        Ok(Self { env, tenv })
    }
}

/// Parse a Fiducia directory and load what its programs import:
/// [`parse_sources`], the common types and consts built and their headers
/// written, then the imports read.
pub fn parse(dir: &Path) -> Result<(Fiducia, ForeignModules, Common)> {
    let fiducia = parse_sources(dir)?;
    let data = Common::build(&fiducia)?;
    let include = write_include(dir, &fiducia, &data.tenv)?;
    let foreign = load_foreign(dir, &include, &fiducia)?;

    eprintln!(
        "  \u{2713} Parsed 1 system + {} program files + {} foreign module(s)",
        fiducia.programs.len(),
        foreign.len()
    );

    Ok((fiducia, foreign, data))
}

/// Write `include/gen/` from the typed common types and consts `tenv`
/// ([`crate::foreign::export`]); return `<project>/include`.
fn write_include(dir: &Path, fiducia: &Fiducia, tenv: &TyEnv) -> Result<PathBuf> {
    let include = export(dir, fiducia, tenv)?;
    if include.join("gen").is_dir() {
        eprintln!(
            "  \u{2713} Wrote the data-layer headers to {}",
            include.join("gen").display()
        );
    }
    Ok(include)
}

/// Build the resolved AST on the common types and consts: the system,
/// then the programs, each stage's faults reported before the next.
pub fn resolve(fiducia: &Fiducia, foreign: &mut ForeignModules, common: Common) -> Result<Rast> {
    Ok(resolved(fiducia, foreign, common)?.0)
}

/// [`resolve`], returning beside the resolved AST the system typed on the
/// common types and consts, for typing the programs.
fn resolved(
    fiducia: &Fiducia,
    foreign: &mut ForeignModules,
    common: Common,
) -> Result<(Rast, TyEnv)> {
    let (env, mut warnings) = rast::build_system(fiducia, common.env)?;
    let (tenv, more) = tast::build_system(&env, common.tenv)?;
    warnings.0.extend(more.0);
    let (rast, more) = rast::build_programs(fiducia, env, foreign)?;
    warnings.0.extend(more.0);
    if !warnings.is_empty() {
        eprintln!("{warnings}");
    }
    eprintln!("  \u{2713} Resolved names");
    eprintln!("  \u{2713} Resolved mapping vaddrs");
    eprintln!("  \u{2713} Built the resolved AST");
    Ok((rast, tenv))
}

/// Run the passes in order on the common types and consts: [`resolve`],
/// typing (every program on the typed system), then the process bodies'
/// shape checks.
pub fn front_end(fiducia: &Fiducia, foreign: &mut ForeignModules, common: Common) -> Result<Tast> {
    let (rast, tenv) = resolved(fiducia, foreign, common)?;
    let (tast, warnings) = tast::build_programs(rast, tenv)?;
    if !warnings.is_empty() {
        eprintln!("{warnings}");
    }
    eprintln!("  \u{2713} Built the typed AST");

    check_tail_rec(&tast)?;
    check_default_recv_free(&tast)?;
    check_recv_headed(&tast)?;
    eprintln!("  \u{2713} Checked process bodies (tail references, default heads, receive-headed handlers)");

    // Every PD is a Microkit PD: its program binds both kernel entry
    // points, whatever else it does.
    for (pd, body) in tast.bodies.iter_enumerated() {
        EntryPoints::resolve(&tast.tenv.pds[pd].name, &body.entries)?;
    }
    eprintln!("  \u{2713} Bound the kernel entry points of every protection domain");

    Ok(tast)
}

/// Every called foreign function's contract, lifted from its notation,
/// with the call sites checked against them.
pub fn contracts(tast: &Tast, foreign: &ForeignModules) -> Result<ContractTable> {
    let contracts = extract_contracts(tast, foreign)?;
    for (lang, n) in contracts.function_counts() {
        eprintln!("  \u{2713} Read {n} {lang} contract(s)");
    }
    Ok(contracts)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A project directory holding `files`, in a temp dir of its own.
    fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fic-frontend-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, text) in files {
            fs::write(dir.join(file), text).unwrap();
        }
        dir
    }

    const FIS: &str = "ProtectionDomain a(1);\nProtectionDomain b(2);\n";

    #[test]
    fn programs_are_bound_in_pd_order_whatever_the_files_order() {
        let dir = project(
            "order",
            &[("sys.fis", FIS), ("b.fi", "x: int;"), ("a.fi", "")],
        );
        let fiducia = parse_sources(&dir).expect("parses");
        let pds = &fiducia.system.protection_domains;
        assert_eq!(fiducia.programs.len(), 2);
        assert_eq!(pds[0].fi, dir.join("a.fi"));
        assert_eq!(pds[1].fi, dir.join("b.fi"));
        assert!(fiducia.programs[0].vars.is_empty());
        assert_eq!(fiducia.programs[1].vars.len(), 1);
    }

    #[test]
    fn a_pd_without_a_fi_and_a_duplicate_pd_are_reported_together() {
        let dir = project(
            "missing",
            &[
                (
                    "sys.fis",
                    "ProtectionDomain a(1);\nProtectionDomain b(2);\nProtectionDomain a(3);\n",
                ),
                ("a.fi", ""),
            ],
        );
        let err = parse_sources(&dir)
            .expect_err("b has no file, a twice")
            .to_string();
        assert!(
            err.contains("protection domain 'b' has no program: no b.fi"),
            "{err}"
        );
        assert!(
            err.contains("protection domain 'a' declared more than once"),
            "{err}"
        );
        // Both point into the .fis: the missing one at `b`, the duplicate
        // at the second `a`.
        assert!(err.contains("sys.fis:2:"), "{err}");
        assert!(err.contains("sys.fis:3:"), "{err}");
    }

    #[test]
    fn a_stray_fi_is_neither_parsed_nor_fatal() {
        let dir = project(
            "stray",
            &[
                ("sys.fis", FIS),
                ("a.fi", ""),
                ("b.fi", ""),
                ("scratch.fi", "this is not a program {{{"),
            ],
        );
        let fiducia = parse_sources(&dir).expect("the stray is not parsed");
        assert_eq!(fiducia.programs.len(), 2);
    }

    #[test]
    fn an_import_of_a_file_fic_cannot_read_is_rejected_at_the_import() {
        let dir = project(
            "rs",
            &[
                ("sys.fis", "ProtectionDomain a(1);\n"),
                ("a.fi", "import \"driver.rs\" as driver;\n"),
            ],
        );
        let err = parse_sources(&dir)
            .expect_err("no reader for .rs")
            .to_string();
        assert!(
            err.contains("import \"driver.rs\": not a C or Pancake file"),
            "{err}"
        );
        assert!(err.contains("a.fi:1:"), "{err}");
    }

    #[test]
    fn imports_of_every_readable_kind_are_bound() {
        let dir = project(
            "kinds",
            &[
                ("sys.fis", "ProtectionDomain a(1);\n"),
                (
                    "a.fi",
                    "import \"x.h\" as h;\nimport \"y.c\" as c;\nimport \"z.pnk\" as p;\n",
                ),
            ],
        );
        let fiducia = parse_sources(&dir).expect("parses");
        let kinds: Vec<_> = fiducia.programs[0]
            .imports
            .iter()
            .map(|i| ForeignKind::of(&i.path))
            .collect();
        assert_eq!(
            kinds,
            [
                Some(ForeignKind::CHeader),
                Some(ForeignKind::CSource),
                Some(ForeignKind::Pancake)
            ]
        );
    }
}
