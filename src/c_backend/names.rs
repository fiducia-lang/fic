//! How a fic name is spelled in C.
//!
//! A unit's file scope holds C's keywords, what it includes (`<microkit.h>`,
//! `<stdint.h>`, `<stdbool.h>`, the imported files), the data layer's
//! `#define`d constants, its own runtime (`fic_*`, `FIC_*`), the platform
//! symbols, and the program's variables. A fic name is spelled as written
//! unless one of those has it; then it gains a prefix:
//!
//! - `evt_` for an event's function, always;
//! - `var_` for a platform symbol or a variable whose name is taken;
//! - `loc_` for a proc var named like a local, which would otherwise be
//!   that local's `static`.
//!
//! The prefixes are taken too, so a name written `var_x` is spelled
//! `var_var_x` and never meets the spelling of `x`.
//!
//! Proc vars (parameters, declarations, receive binders) are one
//! file-scope `static` per name, shared across processes: a parameter reads
//! the `static` of the binder it was passed. So a proc var is spelled by its
//! name alone, never by its process.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Deref;

use crate::base::{BodyVarId, BodyVarKind, ChanId, IdVec, Mapping, ProcId, VarRef};
use crate::ccfg::{Message, Ring};
use crate::foreign::ForeignModules;
use crate::tast::{BodyVar, ProgramView};

/// C11's keywords and what the unit's headers and Microkit's entry points
/// define.
const C_RESERVED: &[&str] = &[
    "auto",
    "break",
    "case",
    "char",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "float",
    "for",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "register",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
    "_Alignas",
    "_Alignof",
    "_Atomic",
    "_Bool",
    "_Complex",
    "_Generic",
    "_Imaginary",
    "_Noreturn",
    "_Static_assert",
    "_Thread_local",
    "bool",
    "true",
    "false",
    "NULL",
    "int8_t",
    "int16_t",
    "int32_t",
    "int64_t",
    "uint8_t",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "intptr_t",
    "uintptr_t",
    "size_t",
    "main",
    "init",
    "notified",
    "protected",
    "fault",
];

/// Prefixes the unit's runtime, filib's calls, Microkit's API and the
/// renaming use.
const RESERVED_PREFIXES: &[&str] = &[
    "fic_",
    "FIC_",
    "fi_",
    "microkit_",
    "seL4_",
    "evt_",
    "var_",
    "loc_",
];

/// The names one PD's unit has taken, and the program's locals.
pub(super) struct Spelling {
    /// Names no fic name may be spelled as: [`C_RESERVED`], the constants,
    /// every function the imported files export.
    reserved: HashSet<String>,
    /// The platform symbols, as spelled.
    platform: HashSet<String>,
    /// The program's locals, as written.
    locals: HashSet<String>,
}

impl Spelling {
    /// The spellings for `names`'s unit, which `#include`s the C files
    /// `foreign` links to its program whole.
    pub(super) fn new(names: ProgramView<'_>, foreign: &ForeignModules) -> Self {
        let mut reserved: HashSet<String> = C_RESERVED.iter().map(|&s| s.to_owned()).collect();
        reserved.extend(names.tenv.consts.iter().map(|c| c.name.clone()));
        for file in foreign.linked(names.pd) {
            let exports = &foreign.modules[file.module].exports;
            reserved.extend(exports.iter().map(|f| f.name.clone()));
        }
        let mut spelling = Self {
            reserved,
            platform: HashSet::new(),
            locals: names.locals().iter().map(|g| g.name.clone()).collect(),
        };
        let mut platform = HashSet::new();
        for (chan, _, _) in names.ends() {
            platform.insert(spelling.symbol(&names.chan(chan).name).into_owned());
        }
        if names.irq_id().is_some() {
            platform.insert("irq".to_owned());
        }
        for (_, m) in names.mappings() {
            for suffix in ["vaddr", "size", "paddr"] {
                platform.insert(
                    spelling
                        .symbol(&format!("{}_{suffix}", m.name))
                        .into_owned(),
                );
            }
        }
        spelling.platform = platform;
        spelling
    }

    fn is_reserved(&self, name: &str) -> bool {
        self.reserved.contains(name) || RESERVED_PREFIXES.iter().any(|p| name.starts_with(p))
    }

    /// A platform symbol: a channel's id, a mapping's `_vaddr`, `_size` or
    /// `_paddr`.
    pub(super) fn symbol<'n>(&self, name: &'n str) -> Cow<'n, str> {
        if self.is_reserved(name) {
            Cow::Owned(format!("var_{name}"))
        } else {
            Cow::Borrowed(name)
        }
    }

    /// An event's function: `evt_<name>`, or `var_evt_<name>` when an
    /// imported function or a constant already has that name.
    pub(super) fn event(&self, name: &str) -> String {
        let function = format!("evt_{name}");
        if self.reserved.contains(&function) {
            format!("var_{function}")
        } else {
            function
        }
    }

    /// A local, an event carrier or an event declaration.
    pub(super) fn var<'n>(&self, name: &'n str) -> Cow<'n, str> {
        if self.is_reserved(name) || self.platform.contains(name) {
            Cow::Owned(format!("var_{name}"))
        } else {
            Cow::Borrowed(name)
        }
    }

    /// A process parameter, declaration or receive binder.
    pub(super) fn proc_var<'n>(&self, name: &'n str) -> Cow<'n, str> {
        if self.locals.contains(name) {
            Cow::Owned(format!("loc_{name}"))
        } else {
            self.var(name)
        }
    }
}

