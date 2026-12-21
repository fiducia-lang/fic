//! Fiducia Compiler CLI

use std::fs::write;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::exit;

use anyhow::{anyhow, bail, Context, Result};
use clap::{CommandFactory, Parser as ClapParser};
use fic::typ::scope::Value;
use fic::typ::{rtyp, typ};
use fic::{rtyast_new, rtyccfg, tyast};
use serde::Serialize;

use fic::emit::c::write as write_c;
use fic::emit::dot::write_dot;
use fic::emit::xta as emit_xta;
use fic::error::Diagnostics;
use fic::frontend::{contracts, front_end, parse, parse_sources, resolve};
use fic::microkit::{to_sdf, Image};
use fic::middle::middle;
use fic::tast::infoflow::infoflow;
use fic::tast::TyEnv;
use fic::wfcheck::check_wf2;
use fic::xta_backend::model::transpile;

#[derive(ClapParser)]
#[command(name = "fic")]
#[command(version)]
#[command(about = "Fiducia language compiler for seL4 Microkit systems", long_about = None)]
struct Cli {
    /// Fiducia directory containing one .fis and .fi files
    input: Option<PathBuf>,

    /// Output file path (overrides the default for each emit mode)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// A directory to search for the headers that imported C files include,
    /// after the project's own (repeatable)
    #[arg(short = 'I', long = "include", value_name = "DIR")]
    include: Vec<PathBuf>,

    /// Emit an intermediate representation instead of the default
    /// Microkit bootable image
    #[arg(
        long,
        value_name = "FORMAT",
        help = "FORMAT: rawast | ast | rast | tast | ccfg | c | dot | xta (see --help for details)",
        long_help = "FORMAT:\n\n  \
            rawast  parsed AST as JSON (before name resolution)\n  \
            ast     parsed AST as JSON, after the front end's checks\n  \
            rast    resolved AST as JSON: every name an id, vaddrs allocated\n  \
            tast    typed AST as JSON: every declaration typed, consts folded\n  \
            ccfg    the graphs as JSON: per program one graph per entry point,\n            \
                    its guards and labels the typed AST's nodes\n  \
            c       generated C state machines, one per protection domain\n            \
                    (default: <project>/build/gen/; -o overrides the directory)\n  \
            dot     Graphviz DOT topology graph (default: <project>.dot)\n            \
                    render with: dot -Tpng <project>.dot -o <project>.png\n  \
            xta     UPPAAL model, textual     (default: <project>.xta;\n            \
                    write your own .q query file against the emitted automata;\n            \
                    --pretty prints it as the GUI's pretty-printed XML, <project>.xml)\n\n\
            Without --emit, fic compiles to a Microkit bootable image\n\
            (default: <project>.img; requires --board and --build-profile)."
    )]
    emit: Option<String>,

    /// With --emit=xta: lay the model out and write it as the XML the UPPAAL
    /// GUI opens, instead of the textual form verifyta reads
    #[arg(long, requires = "emit")]
    pretty: bool,

    /// Run the front-end only (parse, resolve, layout, information flow, WF2)
    /// without producing any artifact
    #[arg(long, conflicts_with = "emit")]
    check: bool,

    /// Microkit board identifier (required for image generation)
    #[arg(long)]
    board: Option<String>,

    /// Microkit build profile: debug | release (required for image generation)
    #[arg(long)]
    build_profile: Option<String>,

    /// Skip the WF2 acyclic channel dependency check.
    ///
    /// WF2 is a structural over-approximation: it warns about any cyclic
    /// channel dependency graph, including programs that are deadlock-free
    /// under a fair scheduler (e.g. asymmetric dining philosophers, Hoare CSP
    /// §2.5.4). `--check` and the image build run it; the build goes on after
    /// the warning. Use this flag to silence it when deadlock-freedom is
    /// established by an external authority — typically `verifyta` on the
    /// emitted UPPAAL model.
    #[arg(long)]
    allow_wf2_cycles: bool,
}

