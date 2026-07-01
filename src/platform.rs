//! Platform targets — interpreting `@bind(<platform>.<entry>)` bindings as
//! the kernel entry points a platform registers.
//!
//! `@bind(...)` is a platform-neutral annotation the parser records on each
//! process; naming the concrete entry points a platform expects is a *target*
//! concern, owned here rather than on the AST or inside a single backend.
//! Each supported platform gets a submodule — only [`microkit`] exists today;
//! others (e.g. CHERI) would sit alongside. This is also the natural seam for
//! a future link to a platform's real entry-point registry.

/// seL4 Microkit: `init()` (boot, once) and `notified()` (event loop).
pub mod microkit {
    use anyhow::{bail, Result};

    use crate::parser::process::ProcessDecl;
    use crate::parser::Fiducia;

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
        /// If either mandatory entry point (`microkit.init`,
        /// `microkit.notified`) is unbound; the message names each one that
        /// is missing.
        pub fn resolve(pd_name: &str, processes: &'a [ProcessDecl]) -> Result<Self> {
            match (bound(processes, "init"), bound(processes, "notified")) {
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

    /// The process bound to `microkit.<entry>` via `@bind(...)`, if any.
    ///
    /// The lenient primitive, for targets that tolerate partial or absent
    /// bindings — e.g. the UPPAAL lowering, which also verifies pure CSP
    /// models that carry no kernel bindings at all.
    pub fn bound<'a>(processes: &'a [ProcessDecl], entry: &str) -> Option<&'a ProcessDecl> {
        processes.iter().find(|d| {
            d.binds
                .iter()
                .any(|b| b.platform == PLATFORM && b.entry == entry)
        })
    }

    /// Enforce Microkit entry-point conformance for a whole project: every PD
    /// that has a program must resolve to a complete [`EntryPoints`].
    ///
    /// Called on the C / image emit path; pure verification (`--emit=xta`)
    /// does not require kernel entry points and is intentionally exempt.
    ///
    /// # Errors
    ///
    /// If any PD's program is missing `microkit.init` or `microkit.notified`.
    pub fn require_entry_points(fiducia: &Fiducia) -> Result<()> {
        for program in &fiducia.programs {
            EntryPoints::resolve(&program.pd_name, &program.program.processes)?;
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::parser::ast::PdProgram;
        use crate::parser::{parse_program, parse_system};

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
        fn require_entry_points_accepts_a_conforming_project() {
            require_entry_points(&project(FIS, &[("dd", BOTH)])).unwrap();
        }
    }
}
