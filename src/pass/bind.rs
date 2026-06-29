//! `@bind` validation — resolve process annotations against the platform
//! spec (`fic.toml`).
//!
//! Structural checks (always run, no active platform needed):
//! - any `@bind` present requires a `fic.toml` next to the `.fis`
//! - `@bind(p.e)`: platform `p` must have a `[platform.p]` section and `e`
//!   must be in its `entrypoints`
//! - at most one `@bind` per platform on a single process
//! - at most one process per `(platform, entry)` within a PD
//!
//! Active-platform checks (when `--platform <p>` is selected):
//! - `p` must exist in the spec
//! - a `proc Init` is implicitly bound to `p.init` (#181 sugar), so `init`
//!   must be a declared entry point of `p`
//!
//! Processes with no `@bind` are *internal* — not kernel-callable — and are
//! always fine. Lowering the selected binding to the platform's C entry
//! point signature is deferred to the EFSM IR work (#190).

use std::collections::HashMap;

use crate::error::{Diagnostic, Diagnostics};
use crate::parser::ast::PdProgram;
use crate::platform::PlatformSpec;

/// Count the explicit `@bind` annotations across all programs.
pub fn explicit_bind_count(programs: &[PdProgram]) -> usize {
    programs
        .iter()
        .flat_map(|pd| &pd.program.processes)
        .map(|p| p.binds.len())
        .sum()
}

