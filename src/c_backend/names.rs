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
//! - `loc_` for a process-scope local named like a global, which would
//!   otherwise be that global's `static`.
//!
//! The prefixes are taken too, so a name written `var_x` is spelled
//! `var_var_x` and never meets the spelling of `x`.
//!
//! Process-scope locals (parameters, declarations, receive binders) are one
//! file-scope `static` per name, shared across processes: a parameter reads
//! the `static` of the binder it was passed. So a local is spelled by its
//! name alone, never by its process.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Deref;

use crate::foreign::c::header::c_prim;
use crate::rast::{ChanId, IdVec, LocalId, LocalKind, MappingId, MrId, ProcId, VarRef};
use crate::tast::{Local, ProgramView, Ty};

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

/// Prefixes the unit's runtime, Microkit's API and the renaming use.
const RESERVED_PREFIXES: &[&str] = &["fic_", "FIC_", "microkit_", "seL4_", "evt_", "var_", "loc_"];

/// The names one PD's unit has taken, and the program's globals.
pub(super) struct Spelling {
    /// Names no fic name may be spelled as: [`C_RESERVED`], the constants,
    /// the imported functions.
    reserved: HashSet<String>,
    /// The platform symbols, as spelled.
    platform: HashSet<String>,
    /// The program's globals, as written.
    globals: HashSet<String>,
}

impl Spelling {
    /// The spellings for `names`'s unit.
    pub(super) fn new(names: ProgramView<'_>) -> Self {
        let mut reserved: HashSet<String> = C_RESERVED.iter().map(|&s| s.to_owned()).collect();
        reserved.extend(names.tast.consts.iter().map(|c| c.name.clone()));
        for import in names.program.imports.iter() {
            reserved.extend(import.phi.iter().map(|f| f.name.clone()));
        }
        let mut spelling = Self {
            reserved,
            platform: HashSet::new(),
            globals: names
                .program
                .globals
                .iter()
                .map(|g| g.name.clone())
                .collect(),
        };
        let mut platform = HashSet::new();
        for (chan, ch) in names.tast.chans.iter_enumerated() {
            if names.program.chans[chan].is_none() {
                continue;
            }
            platform.insert(spelling.symbol(&ch.name).into_owned());
            if let Some(region) = ch.buffer {
                let region = &names.tast.mrs[region].name;
                platform.insert(spelling.symbol(&format!("{region}_vaddr")).into_owned());
                platform.insert(spelling.symbol(&format!("{region}_size")).into_owned());
            }
        }
        if names.tast.pds[names.program.pd].irq.is_some() {
            platform.insert("irq".to_owned());
        }
        for m in names.program.mappings.iter() {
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

    /// A platform symbol: a channel's id, a mapping's or buffer region's
    /// `_vaddr`, `_size` or `_paddr`.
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

    /// A global, an event carrier or an event-body local.
    pub(super) fn var<'n>(&self, name: &'n str) -> Cow<'n, str> {
        if self.is_reserved(name) || self.platform.contains(name) {
            Cow::Owned(format!("var_{name}"))
        } else {
            Cow::Borrowed(name)
        }
    }

    /// A process parameter, declaration or receive binder.
    pub(super) fn local<'n>(&self, name: &'n str) -> Cow<'n, str> {
        if self.globals.contains(name) {
            Cow::Owned(format!("loc_{name}"))
        } else {
            self.var(name)
        }
    }
}

/// A program as the C backend reads it: [`ProgramView`], with each name
/// spelled for C.
#[derive(Clone, Copy)]
pub(super) struct CView<'a> {
    pub view: ProgramView<'a>,
    pub spelling: &'a Spelling,
}

impl<'a> Deref for CView<'a> {
    type Target = ProgramView<'a>;

    fn deref(&self) -> &ProgramView<'a> {
        &self.view
    }
}

impl<'a> CView<'a> {
    /// A variable of a body whose locals are `locals`, as C.
    pub(super) fn c_var(&self, locals: &'a IdVec<LocalId, Local>, var: VarRef) -> Cow<'a, str> {
        match var {
            VarRef::Local(id) => self.c_local(&locals[id]),
            VarRef::Global(id) => self.spelling.var(&self.view.program.globals[id].name),
            VarRef::Const(id) => Cow::Borrowed(&self.view.tast.consts[id].name),
        }
    }

    /// A variable of a body written in `process`, as C.
    pub(super) fn c_proc_var(&self, process: ProcId, var: VarRef) -> Cow<'a, str> {
        self.c_var(&self.view.program.processes[process].locals, var)
    }

