use std::{collections::HashMap, ptr::null};

use clang::{Clang, EntityKind, Index, TypeKind};
use inkwell::{
    builder::Builder,
    context::Context,
    module::{Linkage, Module},
    types::{AnyTypeEnum, BasicMetadataTypeEnum},
    values::{
        AnyValueEnum, BasicMetadataValueEnum, BasicValueEnum, FunctionValue, IntValue, ValueKind,
    },
    IntPredicate,
};

use crate::{
    abi::{aarch64::Aarch64ABI, abi::ABI},
    ast::{
        BinaryOp, CExpr, CommKind, Event, EvtDecl, Expr, ExprKind, Lit, PdProgram, Statement,
        UnaryOp,
    },
    backend::backend::{Backend, BackendContext, BackendType, BackendValue, Generatable},
    fir::{Ccfg, Orchestration, Transition},
    types::types::Type,
};

pub struct LLVMContext<'ctx> {
    pub builder: Builder<'ctx>,
    pub context: &'ctx Context,
    pub module: Module<'ctx>,
    pub functions: HashMap<String, FunctionValue<'ctx>>,
    pub current_fn: Option<FunctionValue<'ctx>>,
    pub current_pd: &'ctx PdProgram,
    pub cfunctions: HashMap<String, FunctionValue<'ctx>>,
}

pub struct LLVM {}

impl<'a> BackendContext for LLVMContext<'a> {}
impl<'a> BackendType for AnyTypeEnum<'a> {}
impl<'a> BackendValue for AnyValueEnum<'a> {}
impl<'a> Backend<AnyTypeEnum<'a>, AnyValueEnum<'a>, LLVMContext<'a>> for LLVM {}

fn default<'a>(context: &mut LLVMContext<'a>) -> AnyValueEnum<'a> {
    AnyValueEnum::from(context.context.i64_type().const_int(0, false))
}

pub fn any_type_to_basic_metadata_type<'a>(typ: AnyTypeEnum<'a>) -> BasicMetadataTypeEnum<'a> {
    match typ {
        AnyTypeEnum::ArrayType(a) => BasicMetadataTypeEnum::from(a),
        AnyTypeEnum::FloatType(f) => BasicMetadataTypeEnum::from(f),
        AnyTypeEnum::IntType(i) => BasicMetadataTypeEnum::from(i),
        AnyTypeEnum::PointerType(p) => BasicMetadataTypeEnum::from(p),
        AnyTypeEnum::StructType(s) => BasicMetadataTypeEnum::from(s),
        _ => panic!("Unsupported Type!!"),
    }
}

pub fn any_value_to_basic_metadata_value<'a>(typ: AnyValueEnum<'a>) -> BasicMetadataValueEnum<'a> {
    match typ {
        AnyValueEnum::ArrayValue(a) => BasicMetadataValueEnum::from(a),
        AnyValueEnum::FloatValue(f) => BasicMetadataValueEnum::from(f),
        AnyValueEnum::IntValue(i) => BasicMetadataValueEnum::from(i),
        AnyValueEnum::PointerValue(p) => BasicMetadataValueEnum::from(p),
        AnyValueEnum::StructValue(s) => BasicMetadataValueEnum::from(s),
        _ => panic!("Unsupported Value!!"),
    }
}

