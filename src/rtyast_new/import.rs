use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

use crate::{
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
    }));
    (
        Some(Value::Import(ImportValue {
            path: import.path.clone(),
            scope: scope_ref.clone(),
        })),
        Rc::new(RefCell::new(Typ::Import)),
    )
}
