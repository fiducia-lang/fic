//! The typing context: the five environments of the vanilla type system
//! (POPL type-system paper, §Type Environments and Judgements), built
//! from declarations before any expression or process is checked —
//! "System-Level Typing: Building the Context".
//!
//! Naming follows the paper: Γ (per-PD variable value types), Σ (system
//! entity types), Φ (foreign function types), Ξ (named event carrier
//! signatures), Π (declared process names). Σ is not stored as one
//! name→σ map: the dense-id ranges of `ast::ids` already carry the
//! axiom entries (every `MrId` is `Mem` by T-Mem, every `PdId` a `PD`
//! by T-PDDecl — priority range 0..254 is parser-enforced), so only the
//! informative parts are materialised here: element types for channels
//! and mappings, and IRQ registration.
//!
//! Reference-existence and uniqueness checks are `pass::resolve`'s
//! province (channel PD refs, buffer-region refs, a region backing at
//! most one channel); the mapping-range *Disj* invariant of T-PDWf is
//! enforced by `pass::materialize::check_overlaps`. [`build`] adds only
//! the premises no pass enforces today: T-SyncChan's priority ordering,
//! the `p₁ ≠ p₂` endpoint premise, and payload admissibility τ ∈ 𝒮 ∪ 𝒫.

use std::collections::{HashMap, HashSet};

use crate::ast::{ChannelKind, Fiducia, PdId, PrimitiveType};
use crate::error::{Diagnostic, Diagnostics};
use crate::pass::data::DataEnv;
use crate::pass::ids::NameIndex;
use crate::ty::{FnTy, Ty};

/// The five typing environments, keyed by dense declaration ids.
///
/// Borrows names from the [`Fiducia`] it was built from, like
/// `pass::resolve::SymbolTable`.
#[derive(Debug, Default)]
pub struct TypingContext<'s> {
    /// Σ, channel part: each channel's element type, indexed by
    /// `ChanId` — `Σ(c) = Chan τ`. `Byte` for a bare notification or an
    /// unannotated buffer (T-NotifyChan / T-SyncChan / T-AsyncChan's
    /// omitted-annotation default).
    pub chan_ty: Vec<Ty>,
    /// Σ, mapping part: `Σ(μ) = Map τ` per `(PD, mapping name)`.
    /// Mappings carry no element annotation in the surface grammar yet,
    /// so every entry is the paper's default `Byte` for now.
    pub map_ty: HashMap<(PdId, &'s str), Ty>,
    /// Σ, IRQ part: `Σ(self.IRQ) = IRQ` — the interrupt registered for
    /// a PD in the system file (T-IRQDecl).
    pub irqs: HashMap<PdId, u16>,
    /// `Γ_p`: each PD's global variables (top-level `.fi` declarations).
    /// Typing extends it transiently (receive binders, carriers,
    /// block-locals); those bindings never appear here.
    pub gamma: HashMap<PdId, HashMap<&'s str, Ty>>,
    /// Φ: foreign function types at the FFI boundary. Declared but
    /// EMPTY until the foreign signature table lands (#296) — fic does
    /// not parse imported C/Pancake signatures yet.
    pub phi: HashMap<PdId, HashMap<&'s str, FnTy>>,
    /// Ξ: named event declarations — event name → carrier signature τ̄.
    /// (The body block is on the `EvtDecl`; declaration-time body
    /// checking is the vanilla judgement pass's job, not the context's.)
    pub xi: HashMap<PdId, HashMap<&'s str, Vec<Ty>>>,
    /// Π: the declared process names of each PD, collected before any
    /// body is checked — what makes mutual recursion typable without an
    /// occurs check (T-ProcRef).
    pub pi: HashMap<PdId, HashSet<&'s str>>,
}

