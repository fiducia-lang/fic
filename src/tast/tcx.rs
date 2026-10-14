//! The global context: `rast`'s declarations, which it owns, and what
//! typing settles about them, in tables keyed by their ids.
//!
//! Each table is built over its `rast` arena, so it has an entry for every
//! id and nothing to look up by name. A reader that needs a declaration's
//! name and its type together gets both through a borrowed view
//! ([`StructView`], [`Field`]); nothing is copied. The tables are built
//! once, before any body is typed, and never change after.

use std::ops::Range;

use serde::Serialize;

use crate::error::{Diagnostic, Diagnostics};
use crate::rast::{self, ChanId, ConstId, Decls, IdVec, Idx, StructId};

use super::system::{self, Folded, Layout, Layouts};
use super::ty::{Ty, Values};

/// The project's declarations and their types.
#[derive(Debug, Serialize)]
pub struct Tcx {
    /// The declarations.
    pub decls: Decls,
    /// Each const's type and value.
    pub consts: IdVec<ConstId, Folded>,
    /// Each system struct's layout.
    pub structs: IdVec<StructId, Layout>,
    /// Each channel's payload type, `Σ(c)`.
    pub payloads: IdVec<ChanId, Ty>,
}

impl Tcx {
    /// Type the `.fis` declarations of `rast`, taking it over.
    ///
    /// Returns the context and the warnings.
    ///
    /// # Errors
    ///
    /// A const that does not fold or fit its declared type, a struct with
    /// no fixed size, a payload type whose array length does not fold.
    pub fn build(decls: Decls) -> Result<(Tcx, Diagnostics), Diagnostics> {
        let mut errors = Vec::new();
        let layouts = Layouts::system(&decls);
        let consts = system::consts(&decls, &layouts, &mut errors);
        let values: Values = consts.iter().map(|c| c.as_ref().map(|c| c.value)).collect();
        let structs = layouts.finish(&decls.structs, &values, &decls.file, &mut errors);
        let payloads = system::channels(&decls, &values, &mut errors);
        let warnings = Diagnostics::warnings(&mut errors);
        if !errors.is_empty() {
            return Err(failed(errors));
        }
        let tcx = Tcx {
            consts: complete(consts),
            structs: complete(structs),
            payloads: complete(payloads),
            decls,
        };
        Ok((tcx, warnings))
    }

    /// The consts' values, by id.
    pub(super) fn values(&self) -> Values {
        self.consts.iter().map(|c| Some(c.value)).collect()
    }

    /// System struct `id`, with its layout.
    #[must_use]
    pub fn structure(&self, id: StructId) -> StructView<'_> {
        StructView {
            decl: &self.decls.structs[id],
            layout: &self.structs[id],
        }
    }
}

/// A struct's declaration and its layout.
#[derive(Debug, Clone, Copy)]
pub struct StructView<'a> {
    /// The declaration.
    pub decl: &'a rast::Struct,
    /// Its layout.
    pub layout: &'a Layout,
}

impl<'a> StructView<'a> {
    /// Its name.
    #[must_use]
    pub fn name(&self) -> &'a str {
        &self.decl.name
    }

    /// Its packed size in bytes.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.layout.size
    }

    /// Field `index`.
    #[must_use]
    pub fn field(&self, index: usize) -> Field<'a> {
        let decl = &self.decl.fields[index];
        let layout = &self.layout.fields[index];
        Field {
            name: &decl.name,
            ty: &layout.ty,
            offset: layout.offset,
            span: &decl.span,
        }
    }

    /// Every field, in declaration order.
    pub fn fields(&self) -> impl Iterator<Item = Field<'a>> + '_ {
        (0..self.decl.fields.len()).map(|i| self.field(i))
    }
}

/// A struct field: its name, type and offset.
#[derive(Debug, Clone, Copy)]
pub struct Field<'a> {
    /// Its name.
    pub name: &'a str,
    /// Its type.
    pub ty: &'a Ty,
    /// Byte offset in the struct.
    pub offset: u64,
    /// Byte span in its file.
    pub span: &'a Range<usize>,
}

/// The build's errors, with their sources loaded for rendering.
pub(super) fn failed(errors: Vec<Diagnostic>) -> Diagnostics {
    let mut errors = Diagnostics(errors);
    errors.resolve_sources();
    errors
}

/// An arena every node of which was built.
pub(super) fn complete<I: Idx, T>(arena: IdVec<I, Option<T>>) -> IdVec<I, T> {
    arena
        .into_iter_enumerated()
        .map(|(_, n)| n.expect("built"))
        .collect()
}
