//! Expressions (`Expression`, parser.y:1087): the operators, assignment as an
//! expression, `++`/`--` and the comma list.

use std::fmt;

use super::join;

/// Unary operators of the printed subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    /// Boolean negation `!`.
    Not,
    /// Arithmetic negation `-`.
    Neg,
    /// Unary plus `+`.
    Plus,
}

impl fmt::Display for UnOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UnOp::Not => "!",
            UnOp::Neg => "-",
            UnOp::Plus => "+",
        })
    }
}

/// Binary operators (`BinaryOp` in UTAP's grammar).
#[allow(missing_docs)] // named after the operators they print
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Min,
    Max,
    Imply,
}

impl fmt::Display for BinOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::Min => "<?",
            BinOp::Max => ">?",
            BinOp::Imply => "imply",
        })
    }
}

/// The operator of an assignment expression (`AssignOp`).
#[allow(missing_docs)] // named after the operators they print
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl fmt::Display for AssignOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AssignOp::Assign => "=",
            AssignOp::Add => "+=",
            AssignOp::Sub => "-=",
            AssignOp::Mul => "*=",
            AssignOp::Div => "/=",
            AssignOp::Mod => "%=",
            AssignOp::BitAnd => "&=",
            AssignOp::BitOr => "|=",
            AssignOp::BitXor => "^=",
            AssignOp::Shl => "<<=",
            AssignOp::Shr => ">>=",
        })
    }
}

/// `++` or `--`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// `++`.
    Inc,
    /// `--`.
    Dec,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Step::Inc => "++",
            Step::Dec => "--",
        })
    }
}

/// An expression: what a declaration, a function body or a transition label
/// is built from.
///
/// Compound forms print fully parenthesised. UPPAAL's precedence table is not
/// C's — `T_MIN`/`T_MAX` and the bit operators sit in places a reader does not
/// expect — so the printer never relies on it.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// An integer literal.
    Int(i128),
    /// A floating-point literal.
    Double(f64),
    /// `true` / `false`.
    Bool(bool),
    /// A bare identifier.
    Ident(String),
    /// `op operand`.
    Unary {
        /// The operator.
        op: UnOp,
        /// The operand.
        operand: Box<Expr>,
    },
    /// `lhs op rhs`.
    Binary {
        /// The operator.
        op: BinOp,
        /// Left operand.
        lhs: Box<Expr>,
        /// Right operand.
        rhs: Box<Expr>,
    },
    /// `cond ? then : els`.
    Ternary {
        /// The condition.
        cond: Box<Expr>,
        /// Value when the condition holds.
        then: Box<Expr>,
        /// Value otherwise.
        els: Box<Expr>,
    },
    /// `f(a, b)`.
    Call {
        /// The function name.
        name: String,
        /// The arguments, in order.
        args: Vec<Expr>,
    },
    /// `base[index]`.
    Index {
        /// The indexed expression.
        base: Box<Expr>,
        /// The index.
        index: Box<Expr>,
    },
    /// `base.name`.
    Field {
        /// The struct-valued expression.
        base: Box<Expr>,
        /// The field name.
        name: String,
    },
    /// `lhs op rhs`: an assignment is an expression in UTAP, as in C.
    Assign {
        /// The assigned location.
        lhs: Box<Expr>,
        /// The operator.
        op: AssignOp,
        /// The assigned value.
        rhs: Box<Expr>,
    },
    /// `++x`, `x++`, `--x` or `x--`.
    Step {
        /// Increment or decrement.
        step: Step,
        /// `++x` rather than `x++`.
        prefix: bool,
        /// The stepped location.
        operand: Box<Expr>,
    },
    /// `a, b, c`: the comma list (`ExprList`), as an update label is.
    Comma(Vec<Expr>),
    /// Pre-rendered UPPAAL text, spliced in as written.
    ///
    /// The escape hatch for what the enum cannot hold: one of the
    /// placeholder comments the lowering emits where a foreign call has no
    /// usable contract (`/* io.f() */ 0`). Everything that *can* be
    /// structured should be.
    Verbatim(String),
}

impl Expr {
    /// An identifier expression.
    pub fn ident(name: impl Into<String>) -> Self {
        Expr::Ident(name.into())
    }

