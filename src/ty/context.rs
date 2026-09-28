//! The typing context: the declaration-level type environments, built once
//! from the symbol table and read by every typing judgement.
//!
//! What every compiler surveyed does (rustc's collect-then-check, Go's
//! `packageObjects`, `CompCert`'s `bind_globdef`, `CakeML`'s `type_funs`,
//! Appel's two-pass semantic analysis): the environment of *declarations*
//! is built first, in one closed step, and body-level binders (receive
//! variables, event carriers in scope, block locals) are added transiently
//! while a body is checked — they never live here. It is data only; the
//! pass that builds and validates it is `pass::tyctx`.
//!
//! The context is a **projection of the symbol table**: same two scopes,
//! same names, with each declaration replaced by its type. Nothing is
//! re-resolved. The environments, named as in the type-system paper but
//! shaped by the table rather than the paper (a moving target):
//!
//! - **Σ** ([`SystemTypes`]): channel element types (`Σ(c) = Chan τ`),
//!   mapping element types (`Σ(μ) = Map τ`, PD → mapping), and
//!   the IRQ registered per PD. Regions and PDs need no entry — every name
//!   in the table's `mrs`/`pds` namespaces is one by construction.
//! - **Γ** ([`ProgramTypes::gamma`]): a program's global variables.
//! - **event signatures** ([`ProgramTypes::events`]): carrier types per
//!   named event — stored like function signatures (Appel's `FunEntry`,
//!   rustc's `fn_sig`), not as an environment of their own.
//! - **Φ** ([`ProgramTypes::phi`]): foreign function types per import
//!   alias — the projection of the table's `ForeignFn` objects through
//!   the language's [`ForeignTypes`](crate::ty::foreign::ForeignTypes)
//!   lowering. A function whose signature fic cannot represent is absent.
//!
//! There is no environment of process names: the table's `processes`
//! namespace already answers T-ProcRef.
//!
//! Immutable after the build, passed by `&` (`CompCert`'s `genv`/`cenv`,
//! `CakeML`'s `tenv`): a later verification effort can specify each
//! environment as a finite map and each check as a predicate over it.

use std::collections::HashMap;

use crate::ty::{FnTy, Ty};

/// Σ — the system-level type environment.
#[derive(Debug, Default)]
pub struct SystemTypes<'s> {
    /// `Σ(c) = Chan τ`: each channel's element type. `Byte` for a bare
    /// notification or an unannotated buffer.
    pub chans: HashMap<&'s str, Ty>,
    /// `Σ(μ) = Map τ`: each mapping's element type, PD → mapping → τ.
    /// Mappings carry no element annotation in the surface grammar yet, so
    /// every entry is `Byte` for now.
    pub mappings: HashMap<&'s str, HashMap<&'s str, Ty>>,
    /// `Σ(self.IRQ) = IRQ`: the interrupt registered for a PD (T-IRQDecl).
    pub irqs: HashMap<&'s str, u16>,
}

/// One program's type environments.
#[derive(Debug, Default)]
pub struct ProgramTypes<'s> {
    /// Γ: global variables. Body-level binders are added transiently by
    /// the judgement pass and never appear here.
    pub gamma: HashMap<&'s str, Ty>,
    /// Named events → carrier signature τ̄ (the block itself is typed by
    /// the judgement pass, T-Evt).
    pub events: HashMap<&'s str, Vec<Ty>>,
    /// Φ: import alias → exported function → its type. An alias whose
    /// file fic has not read (no reader for the language yet) maps to an
    /// empty table; a function whose signature does not lower is absent.
    pub phi: HashMap<&'s str, HashMap<&'s str, FnTy>>,
}

/// The whole project's typing context: Σ plus one [`ProgramTypes`] per PD
/// program, keyed like the symbol table.
#[derive(Debug, Default)]
pub struct TypingContext<'s> {
    system: SystemTypes<'s>,
    programs: HashMap<&'s str, ProgramTypes<'s>>,
}

impl<'s> TypingContext<'s> {
    /// An empty context; `pass::tyctx::build` fills it.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Σ, for the build pass to fill.
    pub(crate) fn system_mut(&mut self) -> &mut SystemTypes<'s> {
        &mut self.system
    }

    /// The program environments for `pd`, created on first use.
    pub(crate) fn program_mut(&mut self, pd: &'s str) -> &mut ProgramTypes<'s> {
        self.programs.entry(pd).or_default()
    }

    /// Σ.
    pub fn system(&self) -> &SystemTypes<'s> {
        &self.system
    }

    /// The environments of the program implementing `pd`.
    pub fn program(&self, pd: &str) -> Option<&ProgramTypes<'s>> {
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