/// Validate `@bind` annotations. `spec` is the parsed `fic.toml` (if any);
/// `active` is the `--platform` selection (if any).
pub fn check_binds(
    programs: &[PdProgram],
    spec: Option<&PlatformSpec>,
    active: Option<&str>,
) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();

    if let (Some(platform), Some(spec)) = (active, spec) {
        if !spec.platform.contains_key(platform) {
            errors.push(Diagnostic::at(
                format!("--platform {platform}: no [platform.{platform}] section in fic.toml"),
                0..1,
                "fic.toml".to_string(),
            ));
        }
    }

    for pd in programs {
        let src = &pd.program.filename;

        // (platform, entry) -> process name, for cross-process collisions.
        let mut taken: HashMap<(&str, &str), &str> = HashMap::new();

        for proc_decl in &pd.program.processes {
            // One bind per platform on a single process.
            let mut seen_platforms: HashMap<&str, &str> = HashMap::new();

            for bind in &proc_decl.binds {
                let Some(spec) = spec else {
                    errors.push(Diagnostic::at(
                        format!(
                            "PD '{}': @bind({}.{}) requires a fic.toml declaring \
                             [platform.{}] next to the .fis file",
                            pd.pd_name, bind.platform, bind.entry, bind.platform
                        ),
                        bind.span.clone(),
                        src.clone(),
                    ));
                    continue;
                };

                if !spec.platform.contains_key(bind.platform.as_str()) {
                    errors.push(Diagnostic::at(
                        format!(
                            "PD '{}': unknown platform '{}' — no [platform.{}] in fic.toml",
                            pd.pd_name, bind.platform, bind.platform
                        ),
                        bind.span.clone(),
                        src.clone(),
                    ));
                    continue;
                }
                if !spec.declares(&bind.platform, &bind.entry) {
                    errors.push(Diagnostic::at(
                        format!(
                            "PD '{}': platform '{}' declares no entry point '{}' \
                             (fic.toml [platform.{}] entrypoints)",
                            pd.pd_name, bind.platform, bind.entry, bind.platform
                        ),
                        bind.span.clone(),
                        src.clone(),
                    ));
                    continue;
                }

                if let Some(prev_entry) = seen_platforms.insert(&bind.platform, &bind.entry) {
                    errors.push(Diagnostic::at(
                        format!(
                            "PD '{}': process '{}' has multiple @bind annotations for \
                             platform '{}' ('{}' and '{}') — one per platform",
                            pd.pd_name, proc_decl.name, bind.platform, prev_entry, bind.entry
                        ),
                        bind.span.clone(),
                        src.clone(),
                    ));
                    continue;
                }

                if let Some(other) = taken.insert((&bind.platform, &bind.entry), &proc_decl.name) {
                    errors.push(Diagnostic::at(
                        format!(
                            "PD '{}': entry point {}.{} is bound by both '{}' and '{}'",
                            pd.pd_name, bind.platform, bind.entry, other, proc_decl.name
                        ),
                        bind.span.clone(),
                        src.clone(),
                    ));
                }
            }
        }

        // Implicit init sugar: with an active platform, `proc Init` binds to
        // `<active>.init`, which must therefore be declared.
        if let (Some(platform), Some(spec)) = (active, spec) {
            if pd.program.processes.iter().any(|p| p.name == "Init")
                && spec.platform.contains_key(platform)
                && !spec.declares(platform, "init")
            {
                errors.push(Diagnostic::at(
                    format!(
                        "PD '{}': `proc Init` is implicitly bound to {platform}.init, \
                         but [platform.{platform}] declares no 'init' entry point",
                        pd.pd_name
                    ),
                    0..1,
                    src.clone(),
                ));
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        let mut diags = Diagnostics(errors);
        diags.resolve_sources();
        Err(diags)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{ast::PdProgram, parse_program};

    fn pd(src: &str) -> Vec<PdProgram> {
        let mut prog = parse_program(src).unwrap();
        prog.filename = "test.fi".into();
        vec![PdProgram {
            pd_name: "pd1".into(),
            program: prog,
        }]
    }

    fn spec() -> PlatformSpec {
        toml::from_str(
            r#"
[platform.microkit]
entrypoints = ["init", "notified", "protected"]
"#,
        )
        .unwrap()
    }

    #[test]
    fn valid_bind_passes() {
        let pds = pd("@bind(microkit.notified)\nproc Notified() { Skip; }");
        assert!(check_binds(&pds, Some(&spec()), Some("microkit")).is_ok());
    }

    #[test]
    fn bind_without_fic_toml_errors() {
        let pds = pd("@bind(microkit.notified)\nproc Notified() { Skip; }");
        let err = check_binds(&pds, None, None).unwrap_err();
        assert!(err.0[0].to_string().contains("requires a fic.toml"));
    }

    #[test]
    fn unknown_platform_errors() {
        let pds = pd("@bind(linux.notified)\nproc Notified() { Skip; }");
        let err = check_binds(&pds, Some(&spec()), None).unwrap_err();
        assert!(err.0[0].to_string().contains("unknown platform 'linux'"));
    }

    #[test]
    fn unknown_entry_errors() {
        let pds = pd("@bind(microkit.reboot)\nproc Notified() { Skip; }");
        let err = check_binds(&pds, Some(&spec()), None).unwrap_err();
        assert!(err.0[0].to_string().contains("no entry point 'reboot'"));
    }

    #[test]
    fn duplicate_platform_bind_errors() {
        let pds =
            pd("@bind(microkit.notified)\n@bind(microkit.protected)\nproc Notified() { Skip; }");
        let err = check_binds(&pds, Some(&spec()), None).unwrap_err();
        assert!(err.0[0].to_string().contains("multiple @bind annotations"));
    }

    #[test]
    fn entry_collision_across_processes_errors() {
        let pds = pd("@bind(microkit.notified)\nproc A() { Skip; }\n\
             @bind(microkit.notified)\nproc B() { Skip; }");
        let err = check_binds(&pds, Some(&spec()), None).unwrap_err();
        assert!(err.0[0].to_string().contains("bound by both 'A' and 'B'"));
    }

    #[test]
    fn unknown_active_platform_errors() {
        let pds = pd("proc Done() { Skip; }");
        let err = check_binds(&pds, Some(&spec()), Some("cheri")).unwrap_err();
        assert!(err.0[0].to_string().contains("no [platform.cheri]"));
    }

    #[test]
    fn init_sugar_requires_declared_init() {
        let spec: PlatformSpec =
            toml::from_str("[platform.bare]\nentrypoints = [\"notified\"]").unwrap();
        let pds = pd("proc Init() { Skip; }");
        let err = check_binds(&pds, Some(&spec), Some("bare")).unwrap_err();
        assert!(err.0[0]
            .to_string()
            .contains("implicitly bound to bare.init"));
    }

    #[test]
    fn internal_processes_need_nothing() {
        let pds = pd("proc Done() { Skip; }");
        assert!(check_binds(&pds, None, None).is_ok());
        assert!(check_binds(&pds, Some(&spec()), Some("microkit")).is_ok());
    }
}