impl<'a> Generatable<AnyTypeEnum<'a>, AnyValueEnum<'a>, LLVMContext<'a>, LLVM> for Orchestration {
    fn codegen(&self, context: &mut LLVMContext<'a>) -> AnyValueEnum<'a> {
        for import in &context.current_pd.program.imports {
            match import {
                crate::ast::Import::CHeader { path, alias } => {
                    let clang = Clang::new().unwrap();
                    let index = Index::new(&clang, false, false);
                    let tu = index.parser(path).parse().unwrap();
                    let functions = tu
                        .get_entity()
                        .get_children()
                        .into_iter()
                        .filter(|e| e.get_kind() == EntityKind::FunctionDecl)
                        .collect::<Vec<_>>();
                    for function in &functions {
                        println!(
                            "function: {}: {}\n  children:",
                            function.get_name().unwrap(),
                            function.get_type().unwrap().get_display_name()
                        );
                        function
                            .get_children()
                            .iter()
                            .map(|a| println!("    {}", a.get_name().unwrap()));

                        let typ: Type = function.get_type().unwrap().into();
                        let abi = Aarch64ABI {};
                        let fn_type = abi.get_backend_type(context, typ).into_function_type();

                        let func = context.module.add_function(
                            function.get_name().unwrap().as_str(),
                            fn_type,
                            None,
                        );
                        context
                            .cfunctions
                            .insert(function.get_name().unwrap(), func);
                    }
                }
                _ => {}
            }
        }
        self.init.codegen(context);
        self.notified.codegen(context)
    }
}

impl<'a> Generatable<AnyTypeEnum<'a>, AnyValueEnum<'a>, LLVMContext<'a>, LLVM> for Ccfg {
    fn codegen(&self, context: &mut LLVMContext<'a>) -> AnyValueEnum<'a> {
        let void = context.context.void_type();
        let fn_type = void.fn_type(&[], false);

        for evtdecl in &context.current_pd.program.events {
            let func = context
                .module
                .add_function(evtdecl.name.as_str(), fn_type, None);
            context.functions.insert(evtdecl.name.clone(), func);
        }

        for evtdecl in &context.current_pd.program.events {
            evtdecl.codegen(context);
        }
        let name = self
            .locations
            .iter()
            .find(|a| a.id == self.initial.unwrap())
            .unwrap()
            .name
            .as_str();
        // TODO: TEMPORARY
        let name = if name == "Init" {
            "init"
        } else if name == "Notified" {
            "notified"
        } else {
            name
        };

        let function = context.module.add_function(name, fn_type, None);

        let entry = context.context.append_basic_block(function, "entry");
        context.builder.position_at_end(entry);
        context.current_fn = Some(function);
        for transition in &self.transitions {
            transition.codegen(context);
        }
        AnyValueEnum::from(context.builder.build_return(None).unwrap())
    }
}

impl<'a> Generatable<AnyTypeEnum<'a>, AnyValueEnum<'a>, LLVMContext<'a>, LLVM> for Transition {
    fn codegen(&self, context: &mut LLVMContext<'a>) -> AnyValueEnum<'a> {
        if let Some(evt) = &self.comp {
            match evt {
                Event::CPEvent { name, carriers } => {
                    if let Some(guard) = &self.guard {
                        let cond_val = guard.codegen(context);
                        let cond_bool = context
                            .builder
                            .build_int_truncate(
                                cond_val.into_int_value(),
                                context.context.bool_type(),
                                "cond",
                            )
                            .unwrap();
                        let then_bb = context
                            .context
                            .append_basic_block(context.current_fn.unwrap(), "then");
                        let cont_bb = context
                            .context
                            .append_basic_block(context.current_fn.unwrap(), "cont");
                        context
                            .builder
                            .build_conditional_branch(cond_bool, then_bb, cont_bb);
                        context.builder.position_at_end(then_bb);

                        let function = context.functions.get(name).cloned().unwrap();
                        let call = context
                            .builder
                            .build_call(function, &[], "call")
                            .unwrap()
                            .try_as_basic_value()
                            .unwrap_instruction();

                        let branch = context.builder.build_unconditional_branch(cont_bb).unwrap();
                        context.builder.position_at_end(cont_bb);
                        AnyValueEnum::from(branch)
                    } else {
                        let function = context.functions.get(name).cloned().unwrap();
                        let call = context
                            .builder
                            .build_call(function, &[], "call")
                            .unwrap()
                            .try_as_basic_value()
                            .unwrap_instruction();
                        AnyValueEnum::from(call)
                    }
                    // LLVMBuildCall
                }
                Event::CMEvent { channel, kind } => default(context), /*match kind {
                CommKind::Send { expr } => {
                let val = expr.codegen(context);
                //LLVMBuildCall(context.builder, /* TODO */, /* TODO */, [channel, val], 2, b"microkit_notify\0".as_ptr() as *const _)
                }
                CommKind::Recv { var } => {
                // assign var, pop from queue
                }
                },*/
                Event::IEVENT { irq, kind } => {
                    // Treat like comm event
                    default(context)
                }
            }
        } else {
            default(context)
        }
    }
}

