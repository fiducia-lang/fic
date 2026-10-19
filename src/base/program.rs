//! The `.fi` declarations resolution fixes and typing never changes: event
//! and process signatures, and the platform entry points.

use std::ops::Range;

use serde::Serialize;

use super::id::ProcId;
use super::types::TypeRef;

/// An event's signature, `evt name(carriers)`; its body is the layer's
/// event body.
#[derive(Debug, Clone, Serialize)]
pub struct EventDecl {
    /// Its name.
    pub name: String,
    /// The carriers' types, in order; the carriers are the body's first
    /// locals.
    pub carriers: Vec<TypeRef>,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A process's signature, `proc Name(params)`; its body is the layer's
/// process body.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessDecl {
    /// Its name.
    pub name: String,
    /// The parameters' types, in order; the parameters are the body's
    /// first locals.
    pub params: Vec<TypeRef>,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// `@bind(platform.entry)` on a process.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// Platform namespace, e.g. `microkit`.
    pub platform: String,
    /// Entry point within it, e.g. `notified`.
    pub entry: String,
    /// The bound process.
    pub process: ProcId,
}
