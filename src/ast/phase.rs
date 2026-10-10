//! The phases of the tree. One set of body node types (`Expr`, `Process`,
//! `Event`) serves every IR from the parse tree on, each node generic over
//! a [`Phase`] that says what its phase-specific leaves hold: a name as
//! written in [`Parsed`], an id in `rast`'s `Resolved`. A form one phase
//! lacks has [`Never`] there. After GHC's "Trees that Grow" (`HsExpr
//! GhcPs/GhcRn/GhcTc`). Declarations are not shared: each IR keeps its own.
//!
//! # When a step needs its own tree
//!
//! A step that only changes what the leaves hold (names to ids, then
//! types, then folded constants) is a new phase of this tree: one more
//! marker and its associated types. A step that changes the tree's shape
//! (a desugaring that adds, drops or reorders nodes, such as parameter
//! copies or channel kinds) gets its own types, as rustc's AST → HIR → THIR
//! and fic's own `Process` → `Ccfg` do.

use std::fmt::Debug;

use serde::Serialize;

use super::statement::VarDecl;
use super::types::Type;

/// What a phase puts in the leaves that change from phase to phase.
pub trait Phase: Debug + Clone + Serialize {
    /// A variable reference.
    type Var: Debug + Clone + Serialize;
    /// What a call calls.
    type Callee: Debug + Clone + Serialize;
    /// A type as written.
    type Type: Debug + Clone + Serialize;
    /// A struct field.
    type Field: Debug + Clone + Serialize;
    /// `m.vaddr`, when the phase has it as its own form.
    type Vaddr: Debug + Clone + Serialize;
    /// A process reference's target.
    type Proc: Debug + Clone + Serialize;
    /// A computation event's target.
    type Event: Debug + Clone + Serialize;
    /// A channel.
    type Chan: Debug + Clone + Serialize;
    /// A receive binder `c?x`.
    type Binder: Debug + Clone + Serialize;
    /// A process body's `x: T;`.
    type Decl: Debug + Clone + Serialize;
}

/// No value: the type of a form a phase does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Never {}

/// The parse tree: every name as written.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Parsed;

impl Phase for Parsed {
    type Var = String;
    type Callee = FnPath;
    type Type = Type;
    type Field = String;
    /// `m.vaddr` parses as a field access.
    type Vaddr = Never;
    type Proc = String;
    type Event = String;
    type Chan = String;
    type Binder = String;
    type Decl = VarDecl;
}

/// `alias.fn_name`, the callee of a parsed call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FnPath {
    /// The import alias.
    pub alias: String,
    /// The function's name.
    pub fn_name: String,
}
