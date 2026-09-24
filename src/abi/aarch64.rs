use std::rc::Rc;

use inkwell::{
    types::{AnyTypeEnum, BasicMetadataTypeEnum, VoidType},
    values::AnyValueEnum,
    AddressSpace,
};

use crate::{
    abi::abi::ABI,
    ast::{ArraySize, PrimitiveType},
    backend::llvm::{any_type_to_basic_metadata_type, LLVMContext, LLVM},
    types::types::Type,
};

pub struct Aarch64ABI {}

impl<'a> ABI<AnyTypeEnum<'a>, AnyValueEnum<'a>, LLVMContext<'a>, LLVM> for Aarch64ABI {
    fn get_backend_type(&self, context: &mut LLVMContext<'a>, typ: Type) -> AnyTypeEnum<'a> {
        match typ {
            Type::Void => AnyTypeEnum::from(context.context.void_type()),
            Type::Primitive(p) => match p {
                PrimitiveType::Int
                | PrimitiveType::Int64
                | PrimitiveType::UInt
                | PrimitiveType::UInt64 => AnyTypeEnum::from(context.context.i64_type()),
                PrimitiveType::Int8 | PrimitiveType::UInt8 | PrimitiveType::Byte => {
                    AnyTypeEnum::from(context.context.i8_type())
                }
                PrimitiveType::Int16 | PrimitiveType::UInt16 => {
                    AnyTypeEnum::from(context.context.i16_type())
                }
                PrimitiveType::Int32 | PrimitiveType::UInt32 => {
                    AnyTypeEnum::from(context.context.i32_type())
                }
                PrimitiveType::Address => {
                    AnyTypeEnum::from(context.context.ptr_type(AddressSpace::default()))
                }
                PrimitiveType::Bool => AnyTypeEnum::from(context.context.bool_type()),
            },
            Type::Function { ret, args } => {
                let ret_type: AnyTypeEnum = self.get_backend_type(context, *ret);
                let args_types: Vec<BasicMetadataTypeEnum> = args
                    .iter()
                    .map(|x| {
                        any_type_to_basic_metadata_type(self.get_backend_type(context, x.clone()))
                    })
                    .collect();
                AnyTypeEnum::from(match ret_type {
                    AnyTypeEnum::ArrayType(a) => a.fn_type(args_types.as_slice(), false),
                    AnyTypeEnum::FloatType(f) => f.fn_type(args_types.as_slice(), false),
                    AnyTypeEnum::IntType(i) => i.fn_type(args_types.as_slice(), false),
                    AnyTypeEnum::PointerType(p) => p.fn_type(args_types.as_slice(), false),
                    AnyTypeEnum::StructType(s) => s.fn_type(args_types.as_slice(), false),
                    AnyTypeEnum::VoidType(v) => v.fn_type(args_types.as_slice(), false),
                    _ => panic!("Unsupported return type!!"),
                })
            }
            Type::Array { elem, size } => match size {
                ArraySize::Lit(array_size) => {
                    let elem_type = self.get_backend_type(context, *elem);
                    AnyTypeEnum::from(match elem_type {
                        AnyTypeEnum::ArrayType(a) => a.array_type(array_size as u32),
                        AnyTypeEnum::FloatType(f) => f.array_type(array_size as u32),
                        AnyTypeEnum::IntType(i) => i.array_type(array_size as u32),
                        AnyTypeEnum::PointerType(p) => p.array_type(array_size as u32),
                        AnyTypeEnum::StructType(s) => s.array_type(array_size as u32),
                        _ => panic!("Unsupported array type!!"),
                    })
                }
                _ => panic!("Unsupported array size!!"),
            },
            Type::Struct(s) => AnyTypeEnum::from(context.context.struct_type(&[], false)),
            _ => panic!("Unsupported Type!!"),
        }
    }
}
