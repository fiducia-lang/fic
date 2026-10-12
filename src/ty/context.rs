//! The typing context: the declaration-level type environments, built once
//! from `rast` by `pass::tyctx` and read by every typing judgement. Data
//! only; immutable after the build; passed by `&`.
//!
//! A projection of `rast`'s declarations — the system's and each
//! program's, by name, each declaration replaced by its type; nothing is
//! re-resolved. Keyed by owned names, so it lives beside the `Rast` it
//! was built from, until `tast` keys types by id. Body-level
//! binders (receive variables, carriers in scope, locals) are added
//! transiently while a body is checked and never live here.
//!
//! - **Σ** ([`SystemTypes`]): each channel's element type (`Σ(c) = Chan
//!   τ`), each mapping's (`Σ(μ) = Map τ`, PD → mapping), the IRQ per PD.
//!   Regions and PDs need no entry: `rast`'s arenas are the proof.
//! - **Γ** ([`ProgramTypes::gamma`]): a program's global variables.
//! - **Event signatures** ([`ProgramTypes::events`]): carrier types per
//!   event, stored like function signatures.
//! - **Φ** ([`ProgramTypes::phi`]): foreign function types per import
//!   alias, the imported module's `ForeignFn`s lowered by the language's
//!   [`ForeignTypes`](crate::ty::foreign::ForeignTypes); a signature fic
//!   cannot represent is absent.
//!
//! No environment of process names: each program's `processes` arena
//! answers that.

use std::collections::HashMap;

use crate::ty::{FnTy, Ty};

/// Σ — the system-level type environment.
#[derive(Debug, Default)]
pub struct SystemTypes {
    /// `Σ(c) = Chan τ`: each channel's element type. `Byte` for a bare
    /// notification or an unannotated buffer.
    pub chans: HashMap<String, Ty>,
    /// `Σ(μ) = Map τ`: each mapping's element type, PD → mapping → τ.
    /// Mappings carry no element annotation in the surface grammar yet, so
    /// every entry is `Byte` for now.
    pub mappings: HashMap<String, HashMap<String, Ty>>,
    /// `Σ(self.IRQ) = IRQ`: the interrupt registered for a PD (T-IRQDecl).
    pub irqs: HashMap<String, u16>,
}

/// One program's type environments.
#[derive(Debug, Default)]
pub struct ProgramTypes {
    /// Γ: global variables. Body-level binders are added transiently by
    /// the judgement pass and never appear here.
    pub gamma: HashMap<String, Ty>,
    /// Named events → carrier signature τ̄ (the block itself is typed by
    /// the judgement pass, T-Evt).
    pub events: HashMap<String, Vec<Ty>>,
    /// Φ: import alias → exported function → its type. An alias whose
    /// file fic has not read (no reader for the language yet) maps to an
    /// empty table; a function whose signature does not lower is absent.
    pub phi: HashMap<String, HashMap<String, FnTy>>,
}

/// The whole project's typing context: Σ plus one [`ProgramTypes`] per PD
/// program, keyed by PD name.
#[derive(Debug, Default)]
pub struct TypingContext {
    system: SystemTypes,
    programs: HashMap<String, ProgramTypes>,
}

impl TypingContext {
    /// An empty context; `pass::tyctx::build` fills it.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Σ, for the build pass to fill.
    pub(crate) fn system_mut(&mut self) -> &mut SystemTypes {
        &mut self.system
    }

    /// The program environments for `pd`, created on first use.
    pub(crate) fn program_mut(&mut self, pd: &str) -> &mut ProgramTypes {
        self.programs.entry(pd.to_owned()).or_default()
    }

    /// Σ.
    pub fn system(&self) -> &SystemTypes {
        &self.system
    }

    /// The environments of the program implementing `pd`.
    pub fn program(&self, pd: &str) -> Option<&ProgramTypes> {
        self.programs.get(pd)
    }

    /// `Σ(c)`: the element type of channel `name`.
    pub fn chan_ty(&self, name: &str) -> Option<&Ty> {
        self.system.chans.get(name)
    }

    /// `Σ(μ)`: the element type of mapping `name` in program `pd`.
    pub fn mapping_ty(&self, pd: &str, name: &str) -> Option<&Ty> {
        self.system.mappings.get(pd)?.get(name)
    }

    /// The IRQ registered for `pd`, if any.
    pub fn irq(&self, pd: &str) -> Option<u16> {
        self.system.irqs.get(pd).copied()
    }

    /// `Γ_pd(x)`: the type of global variable `name` in program `pd`.
    pub fn var_ty(&self, pd: &str, name: &str) -> Option<&Ty> {
        self.programs.get(pd)?.gamma.get(name)
    }

    /// The carrier signature of event `name` in program `pd`.
    pub fn event_sig(&self, pd: &str, name: &str) -> Option<&[Ty]> {
        self.programs.get(pd)?.events.get(name).map(Vec::as_slice)
    }

    /// `Φ_pd(alias.name)`: the type of a foreign function callable from
    /// program `pd`.
    pub fn foreign_ty(&self, pd: &str, alias: &str, name: &str) -> Option<&FnTy> {
        self.programs.get(pd)?.phi.get(alias)?.get(name)
    }
}
