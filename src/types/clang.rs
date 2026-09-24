use std::rc::Rc;

use clang::TypeKind;
use inkwell::types::{AnyType, AnyTypeEnum, FunctionType};

use crate::{
    ast::{ArraySize, PrimitiveType},
    types::types::Type,
};

/*impl From<clang::Type> for FunctionType {
    fn from(value: clang::Type) -> Self {
        let ret_type: AnyTypeEnum = value.get_result_type().unwrap().into();
        match ret_type {
            AnyTypeEnum::ArrayType(typ) => typ.fn_type(&[], false),
            AnyTypeEnum::FloatType(typ) => typ.fn_type(&[], false),
            AnyTypeEnum::FunctionType(typ) => typ,
            AnyTypeEnum::IntType(typ) => typ.fn_type(&[], false),
            AnyTypeEnum::PointerType(typ) => typ.fn_type(&[], false),
            AnyTypeEnum::ScalableVectorType(typ) => typ.fn_type(&[], false),
            AnyTypeEnum::StructType(typ) => typ.fn_type(&[], false),
            AnyTypeEnum::VectorType(typ) => typ.fn_type(&[], false),
            AnyTypeEnum::VoidType(typ) => typ.fn_type(&[], false),
        }
    }
}*/

impl<'tu> From<clang::Type<'tu>> for Type {
    fn from(value: clang::Type<'tu>) -> Self {
        match value.get_canonical_type().get_kind() {
            TypeKind::Void => Self::Void,
            TypeKind::Bool => Self::Primitive(PrimitiveType::Bool),
            TypeKind::CharS | TypeKind::SChar => Self::Primitive(PrimitiveType::Int8),
            TypeKind::CharU | TypeKind::UChar => Self::Primitive(PrimitiveType::UInt8),
            TypeKind::Char16 => Self::Primitive(PrimitiveType::UInt16),
            TypeKind::Char32 => Self::Primitive(PrimitiveType::UInt32),
            TypeKind::Short => Self::Primitive(PrimitiveType::Int16),
            TypeKind::UShort => Self::Primitive(PrimitiveType::UInt16),
            TypeKind::Int => Self::Primitive(PrimitiveType::Int32),
            TypeKind::UInt => Self::Primitive(PrimitiveType::UInt32),
            TypeKind::Long => Self::Primitive(PrimitiveType::Int),
            TypeKind::ULong => Self::Primitive(PrimitiveType::UInt),
            TypeKind::LongLong => Self::Primitive(PrimitiveType::Int64),
            TypeKind::ULongLong => Self::Primitive(PrimitiveType::UInt64),
            TypeKind::Record => Self::Struct(value.get_display_name()),
            TypeKind::Typedef => value.get_canonical_type().into(),
            TypeKind::FunctionPrototype => {
                let args: Vec<Type> = value
                    .get_argument_types()
                    .unwrap()
                    .iter()
                    .map(|x| x.clone().into())
                    .collect();
                Self::Function {
                    ret: Box::new(value.get_result_type().unwrap().into()),
                    args: Rc::from(args.as_slice()),
                }
            }
            TypeKind::FunctionNoPrototype => Self::Function {
                ret: Box::new(value.get_result_type().unwrap().into()),
                args: Rc::from(vec![]),
            },
            TypeKind::Pointer => Self::Primitive(PrimitiveType::Address),
            TypeKind::ConstantArray => Self::Array {
                elem: Box::new(value.get_element_type().unwrap().into()),
                size: ArraySize::Lit(value.get_size().unwrap() as u64),
            },
            TypeKind::Record => Self::Struct(value.get_display_name()),

            _ => panic!("Incompatible Type!!"),
        }
    }
}
