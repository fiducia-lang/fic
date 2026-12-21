use std::{cell::RefCell, rc::Rc};

use crate::typ::{rtyp::Typ, scope::Scope};

pub trait Checker {
    fn infer_type(&mut self, scope: Rc<RefCell<Scope>>) -> Rc<RefCell<Typ>>;

    fn check_type(&mut self, scope: Rc<RefCell<Scope>>) -> bool;
}
