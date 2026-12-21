//! Type definitions for builtin types and their values, such as integers, arrays, const values, etc.

use std::{cell::RefCell, rc::Rc};

use crate::typ::{rtyp::Typ, typ};

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum IntTy {
    Int64,
    Int32,
    Int16,
    Int8,
}

impl From<typ::IntTy> for IntTy {
    fn from(value: typ::IntTy) -> Self {
        match value {
            typ::IntTy::Int64 => IntTy::Int64,
            typ::IntTy::Int32 => IntTy::Int32,
            typ::IntTy::Int16 => IntTy::Int16,
            typ::IntTy::Int8 => IntTy::Int8,
        }
    }
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum UIntTy {
    UInt64,
    UInt32,
    UInt16,
    UInt8,
}

impl From<typ::UIntTy> for UIntTy {
    fn from(value: typ::UIntTy) -> Self {
        match value {
            typ::UIntTy::UInt64 => UIntTy::UInt64,
            typ::UIntTy::UInt32 => UIntTy::UInt32,
            typ::UIntTy::UInt16 => UIntTy::UInt16,
            typ::UIntTy::UInt8 => UIntTy::UInt8,
        }
    }
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum FloatTy {
    Single,
    Double,
    Quad,
}

impl From<typ::FloatTy> for FloatTy {
    fn from(value: typ::FloatTy) -> Self {
        match value {
            typ::FloatTy::Single => FloatTy::Single,
            typ::FloatTy::Double => FloatTy::Double,
            typ::FloatTy::Quad => FloatTy::Quad,
        }
    }
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct ArrayTy {
    pub len: u64,
    pub ty: Rc<RefCell<Typ>>,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct PointerTy {
    pub ty: Rc<RefCell<Typ>>,
}

#[derive(Debug, Clone)]
pub enum ConstVal {
    Lit,
}

#[derive(Debug, Clone)]
pub struct ArgumentValue {
    pub arg_number: u64,
}
