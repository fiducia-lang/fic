//! Function type definitions

use std::{cell::RefCell, rc::Rc};

use crate::typ::rtyp::Typ;

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct FunctionTy {
    pub ret: Rc<RefCell<Typ>>,
    pub args: Rc<[Rc<RefCell<Typ>>]>,
}
