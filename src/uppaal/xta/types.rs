//! Types (`Type`, parser.y:657): the prefix, the base type, array dimensions
//! on the declarator, and struct fields.

use std::fmt;

use super::expr::Expr;
use super::{joined, INDENT};

/// A type prefix (`TypePrefix`, parser.y:759).
///
/// UTAP gives a type **one** prefix slot, not a set: `urgent broadcast` is a
/// production of its own and is the only combination that parses. `const
/// urgent` is a syntax error, which is why this is an enum and not a set of
/// flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TypePrefix {
    /// No prefix.
    #[default]
    None,
    /// `urgent`.
    Urgent,
    /// `broadcast`.
    Broadcast,
    /// `urgent broadcast`.
    UrgentBroadcast,
    /// `const`.
    Const,
    /// `meta`.
    Meta,
}

impl fmt::Display for TypePrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            TypePrefix::None => "",
            TypePrefix::Urgent => "urgent",
            TypePrefix::Broadcast => "broadcast",
            TypePrefix::UrgentBroadcast => "urgent broadcast",
            TypePrefix::Const => "const",
            TypePrefix::Meta => "meta",
        };
        f.write_str(s)
    }
}

/// A base type (`Type`, parser.y:657), without its prefix.
///
/// Array dimensions are deliberately absent: UTAP attaches them to the
/// *declarator*, not the type (`int a[4], b;` declares one array and one
/// scalar), so they live on [`Declarator`] and [`DeclId`].
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    /// A previously declared type name (`T_TYPENAME`).
    Named(String),
    /// `bool`.
    Bool,
    /// `int`.
    Int,
    /// `int[lo, hi]` — a bounded integer.
    BoundedInt {
        /// Inclusive lower bound.
        lo: Expr,
        /// Inclusive upper bound.
        hi: Expr,
    },
    /// `double`.
    Double,
    /// `string`.
    String,
    /// `chan`.
    Chan,
    /// `clock`.
    Clock,
    /// `hybrid clock` — its own production, not a prefix plus `clock`.
    HybridClock,
    /// `void`.
    Void,
    /// `scalar[n]`.
    Scalar(Expr),
    /// `struct { … }`.
    Struct(Vec<Field>),
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Named(name) => f.write_str(name),
            Type::Bool => f.write_str("bool"),
            Type::Int => f.write_str("int"),
            Type::BoundedInt { lo, hi } => write!(f, "int[{lo}, {hi}]"),
            Type::Double => f.write_str("double"),
            Type::String => f.write_str("string"),
            Type::Chan => f.write_str("chan"),
            Type::Clock => f.write_str("clock"),
            Type::HybridClock => f.write_str("hybrid clock"),
            Type::Void => f.write_str("void"),
            Type::Scalar(n) => write!(f, "scalar[{n}]"),
            Type::Struct(fields) => {
                f.write_str("struct {\n")?;
                for field in fields {
                    writeln!(f, "{INDENT}{field}")?;
                }
                f.write_str("}")
            }
        }
    }
}

/// A prefixed type, as it appears in front of a declarator list.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeExpr {
    /// The single prefix slot.
    pub prefix: TypePrefix,
    /// The base type.
    pub base: Type,
}

impl TypeExpr {
    /// A type with no prefix.
    pub fn plain(base: Type) -> Self {
        TypeExpr {
            prefix: TypePrefix::None,
            base,
        }
    }

    /// A `const`-prefixed type.
    pub fn constant(base: Type) -> Self {
        TypeExpr {
            prefix: TypePrefix::Const,
            base,
        }
    }
}

impl fmt::Display for TypeExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.prefix == TypePrefix::None {
            write!(f, "{}", self.base)
        } else {
            write!(f, "{} {}", self.prefix, self.base)
        }
    }
}

/// One array dimension (`ArrayDecl2`, parser.y:627).
///
/// UTAP has two distinct productions, and they mean different things: a
/// dimension given by a size, and a dimension indexed by a type (a `scalar`
/// set or a bounded-integer typedef).
#[derive(Debug, Clone, PartialEq)]
pub enum ArrayDim {
    /// `[n]` — a dimension of the given size.
    Size(Expr),
    /// `[T]` — a dimension indexed by the given type.
    IndexType(TypeExpr),
}

impl fmt::Display for ArrayDim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArrayDim::Size(e) => write!(f, "[{e}]"),
            ArrayDim::IndexType(t) => write!(f, "[{t}]"),
        }
    }
}

/// A name with its array dimensions — UTAP's `Id ArrayDecl`, shared by
/// typedef names (`TypeId`), struct fields (`FieldDeclId`) and parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct Declarator {
    /// The declared name.
    pub name: String,
    /// Array dimensions, outermost first; empty for a scalar.
    pub array: Vec<ArrayDim>,
}

impl Declarator {
    /// A scalar declarator.
    pub fn scalar(name: impl Into<String>) -> Self {
        Declarator {
            name: name.into(),
            array: Vec::new(),
        }
    }
}

impl fmt::Display for Declarator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)?;
        for dim in &self.array {
            write!(f, "{dim}")?;
        }
        Ok(())
    }
}

/// One field group of a `struct` (`FieldDecl`, parser.y:739). Fields take no
/// initialiser.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// The field type.
    pub ty: TypeExpr,
    /// The names declared at that type.
    pub ids: Vec<Declarator>,
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ", self.ty)?;
        joined(f, &self.ids, ", ")?;
        f.write_str(";")
    }
}

#[cfg(test)]
mod tests {
    use crate::uppaal::xta::*;

    fn int() -> TypeExpr {
        TypeExpr::plain(Type::Int)
    }

    #[test]
    fn urgent_broadcast_is_one_prefix() {
        let ty = TypeExpr {
            prefix: TypePrefix::UrgentBroadcast,
            base: Type::Chan,
        };
        assert_eq!(
            VarDecl::single(ty, "go", None).to_string(),
            "urgent broadcast chan go;"
        );
    }

    #[test]
    fn array_indexed_by_a_type() {
        let d = VarDecl {
            ty: int(),
            ids: vec![DeclId {
                decl: Declarator {
                    name: "seat".into(),
                    array: vec![ArrayDim::IndexType(TypeExpr::plain(Type::Named(
                        "pid_t".into(),
                    )))],
                },
                init: None,
            }],
        };
        assert_eq!(d.to_string(), "int seat[pid_t];");
    }

    #[test]
    fn bounded_int_and_scalar() {
        assert_eq!(
            VarDecl::single(
                TypeExpr::plain(Type::BoundedInt {
                    lo: Expr::Int(0),
                    hi: Expr::ident("N")
                }),
                "i",
                None
            )
            .to_string(),
            "int[0, N] i;"
        );
        assert_eq!(
            TypeDef {
                ty: TypeExpr::plain(Type::Scalar(Expr::Int(3))),
                ids: vec![Declarator::scalar("pid_t")],
            }
            .to_string(),
            "typedef scalar[3] pid_t;"
        );
    }
}
