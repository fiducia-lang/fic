//! Type definitions for structs.

use std::{cell::RefCell, rc::Rc};

use crate::typ::rtyp::Typ;

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct StructField {
    pub name: String,
    pub ty: Rc<RefCell<Typ>>,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct StructTy {
    pub fields: Rc<[StructField]>,
}