    /// `lhs op rhs`.
    pub fn binary(op: BinOp, lhs: Expr, rhs: Expr) -> Self {
        Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    /// `op operand`.
    pub fn unary(op: UnOp, operand: Expr) -> Self {
        Expr::Unary {
            op,
            operand: Box::new(operand),
        }
    }

    /// `lhs op rhs`, an assignment.
    pub fn assign(lhs: Expr, op: AssignOp, rhs: Expr) -> Self {
        Expr::Assign {
            lhs: Box::new(lhs),
            op,
            rhs: Box::new(rhs),
        }
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::Int(n) => write!(f, "{n}"),
            Expr::Double(x) => write!(f, "{x}"),
            Expr::Bool(b) => write!(f, "{b}"),
            Expr::Ident(name) => f.write_str(name),
            Expr::Unary { op, operand } => write!(f, "{op}({operand})"),
            Expr::Binary { op, lhs, rhs } => write!(f, "({lhs}) {op} ({rhs})"),
            Expr::Ternary { cond, then, els } => write!(f, "({cond}) ? ({then}) : ({els})"),
            Expr::Call { name, args } => {
                write!(f, "{name}(")?;
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    // A comma list as one argument, not several.
                    match arg {
                        Expr::Comma(_) => write!(f, "({arg})")?,
                        _ => write!(f, "{arg}")?,
                    }
                }
                f.write_str(")")
            }
            Expr::Index { base, index } => write!(f, "{base}[{index}]"),
            Expr::Field { base, name } => write!(f, "({base}).{name}"),
            Expr::Assign { lhs, op, rhs } => write!(f, "{lhs} {op} {rhs}"),
            Expr::Step {
                step,
                prefix: true,
                operand,
            } => write!(f, "{step}{operand}"),
            Expr::Step {
                step,
                prefix: false,
                operand,
            } => write!(f, "{operand}{step}"),
            Expr::Comma(items) => f.write_str(&join(items, ", ")),
            Expr::Verbatim(text) => f.write_str(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::uppaal::xta::*;

    fn x() -> Expr {
        Expr::ident("x")
    }

    #[test]
    fn bitwise_min_max_pow_and_imply_print_as_utap_spells_them() {
        let cases = [
            (BinOp::BitAnd, "(x) & (1)"),
            (BinOp::BitOr, "(x) | (1)"),
            (BinOp::BitXor, "(x) ^ (1)"),
            (BinOp::Shl, "(x) << (1)"),
            (BinOp::Shr, "(x) >> (1)"),
            (BinOp::Min, "(x) <? (1)"),
            (BinOp::Max, "(x) >? (1)"),
            (BinOp::Imply, "(x) imply (1)"),
        ];
        for (op, text) in cases {
            assert_eq!(Expr::binary(op, x(), Expr::Int(1)).to_string(), text);
        }
        assert_eq!(Expr::unary(UnOp::Plus, x()).to_string(), "+(x)");
    }

    #[test]
    fn assignment_is_an_expression() {
        let e = Expr::assign(x(), AssignOp::Shl, Expr::Int(2));
        assert_eq!(e.to_string(), "x <<= 2");
        assert_eq!(
            Stmt::Expr(Expr::assign(x(), AssignOp::Assign, Expr::Int(1))).to_string(),
            "x = 1;"
        );
        // Nested, it is parenthesised like every other compound form.
        let nested = Expr::binary(
            BinOp::Add,
            Expr::assign(x(), AssignOp::Add, Expr::Int(1)),
            Expr::Int(2),
        );
        assert_eq!(nested.to_string(), "(x += 1) + (2)");
    }

    #[test]
    fn increments_prefix_and_postfix() {
        let step = |step, prefix| Expr::Step {
            step,
            prefix,
            operand: Box::new(x()),
        };
        assert_eq!(step(Step::Inc, true).to_string(), "++x");
        assert_eq!(step(Step::Inc, false).to_string(), "x++");
        assert_eq!(step(Step::Dec, true).to_string(), "--x");
        assert_eq!(step(Step::Dec, false).to_string(), "x--");
    }

    #[test]
    fn a_comma_list_is_one_argument() {
        let list = Expr::Comma(vec![
            Expr::assign(x(), AssignOp::Assign, Expr::Int(0)),
            Expr::ident("y"),
        ]);
        assert_eq!(list.to_string(), "x = 0, y");
        let call = Expr::Call {
            name: "f".to_string(),
            args: vec![list, Expr::Int(3)],
        };
        assert_eq!(call.to_string(), "f((x = 0, y), 3)");
    }

    #[test]
    fn expressions_parenthesise_conservatively() {
        let e = Expr::Ternary {
            cond: Box::new(Expr::binary(BinOp::Lt, Expr::ident("r"), Expr::ident("N"))),
            then: Box::new(Expr::Int(1)),
            els: Box::new(Expr::Int(0)),
        };
        assert_eq!(e.to_string(), "((r) < (N)) ? (1) : (0)");
        assert_eq!(Expr::unary(UnOp::Not, Expr::ident("p")).to_string(), "!(p)");
        assert_eq!(
            Expr::Field {
                base: Box::new(Expr::ident("pkt")),
                name: "len".into(),
            }
            .to_string(),
            "(pkt).len"
        );
        assert_eq!(Expr::Verbatim("0x1f".into()).to_string(), "0x1f");
        assert_eq!(
            Expr::Call {
                name: "io_f".into(),
                args: vec![Expr::ident("x"), Expr::Int(2)],
            }
            .to_string(),
            "io_f(x, 2)"
        );
    }
}