fn output_path(input: &Path, ext: &str, override_path: Option<&PathBuf>) -> PathBuf {
    if let Some(path) = override_path {
        path.clone()
    } else {
        input
            .join(
                input
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("output"),
            )
            .with_extension(ext)
    }
}

fn emit_ast_json<T: Serialize>(ast: &T, output: Option<&PathBuf>) -> Result<()> {
    let json = serde_json::to_string_pretty(ast).context("Failed to serialize AST")?;
    match output {
        Some(path) => {
            write(path, &json)
                .with_context(|| format!("Failed to write output file: {}", path.display()))?;
            println!("AST written to {}", path.display());
        }
        None => println!("{json}"),
    }
    Ok(())
}

/// Run WF2, warning on a cycle, unless the caller passed
/// `--allow-wf2-cycles`.
fn maybe_check_wf2(tenv: &TyEnv, skip: bool) {
    if !skip {
        Diagnostics::warn(check_wf2(tenv));
        eprintln!("  \u{2713} Checked channel dependency acyclicity (WF2)");
    }
}

/// Type-check information flow, printing the standard message.
fn run_infoflow(tenv: &TyEnv) -> Result<()> {
    infoflow(tenv)?;
    eprintln!("  \u{2713} Type-checked information flow");
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn main() -> Result<()> {
    let cli = Cli::parse();

    let Some(input) = &cli.input else {
        Cli::command().print_help()?;
        exit(0);
    };

    if !input.is_dir() {
        bail!(
            "Input must be a Fiducia directory, got: {}",
            input.display()
        );
    }

    // --check: front-end only, no artifact.
    if cli.check {
        let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
        let front = front_end(&rawast, &mut foreign, env, tenv)?;
        middle(&front)?;
        contracts(&front, &foreign)?;
        run_infoflow(&front.tenv)?;
        maybe_check_wf2(&front.tenv, cli.allow_wf2_cycles);
        return Ok(());
    }

    if cli.pretty && cli.emit.as_deref() != Some("xta") {
        bail!("--pretty applies to --emit=xta only");
    }

    match cli.emit.as_deref() {
        Some("rawast") => {
            // Inspection path — WF2 is intentionally skipped (no deployment target).
            // Pre-resolve: dumps exactly what was parsed, no validation at all.
            let rawast = parse_sources(input)?;
            emit_ast_json(&rawast, cli.output.as_ref())?;
        }
        Some("ast") => {
            // Inspection path — WF2 and the graph checks are intentionally skipped (no deployment target).
            // The front end still runs (so out-of-space/overlap/misaligned
            // vaddrs are caught here too), but writes nothing back onto the
            // AST: the dumped JSON shows exactly the vaddrs the user wrote.
            let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
            let _front = front_end(&rawast, &mut foreign, env, tenv)?;
            emit_ast_json(&rawast, cli.output.as_ref())?;
        }
        Some("rast") => {
            // Inspection path — WF2 is intentionally skipped (no deployment target).
            let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
            let (resolved, _) = resolve(&rawast, &mut foreign, env, tenv)?;
            emit_ast_json(&resolved, cli.output.as_ref())?;
        }
        Some("tast") => {
            // Inspection path — WF2 and the graph checks are intentionally skipped (no deployment target).
            let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
            let front = front_end(&rawast, &mut foreign, env, tenv)?;
            emit_ast_json(&front, cli.output.as_ref())?;
        }
        Some("ccfg") => {
            let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
            let front = front_end(&rawast, &mut foreign, env, tenv)?;
            let ccfg = middle(&front)?;
            emit_ast_json(&ccfg, cli.output.as_ref())?;
        }
        Some("c") => {
            let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
            let front = front_end(&rawast, &mut foreign, env, tenv)?;
            run_infoflow(&front.tenv)?;
            let ccfg = middle(&front)?;
            write_c(input, &front, &ccfg, &foreign, cli.output.as_ref())?;
        }
        Some("dot") => {
            // Inspection path — WF2 and the graph checks are intentionally skipped (no deployment target).
            let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
            let front = front_end(&rawast, &mut foreign, env, tenv)?;
            run_infoflow(&front.tenv)?;
            let out = output_path(input, "dot", cli.output.as_ref());
            write_dot(&front.tenv, out.to_str().context("invalid output path")?)?;
            eprintln!("  \u{2713} DOT graph written to {}", out.display());
        }
        Some("xta") => {
            let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
            let front = front_end(&rawast, &mut foreign, env, tenv)?;
            let contracts = contracts(&front, &foreign)?;
            run_infoflow(&front.tenv)?;
            let ccfg = middle(&front)?;
            let nta = transpile(&front, &ccfg, &contracts);
            let ext = if cli.pretty { "xml" } else { "xta" };
            let out = output_path(input, ext, cli.output.as_ref());
            emit_xta::write(&nta, &out, cli.pretty)?;
            eprintln!("  \u{2713} UPPAAL model written to {}", out.display());
        }
        // TEMPORARY
        Some("rty_test") => {
            let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
            let tyast: tyast::RawAst = rawast.into();
            let system = rtyast_new::system::build(tyast, input.clone());
            let ccfg = rtyccfg::build::build(&system);
            let dd_pd = system.scope.borrow_mut().get_var("dd".to_string());
            if let Some(Value::ProtectionDomain(p)) = dd_pd {
                let test_import = p.scope.borrow_mut().get_var("test".to_string());
                if let Some(Value::Import(i)) = test_import {
                    let mut import_scope = i.scope.borrow_mut();
                    let test_struct = import_scope.get_type(typ::Typ::NamedType("test".into()));
                    let test_function = import_scope.get_var_type("testa".to_string());
                    if let Some(s) = test_struct.clone() {
                        let s_borrowed = s.borrow_mut();
                        match s_borrowed.deref().clone() {
                            rtyp::Typ::Struct(st) => {
                                for sf in st.fields.iter() {
                                    println!("{}, {:?}", sf.name, sf.ty);
                                }
                            }
                            _ => println!("WRONG TYPE!!"),
                        }
                    } else {
                        println!("No Type");
                    }
                    if let Some(f) = test_function {
                        let f_borrowed = f.borrow_mut();
                        match f_borrowed.deref().clone() {
                            rtyp::Typ::Function(ft) => {
                                for fa in ft.args.iter() {
                                    println!("{:?}", fa);
                                    assert_eq!(fa.clone(), test_struct.clone().unwrap());
                                }
                            }
                            _ => println!("WRONG TYPE!!"),
                        }
                    } else {
                        println!("No function!");
                    }
                } else {
                    println!("No import!!");
                }
            } else {
                println!("No dd!!");
            }
            println!("{}", ccfg.programs.len());
        }
        // Default: compile to a Microkit bootable image.
        None => {
            let board = cli.board.ok_or_else(|| {
                anyhow!(
                    "image generation requires --board <BOARD> \
                     (use --check to validate without building)"
                )
            })?;
            let build_profile = cli.build_profile.ok_or_else(|| {
                anyhow!(
                    "image generation requires --build-profile <PROFILE> \
                     (use --check to validate without building)"
                )
            })?;

            let out = output_path(input, "img", cli.output.as_ref());
            let image = Image::configure(input, board, build_profile, out, cli.include.clone())?;
            let (rawast, mut foreign, env, tenv) = parse(input, &cli.include)?;
            let front = front_end(&rawast, &mut foreign, env, tenv)?;
            run_infoflow(&front.tenv)?;
            maybe_check_wf2(&front.tenv, cli.allow_wf2_cycles);

            let mut system = to_sdf(&image.config, &front.tenv)?;
            let ccfg = middle(&front)?;
            image.build(input, &front, &ccfg, &foreign, &mut system)?;
        }
        Some(other) => {
            bail!("Unknown emit type '{other}' (expected: rawast, ast, rast, tast, ccfg, c, dot, xta)")
        }
    }

    Ok(())
}