/// Build the typing context from a project's declarations.
///
/// Runs after `check_data` (whose `DataEnv` folds named array lengths)
/// and is independent of `resolve` — a channel endpoint or region that
/// doesn't resolve is *resolve's* diagnostic; here such entries are
/// skipped rather than double-reported.
///
/// # Errors
///
/// Diagnostics for the context-building premises no other pass checks:
/// - T-SyncChan: a sync channel's sender must have strictly lower
///   priority than its receiver (`p₁.pri < p₂.pri`).
/// - `p₁ ≠ p₂` for every channel kind (self-loop channels).
/// - Channel payload admissibility: τ ∈ 𝒮 ∪ 𝒫 — a struct or scalar,
///   never an array.
/// - An unresolvable declared type (e.g. an undeclared array-length
///   const) in a payload, variable, or event carrier.
pub fn build<'s>(
    fiducia: &'s Fiducia,
    names: &NameIndex<'s>,
    env: &DataEnv,
) -> Result<TypingContext<'s>, Diagnostics> {
    let system = &fiducia.system;
    let mut errors: Vec<Diagnostic> = Vec::new();
    let mut cx = TypingContext::default();

    // Σ, channels: element types + the channel-declaration premises.
    for ch in &system.channels {
        cx.chan_ty
            .push(channel_entry(ch, system, names, env, &mut errors));
    }

    // Σ, IRQs.
    for id in system.pd_ids() {
        if let Some(irq) = system.pd(id).and_then(|pd| pd.irq) {
            cx.irqs.insert(id, irq);
        }
    }

    // Per-PD program environments. A program whose PD name doesn't
    // resolve contributes nothing (resolve reports that).
    for prog in &fiducia.programs {
        let Some(pd) = names.pd(&prog.pd_name) else {
            continue;
        };
        let p = &prog.program;

        for m in &p.mappings {
            // Σ, mappings: no surface element annotation yet → Byte.
            cx.map_ty
                .insert((pd, m.name.as_str()), Ty::Prim(PrimitiveType::Byte));
        }

        let gamma = cx.gamma.entry(pd).or_default();
        for v in &p.vars {
            match Ty::from_surface(&v.type_name, &env.const_values) {
                Ok(ty) => {
                    gamma.insert(v.var_name.as_str(), ty);
                }
                Err(msg) => errors.push(Diagnostic::at(
                    format!("variable '{}': {msg}", v.var_name),
                    v.span.clone(),
                    p.filename.clone(),
                )),
            }
        }

        let xi = cx.xi.entry(pd).or_default();
        for ev in &p.events {
            let mut sig = Vec::with_capacity(ev.carriers.len());
            for (surface, carrier) in &ev.carriers {
                match Ty::from_surface(surface, &env.const_values) {
                    Ok(ty) => sig.push(ty),
                    Err(msg) => errors.push(Diagnostic::at(
                        format!("event '{}', carrier '{carrier}': {msg}", ev.name),
                        ev.span.clone(),
                        p.filename.clone(),
                    )),
                }
            }
            xi.insert(ev.name.as_str(), sig);
        }

        cx.pi
            .entry(pd)
            .or_default()
            .extend(p.processes.iter().map(|d| d.name.as_str()));
        cx.phi.entry(pd).or_default();
    }

    Diagnostics::finish(errors, cx)
}

