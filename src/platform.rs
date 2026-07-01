//! Platform targets — interpreting `@bind(<platform>.<entry>)` bindings as
//! the kernel entry points a platform registers.
//!
//! `@bind(...)` is a platform-neutral annotation the parser records on each
//! process; naming the concrete entry points a platform expects is a *target*
//! concern, owned here rather than on the AST or inside a single backend.
//! Each supported platform gets a submodule — only [`microkit`] exists today;
//! others (e.g. CHERI) would sit alongside. This is also the natural seam for
//! a future link to a platform's real entry-point registry.

use anyhow::{bail, Result};

/// Platforms `fic` can currently target. `@bind(<platform>.…)` may name any
/// platform (the annotation is neutral), but only these have a backend.
pub const SUPPORTED: &[&str] = &["microkit"];

/// Validate an explicit `--platform` selection.
///
/// With no `--platform`, `fic` compiles whatever the `@bind` notation binds.
/// When one is given, it must be a platform `fic` supports.
///
/// # Errors
///
/// If `name` is not one of [`SUPPORTED`].
pub fn require_supported(name: &str) -> Result<()> {
    if SUPPORTED.contains(&name) {
        Ok(())
    } else {
        bail!(
            "unsupported --platform `{name}` (supported: {})",
            SUPPORTED.join(", ")
        )
    }
}

/// seL4 Microkit: `init()` (boot, once) and `notified()` (event loop).
pub mod microkit {
    use anyhow::{bail, Result};

    use crate::parser::process::ProcessDecl;

    /// The `platform` namespace in `@bind(<platform>.<entry>)` for Microkit.
    const PLATFORM: &str = "microkit";

    /// The kernel entry points a Microkit protection domain exposes.
    ///
    /// `init` (boot, once) and `notified` (the event loop) are **mandatory** —
    /// Microkit invokes both on every PD — so the type stores them
    /// non-optionally: a resolved `EntryPoints` cannot exist without both (see
    /// [`EntryPoints::resolve`]). Optional handlers a PD may or may not
    /// register (e.g. a future fault handler) would be added as `Option`
    /// fields. Until fic models the Microkit scheduler, this structural
    /// completeness is what certifies a protection domain is runnable.
    #[derive(Debug, Clone, Copy)]
    pub struct EntryPoints<'a> {
        /// `@bind(microkit.init)` — the boot handler.
        pub init: &'a ProcessDecl,
        /// `@bind(microkit.notified)` — the event loop.
        pub notified: &'a ProcessDecl,
    }

    impl<'a> EntryPoints<'a> {
        /// Resolve and validate one PD's Microkit entry points from its
        /// processes' `@bind(microkit.*)` annotations. Different targets may
        /// resolve differently, but every conforming result carries both
        /// mandatory entry points — that is what this constructor guarantees.
        ///
        /// # Errors
        ///
        /// If a `microkit.init` or `microkit.notified` entry point is bound by
        /// more than one process, or if either mandatory one is unbound.
        pub fn resolve(pd_name: &str, processes: &'a [ProcessDecl]) -> Result<Self> {
            let mut init = None;
            let mut notified = None;

            // Bind each entry point as it is encountered. Assigning a slot that
            // is already bound means two processes claim the same entry point —
            // reject it here rather than silently keeping the first.
            for proc in processes {
                for b in &proc.binds {
                    if b.platform != PLATFORM {
                        continue; // another platform's binding — not ours to resolve.
                    }
                    let slot = match b.entry.as_str() {
                        "init" => &mut init,
                        "notified" => &mut notified,
                        _ => continue, // optional / unknown entry point.
                    };
                    if slot.is_some() {
                        bail!(
                            "protection domain `{pd_name}`: `microkit.{}` is bound by more \
                             than one process (each entry point binds at most one process)",
                            b.entry
                        );
                    }
                    *slot = Some(proc);
                }
            }

            match (init, notified) {
                (Some(init), Some(notified)) => Ok(Self { init, notified }),
                (init, notified) => {
                    let mut missing = Vec::new();
                    if init.is_none() {
                        missing.push("microkit.init");
                    }
                    if notified.is_none() {
                        missing.push("microkit.notified");
                    }
                    bail!(
                        "protection domain `{pd_name}` is missing mandatory kernel entry \
                         point(s): {} (every Microkit PD must `@bind` them)",
                        missing.join(", ")
                    )
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::parser::ast::PdProgram;
        use crate::parser::{parse_program, parse_system, Fiducia};

        /// Build a `Fiducia` from an inline `.fis` and `(pd, .fi)` sources.
        fn project(fis: &str, programs: &[(&str, &str)]) -> Fiducia {
            let system = parse_system(fis).expect("fis parses");
            let programs = programs
                .iter()
                .map(|(pd, src)| PdProgram {
                    pd_name: (*pd).to_string(),
                    program: parse_program(src).expect("fi parses"),
                })
                .collect();
            Fiducia { system, programs }
        }

        const FIS: &str = "ProtectionDomain a(10);\n\
                           ProtectionDomain dd(30);\n\
                           Chan o2d = a <-> dd;\n\
                           Chan d2i = dd <-> a;";

        /// A program binding both mandatory entry points, out of declaration
        /// order and with names other than `Init` / `Notified`.
        const BOTH: &str = "proc Other() { o2d?x -> Other(); }\n\
                            @bind(microkit.notified)\n\
                            proc Handler() { d2i?y -> Handler(); }\n\
                            @bind(microkit.init)\n\
                            proc Boot() { Skip; }";

        #[test]
        fn resolves_both_entry_points_by_bind_not_name_or_order() {
            let f = project(FIS, &[("dd", BOTH)]);
            let entries = EntryPoints::resolve("dd", &f.programs[0].program.processes).unwrap();
            assert_eq!(entries.init.name, "Boot");
            assert_eq!(entries.notified.name, "Handler");
        }

        #[test]
        fn resolve_names_the_missing_entry_point() {
            // Only `notified` bound → error names the missing `microkit.init`.
            let f = project(
                FIS,
                &[(
                    "dd",
                    "@bind(microkit.notified)\n\
                     proc Notified() { o2d?pkt -> d2i!pkt -> Notified(); }",
                )],
            );
            let err = EntryPoints::resolve("dd", &f.programs[0].program.processes)
                .unwrap_err()
                .to_string();
            assert!(err.contains("microkit.init"), "got: {err}");
            assert!(!err.contains("microkit.notified"), "got: {err}");
            assert!(err.contains("dd"), "got: {err}");
        }

        #[test]
        fn resolve_lists_both_when_neither_is_bound() {
            let f = project(FIS, &[("dd", "proc P() { o2d?x -> P(); }")]);
            let err = EntryPoints::resolve("dd", &f.programs[0].program.processes)
                .unwrap_err()
                .to_string();
            assert!(err.contains("microkit.init"), "got: {err}");
            assert!(err.contains("microkit.notified"), "got: {err}");
        }

        #[test]
        fn two_processes_binding_the_same_entry_point_is_rejected() {
            let f = project(
                FIS,
                &[(
                    "dd",
                    "@bind(microkit.init)\nproc Boot() { Skip; }\n\
                     @bind(microkit.notified)\nproc A() { o2d?x -> A(); }\n\
                     @bind(microkit.notified)\nproc B() { d2i?y -> B(); }",
                )],
            );
            let err = EntryPoints::resolve("dd", &f.programs[0].program.processes)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("microkit.notified") && err.contains("more than one process"),
                "got: {err}"
            );
        }
    }
}
