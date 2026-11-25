//! `.fi` program AST nodes: the [`Program`], its imports, memory mappings
//! and entry-point bindings.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use serde::Serialize;

use crate::tyast;
use crate::typ::rtyp::{MappingTy, Typ};
use crate::typ::scope::{ConstVal, EventValue, ImportValue, MappingValue, Scope, Value};
use crate::typ::typ::Address;

use super::event::EvtDecl;
use super::infoflow::SecurityLabel;
use super::process::ProcessDecl;

/// A parsed `.fi` program — a protection domain implementation.
///
/// Contains imports (external C/Pancake files), memory mappings, and variable declarations.
///
/// ```
/// let prog = fic::parser::parse_program(r#"import "eth.c" as eth;"#).unwrap();
/// assert_eq!(prog.imports.len(), 1);
/// ```
#[derive(Debug, Clone)]
pub struct Program {
    /// Platform entry-point bindings, resolved to the owning process as each
    /// `@bind`-annotated process is parsed; a `(platform, entry)` is bound by
    /// at most one process, the parser rejecting the second.
    pub entry_bindings: Vec<EntryBinding>,
    pub scope: Scope,
}

/// One resolved platform entry-point binding: `@bind(<platform>.<entry>)` on
/// the process at [`Self::process`] (an index into [`Program::processes`]).
#[derive(Debug, Clone, Serialize)]
pub struct EntryBinding {
    /// Platform namespace, e.g. `microkit`.
    pub platform: String,
    /// Entry point within the platform, e.g. `init` / `notified`.
    pub entry: String,
    /// Index into [`Program::processes`] of the bound process.
    pub process: usize,
}

impl From<tyast::EntryBinding> for EntryBinding {
    fn from(value: tyast::EntryBinding) -> Self {
        EntryBinding {
            platform: value.platform.clone(),
            entry: value.entry.clone(),
            process: value.process.clone(),
        }
    }
}

impl From<tyast::Program> for Program {
    fn from(value: tyast::Program) -> Self {
        let mut scope = Scope {
            values: HashMap::new(),
            typ: HashMap::new(),
            parent: None,
        };
        // TODO: INHERIT SCOPE FROM PARENT SYSTEM

        for vd in &value.vars {
            scope.values.insert(
                vd.var_name.clone(),
                (None, scope.get_type(vd.type_name.clone()).unwrap()),
            );
        }

        // TODO: FIX TYPE
        for import in &value.imports {
            scope.values.insert(
                import.alias.clone(),
                (
                    Some(Value::Const(ConstVal::Import(ImportValue {
                        path: import.path.clone(),
                    }))),
                    Rc::new(RefCell::new(Typ::Import)),
                ),
            );
        }

        for mapping in &value.mappings {
            scope.values.insert(
                mapping.name.clone(),
                (
                    Some(Value::Const(ConstVal::Mapping(MappingValue {
                        mem_region: mapping.mem_region.clone(),
                        vaddr: mapping.vaddr.clone().map(|a| a.0),
                        cached: mapping.cached,
                    }))),
                    Rc::new(RefCell::new(Typ::Mapping(MappingTy {
                        security_label: mapping.security_label.into(),
                        perms: mapping.perms.into(),
                    }))),
                ),
            );
        }

        for evt in &value.events {
            // TODO!
        }

        for process in &value.processes {
            // TODO!
        }

        Program {
            entry_bindings: value
                .entry_bindings
                .iter()
                .map(|a| a.clone().into())
                .collect(),
            scope,
        }
    }
}