    /// A local, as C.
    pub(super) fn c_local(&self, local: &'a Local) -> Cow<'a, str> {
        match local.kind {
            LocalKind::Param | LocalKind::Decl | LocalKind::Binder { .. } => {
                self.spelling.local(&local.name)
            }
            LocalKind::Carrier | LocalKind::EventDecl => self.spelling.var(&local.name),
        }
    }

    /// A channel's id symbol.
    pub(super) fn c_chan(&self, chan: ChanId) -> Cow<'a, str> {
        self.spelling.symbol(&self.view.tast.chans[chan].name)
    }

    /// A mapping's `_vaddr`, `_size` or `_paddr` symbol.
    pub(super) fn c_mapping(&self, m: MappingId, suffix: &str) -> String {
        let name = format!("{}_{suffix}", self.view.program.mappings[m].name);
        self.spelling.symbol(&name).into_owned()
    }

    /// A buffer region's `_vaddr` or `_size` symbol.
    pub(super) fn c_region(&self, mr: MrId, suffix: &str) -> String {
        let name = format!("{}_{suffix}", self.view.tast.mrs[mr].name);
        self.spelling.symbol(&name).into_owned()
    }
}

/// A type in C: an address is `uintptr_t`, an array's length its const when
/// written as one.
pub(super) fn c_ty(names: ProgramView<'_>, t: &Ty) -> String {
    match t {
        Ty::Prim(p) => c_prim(*p).to_owned(),
        Ty::Addr(_) => "uintptr_t".to_owned(),
        Ty::Struct(s) => format!("struct {}", names.struct_of(*s).name),
        // For `sizeof` and casts; a declaration uses `c_decl`.
        Ty::Array { elem, .. } => format!("{}[{}]", c_ty(names, elem), c_len(names, t)),
    }
}

/// A declarator `<type> <name>`, an array's length after the name:
/// `uint8_t buf[N]`.
pub(super) fn c_decl(names: ProgramView<'_>, t: &Ty, name: &str) -> String {
    match t {
        Ty::Array { elem, .. } => format!("{}[{}]", c_decl(names, elem, name), c_len(names, t)),
        _ => format!("{} {name}", c_ty(names, t)),
    }
}

/// An array type's length: the const it was written as, else the number.
fn c_len(names: ProgramView<'_>, t: &Ty) -> String {
    let Ty::Array { len, .. } = t else {
        unreachable!("only an array has a length");
    };
    match len.written {
        Some(c) => names.tast.consts[c].name.clone(),
        None => len.len.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rast::{Idx, ProgId};
    use crate::tast::tree::built;
    use crate::tast::Tast;

    const FIS: &str = "const LIMIT: int = 1;
        MemoryRegion mr(0x1000);
        ProtectionDomain a(10, 5);
        ProtectionDomain b(20);
        Chan ball = a <-> b;";

    /// Program `a` with the entry points around `rest`.
    fn tast(rest: &str) -> Tast {
        let src = format!(
            "@bind(microkit.init) proc Init() {{ Skip; }}
             @bind(microkit.notified) proc Notified() {{ Skip; }}
             {rest}"
        );
        built(FIS, &[("a", &src)]).expect("builds").0
    }

    fn spelling(tast: &Tast) -> Spelling {
        Spelling::new(ProgramView {
            tast,
            program: &tast.programs[ProgId::new(0)],
        })
    }

    #[test]
    fn a_free_name_is_spelled_as_written() {
        let tast = tast("x: int;");
        let s = spelling(&tast);
        assert_eq!(s.var("x"), "x");
        assert_eq!(s.symbol("ball"), "ball");
        assert_eq!(s.event("tally"), "evt_tally");
        // An event's prefix is taken for variables.
        assert_eq!(s.var("evt_tally"), "var_evt_tally");
    }

    #[test]
    fn a_name_c_or_the_unit_has_is_prefixed() {
        let tast = tast("Mapping m(mr, \"rw\");");
        let s = spelling(&tast);
        for taken in [
            "return",
            "init",
            "uint8_t",
            "LIMIT",
            "fic_x",
            "FIC_X",
            "microkit_y",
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
        let tast = tast("count: int; n: int;");
        let s = spelling(&tast);
        assert_eq!(s.local("count"), "loc_count");
        assert_eq!(s.var("count"), "count");
        assert_eq!(s.local("k"), "k");
        assert_eq!(s.local("return"), "var_return");
    }

    #[test]
    fn spellings_never_meet() {
        // A kept name never starts with `var_` or `loc_`, so no renamed
        // name is one.
        let tast = tast("count: int;");
        let s = spelling(&tast);
        assert_eq!(s.var("var_return"), "var_var_return");
        assert_eq!(s.var("loc_count"), "var_loc_count");
        assert_ne!(s.var("return"), s.var("var_return"));
        assert_ne!(s.local("count"), s.var("loc_count"));
    }
}
