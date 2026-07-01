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

    /// The Microkit kernel entry points a protection domain's processes bind
    /// to, resolved from their `@bind(microkit.<entry>)` annotations.
    ///
    /// Microkit calls `init()` once at boot and `notified()` on each event;
    /// this record names the process implementing each (`None` when unbound).
    /// Selection is by binding, never by process name.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct EntryPoints<'a> {
        /// Process bound to `microkit.init` — the boot handler.
        pub init: Option<&'a ProcessDecl>,
        /// Process bound to `microkit.notified` — the event loop.
        pub notified: Option<&'a ProcessDecl>,
    }

    impl<'a> EntryPoints<'a> {
        /// Resolve the Microkit entry-point bindings for one PD's processes.
        pub fn resolve(processes: &'a [ProcessDecl]) -> Self {
            Self {
                init: bound(processes, "init"),
                notified: bound(processes, "notified"),
            }
        }
    }

    /// The first process bound to `microkit.<entry>`, if any.
    fn bound<'a>(processes: &'a [ProcessDecl], entry: &str) -> Option<&'a ProcessDecl> {
        processes.iter().find(|d| {
            d.binds
                .iter()
                .any(|b| b.platform == PLATFORM && b.entry == entry)
        })
    }

    /// Enforce the Microkit ABI requirement: every protection domain that has
    /// a `.fi` program must designate a boot entry point with
    /// `@bind(microkit.init)`. Microkit calls `init()` on every PD at startup,
    /// so the binding is mandatory for the C / image target.
    ///
    /// Called from the emit path (not from code generation itself) so it gates
    /// real compilation while leaving the generators callable on partial
    /// fixtures. Pure verification (`--emit=xta`) does not require kernel entry
    /// points and is intentionally exempt.
    ///
    /// # Errors
    ///
    /// Returns an error naming the first PD whose program lacks a
    /// `microkit.init` binding.
    pub fn require_init(fiducia: &Fiducia) -> Result<()> {
        for program in &fiducia.programs {
            if EntryPoints::resolve(&program.program.processes)
                .init
                .is_none()
            {
                bail!(
                    "protection domain `{}` has no `@bind(microkit.init)` entry point \
                     (required for the Microkit C target: every PD must declare a boot process)",
                    program.pd_name
                );
            }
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

        #[test]
        fn resolves_entry_points_by_bind_not_name_or_order() {
            // The bound processes are declared out of order and freely named.
            let f = project(
                FIS,
                &[(
                    "dd",
                    "proc Other() { o2d?x -> Other(); }\n\
                     @bind(microkit.init)\n\
                     proc Boot() { Skip; }\n\
                     @bind(microkit.notified)\n\
                     proc Handler() { d2i?y -> Handler(); }",
                )],
            );
            let entries = EntryPoints::resolve(&f.programs[0].program.processes);
            assert_eq!(entries.init.map(|d| d.name.as_str()), Some("Boot"));
            assert_eq!(entries.notified.map(|d| d.name.as_str()), Some("Handler"));
        }

        #[test]
        fn require_init_rejects_a_program_without_a_boot_binding() {
            let f = project(
                FIS,
                &[(
                    "dd",
                    "@bind(microkit.notified)\n\
                     proc Notified() { o2d?pkt -> d2i!pkt -> Notified(); }",
                )],
            );
            let err = require_init(&f).unwrap_err().to_string();
            assert!(err.contains("microkit.init"), "got: {err}");
            assert!(err.contains("dd"), "got: {err}");
        }

        #[test]
        fn require_init_accepts_a_boot_binding_and_ignores_program_less_pds() {
            // `a` has no program (stub) — the mandate applies only to PDs that
            // declare a program, so this passes.
            let f = project(
                FIS,
                &[(
                    "dd",
                    "@bind(microkit.init)\n\
                     proc Init() { Skip; }",
                )],
            );
            require_init(&f).unwrap();
        }
    }
}
