use std::{cell::RefCell, rc::Rc};

use crate::typ::{rtyp::Typ, scope::Scope};

pub trait Checker {
    fn check_type(&mut self, scope: &Scope) -> Rc<RefCell<Typ>>;
}
