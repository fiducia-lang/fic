//! UPPAAL Network of Timed Automata (NTA) intermediate representation.
//!
//! A small typed mirror of the UPPAAL flat-system-1.5 schema: enough to
//! describe the philosophers translation and similar process-algebra
//! lowerings, but no clocks, no committed locations, no broadcast channels
//! (those land alongside future timed and richer-channel features).
//!
//! Every location the lowering creates is **urgent**. The `CoreFi` LTS is
//! untimed, and in UPPAAL a non-urgent location may delay forever — a run
//! that never takes another edge. Liveness (`A<> p`, `p --> q`) quantifies
//! over such runs, so without urgency it fails on every model that can
//! idle. Urgent locations make "eventually" mean "on every interleaving",
//! and leave `deadlock` (no enabled edge) exactly as it was.

#![allow(dead_code)]

/// A complete UPPAAL Network of Timed Automata.
#[derive(Debug, Default)]
pub struct Nta {
    /// Top-level (`<nta><declaration>`) global declarations: chans,
    /// shared variables, capacity constants.
    pub global_declarations: Vec<String>,
    /// One template per Fiducia `ProtectionDomain`.
    pub templates: Vec<Template>,
    /// `<system>` instantiations, e.g. `phil0_inst = Phil0();`.
    pub instances: Vec<String>,
    /// Names of instances composed under `system ...;`.
    pub system_processes: Vec<String>,
}

/// A UPPAAL template — the per-PD timed automaton.
#[derive(Debug)]
pub struct Template {
    /// Template name (`UpperCamelCase`).
    pub name: String,
    /// Template-local declarations: bool/int variables and the
    /// auto-generated event functions (one per Fiducia event).
    pub declarations: Vec<String>,
    /// All locations in the template.
    pub locations: Vec<Location>,
    /// ID of the initial location (must reference one of `locations`).
    pub init: String,
    /// Edges between locations.
    pub transitions: Vec<Transition>,
}

/// A UPPAAL location (state).
#[derive(Debug)]
pub struct Location {
    /// Stable identifier — referenced by `init` and by transition
    /// `source` / `target`.
    pub id: String,
    /// Display name shown in the UPPAAL GUI.
    pub name: String,
    /// Time may not pass here (`<urgent/>`). Always `true` for lowered
    /// process-algebra locations — see the module docs.
    pub urgent: bool,
}

/// A directed edge between two locations.
#[derive(Debug, Default)]
pub struct Transition {
    /// Source location id.
    pub source: String,
    /// Target location id.
    pub target: String,
    /// Optional guard label (UPPAAL boolean expression).
    pub guard: Option<String>,
    /// Optional synchronisation label, e.g. `c!` or `c?`.
    pub sync: Option<String>,
    /// Optional update label, e.g. `c_buf++` or `think();`.
    pub update: Option<String>,
    /// Optional select label, e.g. `sel_0 : int[1,2]` — a non-deterministic
    /// choice the edge makes before its guard and update are evaluated; the
    /// bound names are in scope in both.
    pub select: Option<String>,
}
