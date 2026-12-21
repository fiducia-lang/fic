use std::rc::Rc;

use crate::ast;

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum IntTy {
    Int64,
    Int32,
    Int16,
    Int8,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum UIntTy {
    UInt64,
    UInt32,
    UInt16,
    UInt8,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum FloatTy {
    Single,
    Double,
    Quad,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub struct ArrayTy {
    pub len: u64,
    pub ty: Box<Typ>,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub struct PointerTy {
    pub ty: Box<Typ>,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum Typ {
    Void,
    Bool,
    SChar,
    UChar,
    UInteger(UIntTy),
    Integer(IntTy),
    Float(FloatTy),
    Array(ArrayTy),
    Pointer(PointerTy),
    NamedType(Rc<str>),
    Unknown(InferTy),
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum InferTy {
    Integer,
    Float,
    Unknown,
}

impl From<ast::Type> for Typ {
    fn from(value: ast::Type) -> Self {
        match value {
            ast::Type::Primitive(p) => match p {
                ast::PrimitiveType::Int | ast::PrimitiveType::UInt => {
                    Typ::Unknown(InferTy::Integer)
                }
                ast::PrimitiveType::Int8 => Typ::Integer(IntTy::Int8),
                ast::PrimitiveType::Int16 => Typ::Integer(IntTy::Int16),
                ast::PrimitiveType::Int32 => Typ::Integer(IntTy::Int32),
                ast::PrimitiveType::Int64 => Typ::Integer(IntTy::Int64),
                ast::PrimitiveType::UInt8 => Typ::UInteger(UIntTy::UInt8),
                ast::PrimitiveType::UInt16 => Typ::UInteger(UIntTy::UInt16),
                ast::PrimitiveType::UInt32 => Typ::UInteger(UIntTy::UInt32),
                ast::PrimitiveType::UInt64 => Typ::UInteger(UIntTy::UInt64),
                ast::PrimitiveType::Bool => Typ::Bool,
                ast::PrimitiveType::Byte => Typ::UChar, // TBD!
                ast::PrimitiveType::Address => Typ::Pointer(PointerTy {
                    ty: Box::new(Typ::Void),
                }),
            },
            ast::Type::Struct(s) => Typ::NamedType(s.into()),
            ast::Type::Array { elem, size } => Typ::Array(ArrayTy {
                ty: Box::new((*elem).into()),
                len: match size {
                    ast::ArraySize::Named(_) => panic!("Cannot have named array sizes!!!"),
                    ast::ArraySize::Lit(s) => s,
                },
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Address(pub u64);

impl From<ast::Address> for Address {
    fn from(value: ast::Address) -> Self {
        Address(value.value())
    }
}

#[derive(Clone)]
pub struct FunctionTy {
    pub ret: Box<Typ>,
    pub args: Box<[Typ]>,
}

#[derive(Clone, Debug)]
pub struct StructField {
    pub name: Rc<str>,
    pub ty: Box<Typ>,
}

#[derive(Clone, Debug)]
pub struct StructTy {
    pub fields: Rc<[StructField]>,
}
