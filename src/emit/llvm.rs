use std::{collections::HashMap, ptr::null};

use inkwell::{
    builder::Builder,
    context::Context,
    module::Module,
    values::{AnyValueEnum, FunctionValue, IntValue},
    IntPredicate,
};

use crate::{
    ast::{BinaryOp, CommKind, Event, EvtDecl, Expr, ExprKind, Lit, Statement},
    fir::{Ccfg, Orchestration, Transition},
};

struct GenerateContext<'ctx> {
    pub builder: Builder<'ctx>,
    pub context: &'ctx Context,
    pub module: Module<'ctx>,
    pub functions: HashMap<String, FunctionValue<'ctx>>,
    pub current_fn: Option<FunctionValue<'ctx>>,
}

fn default(context: GenerateContext) -> AnyValueEnum {
    AnyValueEnum::from(context.context.i64_type().const_int(0, false))
}

pub trait Generatable {
    fn codegen(&self, context: &mut GenerateContext) -> AnyValueEnum;
}

impl Generatable for Orchestration {
    fn codegen(&self, context: &mut GenerateContext) -> AnyValueEnum {
        self.init.codegen(context);
        self.notified.codegen(context)
    }
}

impl Generatable for Ccfg {
    fn codegen(&self, context: &mut GenerateContext) -> AnyValueEnum {
        let void = context.context.void_type();
        let fn_type = void.fn_type(&[], false);
        let function = context.module.add_function(
            self.locations
                .iter()
                .find(|a| a.id == self.initial.unwrap())
                .unwrap()
                .name
                .as_str(),
            fn_type,
            None,
        );

        let entry = context.context.append_basic_block(function, "entry");
        context.builder.position_at_end(entry);
        context.current_fn = Some(function);
        for transition in self.transitions {
            transition.codegen(context);
        }
        AnyValueEnum::from(context.builder.build_return(None).unwrap())
    }
}

impl Generatable for Transition {
    fn codegen(&self, context: &mut GenerateContext) -> AnyValueEnum {
        if let Some(evt) = self.comp {
            match evt {
                Event::CPEvent { name, carriers } => {
                    // LLVMBuildCall
                }
                Event::CMEvent { channel, kind } => match kind {
                    CommKind::Send { expr } => {
                        let val = expr.codegen(context);
                        //LLVMBuildCall(context.builder, /* TODO */, /* TODO */, [channel, val], 2, b"microkit_notify\0".as_ptr() as *const _)
                    }
                    CommKind::Recv { var } => {
                        // assign var, pop from queue
                    }
                },
                Event::IEVENT { irq, kind } => {
                    // Treat like comm event
                }
            }
        }
    }
}

impl Generatable for EvtDecl {
    fn codegen(&self, context: &mut GenerateContext) -> AnyValueEnum {
        todo!()
    }
}

impl Generatable for Statement {
    fn codegen(&self, context: &mut GenerateContext) -> AnyValueEnum {
        todo!();
        match *self {
            Statement::Assign(a) => default(context),
            Statement::Call(c) => default(context),
            Statement::Decl(v) => default(context),
        }
    }
}

impl Generatable for Expr {
    fn codegen(&self, context: &mut GenerateContext) -> AnyValueEnum {
        unsafe {
            match self.kind {
                ExprKind::Binary { op, lhs, rhs } => {
                    let lhs_val = lhs.codegen(context);
                    let rhs_val = rhs.codegen(context);

                    match op {
                        BinaryOp::BitXor => {
                            context.builder.build_xor(lhs_val, rhs_val, "xor").unwrap()
                        }
                        BinaryOp::Ge => {
                            // TODO: USE SIGNED VS UNSIGNED BASED ON TYPE
                            context
                                .builder
                                .build_int_compare(IntPredicate::UGE, lhs_val, rhs_val, "ge")
                                .unwrap()
                        }
                        BinaryOp::Shr => context
                            .builder
                            .build_right_shift(lhs_val, rhs_val, false, "shr")
                            .unwrap(),
                        BinaryOp::BitOr => {
                            context.builder.build_or(lhs_val, rhs_val, "or").unwrap()
                        }
                        BinaryOp::Gt => {
                            // TODO: USE SIGNED VS UNSIGNED BASED ON TYPE

                            context
                                .builder
                                .build_int_compare(IntPredicate::UGT, lhs_val, rhs_val, "gt")
                                .unwrap()
                        }
                        BinaryOp::BitAnd => {
                            context.builder.build_and(lhs_val, rhs_val, "and").unwrap()
                        }
                        BinaryOp::Lt => {
                            // TODO: USE SIGNED VS UNSIGNED BASED ON TYPE

                            context
                                .builder
                                .build_int_compare(IntPredicate::ULT, lhs_val, rhs_val, "lt")
                                .unwrap()
                        }
                        BinaryOp::Shl => context
                            .builder
                            .build_left_shift(lhs_val, rhs_val, "shl")
                            .unwrap(),
                        BinaryOp::Ne => context
                            .builder
                            .build_int_compare(IntPredicate::NE, lhs_val, rhs_val, "ne")
                            .unwrap(),
                        BinaryOp::Div => {
                            // TODO: USE TYPE TO DETERMINE DIV TYPE
                            context
                                .builder
                                .build_int_unsigned_div(lhs_val, rhs_val, "udiv")
                                .unwrap()
                        }
                        BinaryOp::Eq => context
                            .builder
                            .build_int_compare(IntPredicate::EQ, lhs_val, rhs_val, "eq")
                            .unwrap(),
                        BinaryOp::Mul => context
                            .builder
                            .build_int_mul(lhs_val, rhs_val, "imul")
                            .unwrap(),
                        BinaryOp::Le => {
                            // TODO: USE SIGNED VS UNSIGNED BASED ON TYPE
                            context
                                .builder
                                .build_int_compare(IntPredicate::ULE, lhs_val, rhs_val, "le")
                                .unwrap()
                        }
                        BinaryOp::Mod => context
                            .builder
                            .build_int_unsigned_rem(lhs_val, rhs_val, "urem")
                            .unwrap(),
                        BinaryOp::Sub => context
                            .builder
                            .build_int_sub(lhs_val, rhs_val, "isub")
                            .unwrap(),
                        BinaryOp::Add => context
                            .builder
                            .build_int_add(lhs_val, rhs_val, "iadd")
                            .unwrap(),
                        BinaryOp::And => default(context),
                        BinaryOp::Or => default(context),
                    }
                }
                ExprKind::Call(c) => default(context),
                ExprKind::Unary { op, operand } => default(context),
                ExprKind::Var(var) => default(context),
                ExprKind::Sizeof(t) => default(context),
                ExprKind::Lit(lit) => AnyValueEnum::from(match lit {
                    Lit::Hex(val) => context.context.i64_type().const_int(val, false),
                    Lit::Bool(val) => context.context.bool_type().const_int(val.into(), false),
                    Lit::Int(val) => context.context.i64_type().const_int(val as u64, false),
                }),
                ExprKind::Field { expr, field } => default(context),
            }
        }
    }
}
