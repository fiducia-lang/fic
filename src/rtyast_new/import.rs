//! Value definition for imports.

use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

use crate::{
    foreign_new::{clang::ClangReader, reader::Reader},
    tyast::Import,
    typ::{
        rtyp::Typ,
        scope::{Scope, Value},
    },
};

#[derive(Debug, Clone)]
pub struct ImportValue {
    pub path: PathBuf,
    pub scope: Rc<RefCell<Scope>>,
}

// TODO: INSERT IMPORTED FUNCTIONS INTO SCOPE
pub fn build_import(
    import: &Import,
    parent: Rc<RefCell<Scope>>,
) -> (Option<Value>, Rc<RefCell<Typ>>) {
    let scope_ref = Rc::new(RefCell::new(Scope {
        values: HashMap::new(),
        typ: HashMap::new(),
        parent: Some(parent.clone()),
        clang_reader: None,
    }));
    match import.path.extension().unwrap().to_str().unwrap() {
        "h" => {
            let reader = scope_ref.borrow().get_clang_reader();
            reader.read(import.path.clone(), scope_ref.clone());
        }
        _ => {}
    };
    (
        Some(Value::Import(ImportValue {
            path: import.path.clone(),
            scope: scope_ref.clone(),
        })),
        Rc::new(RefCell::new(Typ::Import)),
    )
}
