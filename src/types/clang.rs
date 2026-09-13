use inkwell::types::{AnyType, AnyTypeEnum, FunctionType};

use crate::ast::{PrimitiveType, Type};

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
        match value.get_kind() {
            clang::TypeKind::Bool => Self::Primitive(PrimitiveType::Bool),
            clang::TypeKind::Void => Self::Struct("void".to_string()),
            _ => Self::Struct("null".to_string()),
        }
    }
}
