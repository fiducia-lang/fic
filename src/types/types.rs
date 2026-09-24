use std::rc::Rc;

use crate::ast::{self, ArraySize, PrimitiveType};

#[derive(Clone)]
pub enum Type {
    /// A primitive type like `int32`, `bool`, `byte`, or `Address`.
    Primitive(PrimitiveType),
    /// A named struct type.
    Struct(String),
    /// A fixed-size array `T[N]` — `N` contiguous elements of `T`. `N` is a
    /// compile-time constant (literal or declared `const`), so `sizeof` stays
    /// statically computable (`sizeof(T[N]) = N * sizeof(T)`).
    Array {
        /// Element type.
        elem: Box<Type>,
        /// Element count.
        size: ArraySize,
    },
    Function {
        ret: Box<Type>,
        args: Rc<[Type]>,
    },
    Void,
}

impl From<ast::Type> for Type {
    fn from(value: ast::Type) -> Self {
        match value {
            ast::Type::Primitive(p) => Self::Primitive(p),
            ast::Type::Struct(s) => Self::Struct(s),
            ast::Type::Array { elem, size } => Self::Array {
                elem: Box::new((*elem).into()),
                size,
            },
        }
    }
}