/// One channel's Σ entry: check the channel-declaration premises and
/// return its element type (`Σ(c) = Chan τ`).
fn channel_entry(
    ch: &crate::ast::ChannelDecl,
    system: &crate::ast::System,
    names: &NameIndex<'_>,
    env: &DataEnv,
    errors: &mut Vec<Diagnostic>,
) -> Ty {
    if ch.sender == ch.receiver {
        errors.push(Diagnostic::at(
            format!(
                "channel '{}': sender and receiver are both '{}' — a channel connects two distinct protection domains",
                ch.name, ch.sender
            ),
            ch.receiver_offset..ch.receiver_offset + ch.receiver.len(),
            system.filename.clone(),
        ));
    }
    if ch.kind == ChannelKind::SyncUni {
        let sender = names.pd(&ch.sender).and_then(|id| system.pd(id));
        let receiver = names.pd(&ch.receiver).and_then(|id| system.pd(id));
        if let (Some(s), Some(r)) = (sender, receiver) {
            if s.priority >= r.priority {
                errors.push(Diagnostic::at(
                    format!(
                        "sync channel '{}': sender '{}' (priority {}) must have strictly lower priority than receiver '{}' (priority {}) — seL4 protected procedure calls go low-to-high",
                        ch.name, s.name, s.priority, r.name, r.priority
                    ),
                    ch.sender_offset..ch.sender_offset + ch.sender.len(),
                    system.filename.clone(),
                ));
            }
        }
    }
    match ch.buffer.as_ref().and_then(|b| b.payload.as_ref()) {
        None => Ty::Prim(PrimitiveType::Byte),
        Some(surface) => match Ty::from_surface(surface, &env.const_values) {
            Ok(ty @ (Ty::Prim(_) | Ty::Struct(_))) => ty,
            Ok(Ty::Array { .. } | Ty::AddrIn(_)) => {
                errors.push(Diagnostic::at(
                    format!(
                        "channel '{}': payload must be a struct or fixed-width scalar (τ ∈ 𝒮 ∪ 𝒫), not an array",
                        ch.name
                    ),
                    ch.span.clone(),
                    system.filename.clone(),
                ));
                Ty::Prim(PrimitiveType::Byte)
            }
            Err(msg) => {
                errors.push(Diagnostic::at(
                    format!("channel '{}': {msg}", ch.name),
                    ch.span.clone(),
                    system.filename.clone(),
                ));
                Ty::Prim(PrimitiveType::Byte)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{ChanId, ChannelBuffer, Type};
    use crate::parser::{parse_program, parse_system};
    use crate::pass::data::check_data;

    /// Parse a `.fis` + optional `.fi` sources into a `Fiducia` and run
    /// [`build`] on it.
    fn build_from(fis: &str, fi: &[(&str, &str)]) -> Result<(), String> {
        let fiducia = fixture(fis, fi);
        let env = check_data(&fiducia).expect("data layer");
        let names = NameIndex::build(&fiducia.system);
        build(&fiducia, &names, &env)
            .map(|_| ())
            .map_err(|d| d.to_string())
    }

    fn fixture(fis: &str, fi: &[(&str, &str)]) -> Fiducia {
        let system = parse_system(fis).expect("system fixture");
        let programs = fi
            .iter()
            .map(|(pd, src)| crate::ast::PdProgram {
                pd_name: (*pd).to_owned(),
                program: parse_program(src).expect("program fixture"),
            })
            .collect();
        Fiducia { system, programs }
    }

    #[test]
    fn sync_channel_requires_lower_sender_priority() {
        let fis = "ProtectionDomain hi(200);\n\
                   ProtectionDomain lo(10);\n\
                   Sync Chan c = hi --> lo;";
        let err = build_from(fis, &[]).unwrap_err();
        assert!(err.contains("strictly lower priority"), "got: {err}");

        // The legal direction passes.
        let ok = "ProtectionDomain hi(200);\n\
                  ProtectionDomain lo(10);\n\
                  Sync Chan c = lo --> hi;";
        assert!(build_from(ok, &[]).is_ok());
    }

    #[test]
    fn channel_endpoints_must_differ() {
        let fis = "ProtectionDomain a(10);\nChan c = a <-> a;";
        let err = build_from(fis, &[]).unwrap_err();
        assert!(err.contains("distinct protection domains"), "got: {err}");
    }

    #[test]
    fn array_payload_is_inadmissible() {
        let fis = "MemoryRegion ring(0x1000);\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain b(20);\n\
                   Chan c = a --> b via ring;";
        let mut fiducia = fixture(fis, &[]);
        // The surface grammar has no array-payload spelling; force one to
        // exercise the τ ∈ 𝒮 ∪ 𝒫 premise directly.
        fiducia.system.channels[0].buffer = Some(ChannelBuffer {
            region: "ring".to_owned(),
            payload: Some(Type::Array {
                elem: Box::new(Type::Primitive(PrimitiveType::Byte)),
                size: crate::ast::ArraySize::Lit(4),
            }),
        });
        let env = check_data(&fiducia).expect("data layer");
        let names = NameIndex::build(&fiducia.system);
        let err = build(&fiducia, &names, &env).unwrap_err().to_string();
        assert!(err.contains("not an array"), "got: {err}");
    }

    #[test]
    fn chan_ty_defaults_and_struct_payloads() {
        let fis = "struct Slot { len: uint32; addr: uint64; }\n\
                   MemoryRegion ring(0x1000);\n\
                   ProtectionDomain a(10);\n\
                   ProtectionDomain b(20);\n\
                   Chan bare = a --> b;\n\
                   Chan typed = a --> b via ring<Slot>;";
        let fiducia = fixture(fis, &[]);
        let env = check_data(&fiducia).expect("data layer");
        let names = NameIndex::build(&fiducia.system);
        let cx = build(&fiducia, &names, &env).expect("context");
        assert_eq!(cx.chan_ty[ChanId(0).0], Ty::Prim(PrimitiveType::Byte));
        assert_eq!(cx.chan_ty[ChanId(1).0], Ty::Struct("Slot".to_owned()));
    }

    #[test]
    fn per_pd_environments_are_populated() {
        let fis = "Low MemoryRegion m(0x1000, 0x1000);\nProtectionDomain a(10, 5);";
        let fi = "import \"c/x.h\" as impl;\n\
                  Low Mapping store(m, 0x2_000_000, \"rw\", false);\n\
                  rounds: int;\n\
                  evt tally.|v: int|: rounds = v;\n\
                  proc Init() { Skip; }\n\
                  proc Notified() { tally.rounds -> Notified(); }";
        let fiducia = fixture(fis, &[("a", fi)]);
        let env = check_data(&fiducia).expect("data layer");
        let names = NameIndex::build(&fiducia.system);
        let cx = build(&fiducia, &names, &env).expect("context");

        let a = names.pd("a").expect("pd id");
        assert_eq!(cx.irqs.get(&a), Some(&5));
        assert_eq!(
            cx.map_ty.get(&(a, "store")),
            Some(&Ty::Prim(PrimitiveType::Byte))
        );
        assert_eq!(
            cx.gamma[&a].get("rounds"),
            Some(&Ty::Prim(PrimitiveType::Int))
        );
        assert_eq!(cx.xi[&a]["tally"], vec![Ty::Prim(PrimitiveType::Int)]);
        assert!(cx.pi[&a].contains("Init") && cx.pi[&a].contains("Notified"));
        assert!(cx.phi[&a].is_empty());
    }
}