impl<'a> Generatable<AnyTypeEnum<'a>, AnyValueEnum<'a>, LLVMContext<'a>, LLVM> for EvtDecl {
    fn codegen(&self, context: &mut LLVMContext<'a>) -> AnyValueEnum<'a> {
        let function = context.functions.get(&self.name).cloned().unwrap();
        let entry = context.context.append_basic_block(function, "entry");
        context.builder.position_at_end(entry);
        context.current_fn = Some(function);
        for stmt in &self.body {
            stmt.codegen(context);
        }
        AnyValueEnum::from(context.builder.build_return(None).unwrap())
    }
}

impl<'a> Generatable<AnyTypeEnum<'a>, AnyValueEnum<'a>, LLVMContext<'a>, LLVM> for Statement {
    fn codegen(&self, context: &mut LLVMContext<'a>) -> AnyValueEnum<'a> {
        match self {
            Statement::Assign(a) => a.rhs.codegen(context),
            Statement::Call(c) => c.codegen(context),
            Statement::Decl(v) => default(context),
        }
    }
}

impl<'a> Generatable<AnyTypeEnum<'a>, AnyValueEnum<'a>, LLVMContext<'a>, LLVM> for CExpr {
    fn codegen(&self, context: &mut LLVMContext<'a>) -> AnyValueEnum<'a> {
        if let Some(function) = context.cfunctions.get(&self.fn_name).cloned() {
            let args: Vec<_> = self
                .args
                .iter()
                .map(|x| any_value_to_basic_metadata_value(x.codegen(context)))
                .collect();
            match context
                .builder
                .build_call(function.clone(), args.as_slice(), "call")
                .unwrap()
                .try_as_basic_value()
            {
                ValueKind::Basic(basic_value) => match basic_value {
                    BasicValueEnum::ArrayValue(a) => AnyValueEnum::from(a),
                    BasicValueEnum::PointerValue(a) => AnyValueEnum::from(a),
                    BasicValueEnum::IntValue(a) => AnyValueEnum::from(a),
                    BasicValueEnum::ScalableVectorValue(a) => AnyValueEnum::from(a),
                    BasicValueEnum::StructValue(a) => AnyValueEnum::from(a),
                    BasicValueEnum::FloatValue(a) => AnyValueEnum::from(a),
                    BasicValueEnum::VectorValue(a) => AnyValueEnum::from(a),
                },
                ValueKind::Instruction(instruction) => AnyValueEnum::from(instruction),
            }
        } else {
            default(context)
        }
    }
}

impl<'a> Generatable<AnyTypeEnum<'a>, AnyValueEnum<'a>, LLVMContext<'a>, LLVM> for Expr {
    fn codegen(&self, context: &mut LLVMContext<'a>) -> AnyValueEnum<'a> {
        unsafe {
            match &self.kind {
                ExprKind::Binary { op, lhs, rhs } => {
                    let lhs_val = lhs.codegen(context);
                    let rhs_val = rhs.codegen(context);

                    AnyValueEnum::from(match op {
                        BinaryOp::BitXor => context
                            .builder
                            .build_xor(lhs_val.into_int_value(), rhs_val.into_int_value(), "xor")
                            .unwrap(),
                        BinaryOp::Ge => {
                            // TODO: USE SIGNED VS UNSIGNED BASED ON TYPE
                            context
                                .builder
                                .build_int_compare(
                                    IntPredicate::UGE,
                                    lhs_val.into_int_value(),
                                    rhs_val.into_int_value(),
                                    "ge",
                                )
                                .unwrap()
                        }
                        BinaryOp::Shr => context
                            .builder
                            .build_right_shift(
                                lhs_val.into_int_value(),
                                rhs_val.into_int_value(),
                                false,
                                "shr",
                            )
                            .unwrap(),
                        BinaryOp::BitOr => context
                            .builder
                            .build_or(lhs_val.into_int_value(), rhs_val.into_int_value(), "or")
                            .unwrap(),
                        BinaryOp::Gt => {
                            // TODO: USE SIGNED VS UNSIGNED BASED ON TYPE

                            context
                                .builder
                                .build_int_compare(
                                    IntPredicate::UGT,
                                    lhs_val.into_int_value(),
                                    rhs_val.into_int_value(),
                                    "gt",
                                )
                                .unwrap()
                        }
                        BinaryOp::BitAnd => context
                            .builder
                            .build_and(lhs_val.into_int_value(), rhs_val.into_int_value(), "and")
                            .unwrap(),
                        BinaryOp::Lt => {
                            // TODO: USE SIGNED VS UNSIGNED BASED ON TYPE

                            context
                                .builder
                                .build_int_compare(
                                    IntPredicate::ULT,
                                    lhs_val.into_int_value(),
                                    rhs_val.into_int_value(),
                                    "lt",
                                )
                                .unwrap()
                        }
                        BinaryOp::Shl => context
                            .builder
                            .build_left_shift(
                                lhs_val.into_int_value(),
                                rhs_val.into_int_value(),
                                "shl",
                            )
                            .unwrap(),
                        BinaryOp::Ne => context
                            .builder
                            .build_int_compare(
                                IntPredicate::NE,
                                lhs_val.into_int_value(),
                                rhs_val.into_int_value(),
                                "ne",
                            )
                            .unwrap(),
                        BinaryOp::Div => {
                            // TODO: USE TYPE TO DETERMINE DIV TYPE
                            context
                                .builder
                                .build_int_unsigned_div(
                                    lhs_val.into_int_value(),
                                    rhs_val.into_int_value(),
                                    "udiv",
                                )
                                .unwrap()
                        }
                        BinaryOp::Eq => context
                            .builder
                            .build_int_compare(
                                IntPredicate::EQ,
                                lhs_val.into_int_value(),
                                rhs_val.into_int_value(),
                                "eq",
                            )
                            .unwrap(),
                        BinaryOp::Mul => context
                            .builder
                            .build_int_mul(
                                lhs_val.into_int_value(),
                                rhs_val.into_int_value(),
                                "imul",
                            )
                            .unwrap(),
                        BinaryOp::Le => {
                            // TODO: USE SIGNED VS UNSIGNED BASED ON TYPE
                            context
                                .builder
                                .build_int_compare(
                                    IntPredicate::ULE,
                                    lhs_val.into_int_value(),
                                    rhs_val.into_int_value(),
                                    "le",
                                )
                                .unwrap()
                        }
                        BinaryOp::Mod => context
                            .builder
                            .build_int_unsigned_rem(
                                lhs_val.into_int_value(),
                                rhs_val.into_int_value(),
                                "urem",
                            )
                            .unwrap(),
                        BinaryOp::Sub => context
                            .builder
                            .build_int_sub(
                                lhs_val.into_int_value(),
                                rhs_val.into_int_value(),
                                "isub",
                            )
                            .unwrap(),
                        BinaryOp::Add => context
                            .builder
                            .build_int_add(
                                lhs_val.into_int_value(),
                                rhs_val.into_int_value(),
                                "iadd",
                            )
                            .unwrap(),
                        BinaryOp::And => context
                            .builder
                            .build_and(lhs_val.into_int_value(), rhs_val.into_int_value(), "and")
                            .unwrap(),

                        BinaryOp::Or => context.context.i64_type().const_int(1, false),
                    })
                }
                ExprKind::Call(c) => c.codegen(context),
                ExprKind::Unary { op, operand } => {
                    let expr = operand.codegen(context);
                    match op {
                        UnaryOp::Neg => AnyValueEnum::from(
                            context
                                .builder
                                .build_int_sub(
                                    context.context.i64_type().const_int(0, false),
                                    expr.into_int_value(),
                                    "neg",
                                )
                                .unwrap(),
                        ),
                        _ => AnyValueEnum::from(
                            context
                                .builder
                                .build_not(expr.into_int_value(), "not")
                                .unwrap(),
                        ),
                    }
                }
                ExprKind::Var(var) => default(context),
                ExprKind::Sizeof(t) => default(context),
                ExprKind::Lit(lit) => AnyValueEnum::from(match lit {
                    Lit::Hex(val) => context.context.i64_type().const_int(*val, false),
                    Lit::Bool(val) => context.context.bool_type().const_int((*val).into(), false),
                    Lit::Int(val) => context.context.i64_type().const_int(*val as u64, false),
                }),
                ExprKind::Field { expr, field } => default(context),
            }
        }
    }
}
