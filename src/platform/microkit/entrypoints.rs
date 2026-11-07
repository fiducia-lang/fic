//! A PD's kernel entry points, [`EntryPoints`]: the processes its
//! `@bind(microkit.<entry>)`s name.

use anyhow::{bail, Result};

use crate::base::{Entry, ProcId};

/// The `platform` namespace in `@bind(<platform>.<entry>)` for Microkit.
const PLATFORM: &str = "microkit";

/// The kernel entry points a Microkit protection domain exposes.
///
/// `init` (boot, once) and `notified` (the event loop) are **mandatory** —
/// Microkit invokes both on every PD — so the type stores them
/// non-optionally: a resolved `EntryPoints` cannot exist without both (see
/// [`EntryPoints::resolve`]).
#[derive(Debug, Clone, Copy)]
pub struct EntryPoints {
    /// `@bind(microkit.init)` — the boot handler.
    pub init: ProcId,
    /// `@bind(microkit.notified)` — the event loop.
    pub notified: ProcId,
}

impl EntryPoints {
    /// A PD's Microkit entry points, from its program's `@bind`s. A result
    /// always carries both mandatory ones.
    ///
    /// # Errors
    ///
    /// If either mandatory entry point (`microkit.init`,
    /// `microkit.notified`) is unbound.
    pub fn resolve(pd_name: &str, entries: &[Entry]) -> Result<Self> {
        let lookup = |entry: &str| {
            entries
                .iter()
                .find(|e| e.platform == PLATFORM && e.entry == entry)
                .map(|e| e.process)
        };

        match (lookup("init"), lookup("notified")) {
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
    use crate::base::{Idx, PdId};
    use crate::tast::env::built;
    use crate::tast::Tast;

    /// The resolved project of `dd`'s program `fi`.
    fn project(fi: &str) -> Tast {
        built(FIS, &[("dd", fi)]).expect("builds").0
    }

    fn resolve(tast: &Tast) -> Result<EntryPoints> {
        EntryPoints::resolve("dd", &tast.bodies[PdId::new(1)].entries)
    }

    const FIS: &str = "ProtectionDomain a(10);\n\
                       ProtectionDomain dd(30);\n\
                       Chan o2d = a <-> dd;\n\
                       Chan d2i = dd <-> a;";

    /// A program binding both mandatory entry points, out of declaration
    /// order and with names other than `Init` / `Notified`.
    const BOTH: &str = "proc Other() { o2d? -> Other(); }\n\
                        @bind(microkit.notified)\n\
                        proc Handler() { d2i? -> Handler(); }\n\
                        @bind(microkit.init)\n\
                        proc Boot() { Skip; }";

    #[test]
    fn resolves_both_entry_points_by_bind_not_name_or_order() {
        let env = project(BOTH);
        let entries = resolve(&env).unwrap();
        let processes = &env.bodies[PdId::new(1)].processes;
        assert_eq!(processes[entries.init].sig.name, "Boot");
        assert_eq!(processes[entries.notified].sig.name, "Handler");
    }

    #[test]
    fn resolve_names_the_missing_entry_point() {
        // Only `notified` bound → error names the missing `microkit.init`.
        let env = project(
            "@bind(microkit.notified)\n\
             proc Notified() { o2d? -> d2i! -> Notified(); }",
        );
        let err = resolve(&env).unwrap_err().to_string();
        assert!(err.contains("microkit.init"), "got: {err}");
        assert!(!err.contains("microkit.notified"), "got: {err}");
        assert!(err.contains("dd"), "got: {err}");
    }

    #[test]
    fn resolve_lists_both_when_neither_is_bound() {
        let env = project("proc P() { o2d? -> P(); }");
        let err = resolve(&env).unwrap_err().to_string();
        assert!(err.contains("microkit.init"), "got: {err}");
        assert!(err.contains("microkit.notified"), "got: {err}");
    }
}
