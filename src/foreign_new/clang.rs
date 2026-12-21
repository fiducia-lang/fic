use std::{cell::RefCell, path::PathBuf, rc::Rc};

use clang::{Clang, EntityKind, Index, TypeKind};

use crate::{
    foreign_new::reader::Reader,
    rtyast_new::{
        function::FunctionTy,
        structs::{StructField, StructTy},
    },
    typ::{
        rtyp,
        scope::Scope,
        typ::{ArrayTy, FloatTy, IntTy, PointerTy, Typ, UIntTy},
    },
};

#[derive(Debug)]
pub struct ClangReader {
    clang: Clang,
    directory: PathBuf,
}

impl Reader for ClangReader {
    fn initialise(directory: PathBuf) -> Self {
        let clang = Clang::new().unwrap();
        ClangReader { clang, directory }
    }
    fn read(&self, file: PathBuf, scope: Rc<RefCell<Scope>>) {
        let index = Index::new(&self.clang, false, false);
        let mut file_scope = scope.borrow_mut();
        let tu = index.parser(self.directory.join(file)).parse().unwrap();
        let types = tu
            .get_entity()
            .get_children()
            .into_iter()
            .filter(|e| e.get_kind() == EntityKind::TypedefDecl)
            .collect::<Vec<_>>();
        for typ in &types {
            let underlying_typ = typ.get_type().unwrap();
            match underlying_typ.into() {
                Typ::NamedType(name) => {
                    let underlying_typ = underlying_typ.get_canonical_type();
                    match underlying_typ.get_kind() {
                        TypeKind::Record => {
                            let rty = rtyp::Typ::Struct(StructTy {
                                fields: underlying_typ.get_fields().map_or([].into(), |fields| {
                                    fields
                                        .iter()
                                        .map(|field| StructField {
                                            name: field.get_name().unwrap(),
                                            ty: file_scope
                                                .get_type(field.get_type().unwrap().into())
                                                .unwrap(),
                                        })
                                        .collect()
                                }),
                            });
                            file_scope.insert_type(Typ::NamedType(name), rty);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        let functions = tu
            .get_entity()
            .get_children()
            .into_iter()
            .filter(|e| e.get_kind() == EntityKind::FunctionDecl)
            .collect::<Vec<_>>();
        for function in functions {
            let underlying_typ = function.get_type().unwrap();
            match underlying_typ.get_kind() {
                TypeKind::FunctionPrototype => {
                    let rty = rtyp::Typ::Function(FunctionTy {
                        ret: file_scope
                            .get_type(underlying_typ.get_result_type().unwrap().into())
                            .unwrap(),
                        args: underlying_typ
                            .get_argument_types()
                            .unwrap()
                            .iter()
                            .map(|args| file_scope.get_type(args.clone().into()).unwrap())
                            .collect(),
                    });

                    let rtyp = file_scope
                        .insert_type(Typ::NamedType(function.get_name().unwrap().into()), rty);
                    file_scope
                        .values
                        .insert(function.get_name().unwrap(), (None, rtyp));
                }
                TypeKind::FunctionNoPrototype => {
                    let rty = rtyp::Typ::Function(FunctionTy {
                        ret: file_scope
                            .get_type(underlying_typ.get_result_type().unwrap().into())
                            .unwrap(),
                        args: [].into(),
                    });

                    let rtyp = file_scope
                        .insert_type(Typ::NamedType(function.get_name().unwrap().into()), rty);
                    file_scope
                        .values
                        .insert(function.get_name().unwrap(), (None, rtyp));
                }
                _ => {}
            }
        }
    }
}

impl<'t> From<clang::Type<'t>> for Typ {
    fn from(value: clang::Type) -> Self {
        match value.get_kind() {
            TypeKind::Void => Typ::Void,
            TypeKind::Bool => Typ::Bool,
            TypeKind::CharS | TypeKind::SChar => Typ::SChar,
            TypeKind::CharU | TypeKind::UChar => Typ::UChar,

            // TODO!: THE FOLLOWING ARE PLATFORM DEPENDENT, VARY BASED ON ARCHITECTURE (AND
            // TECHNICALLY DATA MODEL (LP64 VS LLP64), BUT SEL4 SEEMS TO USE LP64), IN FUTURE, CHECK
            // CURRENT ARCHITECUTRE AND CONSULT ABI DEFINITION FOR EXACT TYPE SIZES
            // CURRENTLY USES AAPCS64 LP64 DEFINITIONS
            TypeKind::Short => Typ::Integer(IntTy::Int16),
            TypeKind::UShort => Typ::UInteger(UIntTy::UInt16),
            TypeKind::Int => Typ::Integer(IntTy::Int32),
            TypeKind::UInt => Typ::UInteger(UIntTy::UInt32),
            TypeKind::Long | TypeKind::LongLong => Typ::Integer(IntTy::Int64),
            TypeKind::ULong | TypeKind::ULongLong => Typ::UInteger(UIntTy::UInt64),
            TypeKind::Float => Typ::Float(FloatTy::Single),
            TypeKind::Double => Typ::Float(FloatTy::Double),
            TypeKind::LongDouble => Typ::Float(FloatTy::Quad),

            TypeKind::Pointer => Typ::Pointer(PointerTy {
                ty: Box::new(value.get_pointee_type().unwrap().into()),
            }),
            TypeKind::Typedef => value.get_canonical_type().into(),
            TypeKind::Record => Typ::NamedType(value.get_display_name().into()),
            TypeKind::ConstantArray => Typ::Array(ArrayTy {
                len: value.get_size().unwrap() as u64,
                ty: Box::new(value.get_element_type().unwrap().into()),
            }),
            TypeKind::Elaborated => match value.get_elaborated_type().unwrap().get_kind() {
                TypeKind::Record => Typ::NamedType(value.get_display_name().into()),
                _ => value.get_elaborated_type().unwrap().into(),
            },
            _ => panic!("Unsupported C Type! {:?}", value.get_kind()),
        }
    }
}