/// A program as the C backend reads it: [`ProgramView`], with each name
/// spelled for C, and the middle end's rings.
#[derive(Clone, Copy)]
pub(super) struct CView<'a> {
    pub view: ProgramView<'a>,
    pub spelling: &'a Spelling,
    /// Each channel's ring; `None` if unbuffered.
    pub rings: &'a IdVec<ChanId, Option<Ring>>,
    /// Each channel's message; `None` unless it is a `Sync Chan<T>`.
    pub messages: &'a IdVec<ChanId, Option<Message>>,
}

impl<'a> Deref for CView<'a> {
    type Target = ProgramView<'a>;

    fn deref(&self) -> &ProgramView<'a> {
        &self.view
    }
}

impl<'a> CView<'a> {
    /// A variable of a body whose variables are `body_vars`, as C.
    pub(super) fn c_var(
        &self,
        body_vars: &'a IdVec<BodyVarId, BodyVar>,
        var: VarRef,
    ) -> Cow<'a, str> {
        match var {
            VarRef::Body(id) => self.c_body_var(&body_vars[id]),
            VarRef::Local(id) => self.spelling.var(&self.view.locals()[id].name),
            VarRef::Const(id) => Cow::Borrowed(&self.view.tenv.consts[id].name),
        }
    }

    /// A variable of a body written in `process`, as C.
    pub(super) fn c_proc_var(&self, process: ProcId, var: VarRef) -> Cow<'a, str> {
        self.c_var(&self.view.body().processes[process].body_vars, var)
    }

    /// A body variable, as C.
    pub(super) fn c_body_var(&self, var: &'a BodyVar) -> Cow<'a, str> {
        match var.kind {
            BodyVarKind::Param | BodyVarKind::Decl | BodyVarKind::Binder { .. } => {
                self.spelling.proc_var(&var.name)
            }
            BodyVarKind::Carrier | BodyVarKind::EventDecl => self.spelling.var(&var.name),
        }
    }

    /// A channel's id symbol.
    pub(super) fn c_chan(&self, chan: ChanId) -> Cow<'a, str> {
        self.spelling.symbol(&self.view.chan(chan).name)
    }

    /// A mapping's `_vaddr`, `_size` or `_paddr` symbol.
    pub(super) fn c_mapping(&self, m: &Mapping, suffix: &str) -> String {
        let name = format!("{}_{suffix}", m.name);
        self.spelling.symbol(&name).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{Idx, PdId};
    use crate::tast::env::built;
    use crate::tast::Tast;

    const FIS: &str = "const LIMIT: int = 1;
        MemoryRegion mr(0x1000);
        ProtectionDomain a(10, 5);
        ProtectionDomain b(20);
        Chan ball = a <-> b;";

    /// Program `a` with the entry points around `rest`.
    fn typed(rest: &str) -> Tast {
        let src = format!(
            "@bind(microkit.init) proc Init() {{ Skip; }}
             @bind(microkit.notified) proc Notified() {{ Skip; }}
             {rest}"
        );
        built(FIS, &[("a", &src)]).expect("builds").0
    }

    fn spelling(tast: &Tast) -> Spelling {
        Spelling::new(ProgramView::new(tast, PdId::new(0)), &ForeignModules::new())
    }

    #[test]
    fn a_free_name_is_spelled_as_written() {
        let typed = typed("x: int;");
        let s = spelling(&typed);
        assert_eq!(s.var("x"), "x");
        assert_eq!(s.symbol("ball"), "ball");
        assert_eq!(s.event("tally"), "evt_tally");
        // An event's prefix is taken for variables.
        assert_eq!(s.var("evt_tally"), "var_evt_tally");
    }

    #[test]
    fn a_name_c_or_the_unit_has_is_prefixed() {
        let typed = typed("Mapping m(mr, \"rw\");");
        let s = spelling(&typed);
        for taken in [
            "return",
            "init",
            "uint8_t",
            "LIMIT",
            "fic_x",
            "FIC_X",
            "microkit_y",
            "fi_dbg_end",
        ] {
            assert_eq!(s.var(taken), format!("var_{taken}"));
        }
        // The platform symbols keep their names; a variable gives way.
        for platform in ["ball", "irq", "m_vaddr", "m_size", "m_paddr"] {
            assert_eq!(s.var(platform), format!("var_{platform}"));
        }
        assert_eq!(s.symbol("ball"), "ball");
        assert_eq!(s.symbol("return"), "var_return");
    }

    #[test]
    fn a_process_local_named_like_a_global_is_its_own() {
        let typed = typed("count: int; n: int;");
        let s = spelling(&typed);
        assert_eq!(s.proc_var("count"), "loc_count");
        assert_eq!(s.var("count"), "count");
        assert_eq!(s.proc_var("k"), "k");
        assert_eq!(s.proc_var("return"), "var_return");
    }

    #[test]
    fn spellings_never_meet() {
        // A kept name never starts with `var_` or `loc_`, so no renamed
        // name is one.
        let typed = typed("count: int;");
        let s = spelling(&typed);
        assert_eq!(s.var("var_return"), "var_var_return");
        assert_eq!(s.var("loc_count"), "var_loc_count");
        assert_ne!(s.var("return"), s.var("var_return"));
        assert_ne!(s.proc_var("count"), s.var("loc_count"));
    }
}
