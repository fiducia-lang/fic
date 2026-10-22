//! Declarations (`Declaration`, parser.y:494 onwards): variables, typedefs,
//! functions, externs, instantiations, channel priorities, dynamic templates,
//! and the three scopes that admit them.

use std::fmt;

use super::expr::Expr;
use super::stmt::{write_body, Stmt};
use super::types::{Declarator, TypeExpr};
use super::{joined, write_comment, INDENT};

/// One declared name of a [`VarDecl`] (`DeclId`, parser.y:593).
#[derive(Debug, Clone, PartialEq)]
pub struct DeclId {
    /// The name and its array dimensions.
    pub decl: Declarator,
    /// The initialiser, when the declaration gives one.
    pub init: Option<Initializer>,
}

impl DeclId {
    /// A scalar name with no initialiser.
    pub fn scalar(name: impl Into<String>) -> Self {
        DeclId {
            decl: Declarator::scalar(name),
            init: None,
        }
    }

    /// A scalar name initialised to `value`.
    pub fn initialised(name: impl Into<String>, value: Expr) -> Self {
        DeclId {
            decl: Declarator::scalar(name),
            init: Some(Initializer::Expr(value)),
        }
    }
}

impl fmt::Display for DeclId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.decl)?;
        match &self.init {
            Some(init) => write!(f, " = {init}"),
            None => Ok(()),
        }
    }
}

/// A variable initialiser (`Initializer`, parser.y:606).
#[derive(Debug, Clone, PartialEq)]
pub enum Initializer {
    /// A scalar initialiser.
    Expr(Expr),
    /// A brace-enclosed list, for arrays and structs.
    List(Vec<FieldInit>),
}

impl fmt::Display for Initializer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Initializer::Expr(e) => write!(f, "{e}"),
            Initializer::List(items) => {
                f.write_str("{ ")?;
                joined(f, items, ", ")?;
                f.write_str(" }")
            }
        }
    }
}

/// One element of a brace initialiser (`FieldInit`, parser.y:618), optionally
/// labelled with the field it initialises.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldInit {
    /// The field name, when the initialiser is labelled.
    pub name: Option<String>,
    /// The value.
    pub value: Initializer,
}

impl fmt::Display for FieldInit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.name {
            Some(name) => write!(f, "{name}: {}", self.value),
            None => write!(f, "{}", self.value),
        }
    }
}

/// A variable declaration (`VariableDecl`, parser.y:581): one type, one or
/// more declared names.
#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    /// The declared type.
    pub ty: TypeExpr,
    /// The names declared at that type.
    pub ids: Vec<DeclId>,
}

impl VarDecl {
    /// A single scalar variable, with an optional initialiser.
    pub fn single(ty: TypeExpr, name: impl Into<String>, init: Option<Expr>) -> Self {
        let decl = Declarator::scalar(name);
        VarDecl {
            ty,
            ids: vec![DeclId {
                decl,
                init: init.map(Initializer::Expr),
            }],
        }
    }
}

impl fmt::Display for VarDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ", self.ty)?;
        joined(f, &self.ids, ", ")?;
        f.write_str(";")
    }
}

/// A type declaration (`TypeDecl`, parser.y:637): `typedef T a, b[4];`.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeDef {
    /// The type being named.
    pub ty: TypeExpr,
    /// The names introduced for it.
    pub ids: Vec<Declarator>,
}

impl fmt::Display for TypeDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "typedef {} ", self.ty)?;
        joined(f, &self.ids, ", ")?;
        f.write_str(";")
    }
}

/// A function parameter (`Parameter`, parser.y:572).
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// The parameter type.
    pub ty: TypeExpr,
    /// Passed by reference (`&`).
    pub by_ref: bool,
    /// The name and its array dimensions.
    pub decl: Declarator,
}

impl Param {
    /// A by-value scalar parameter.
    pub fn value(ty: TypeExpr, name: impl Into<String>) -> Self {
        Param {
            ty,
            by_ref: false,
            decl: Declarator::scalar(name),
        }
    }
}

impl fmt::Display for Param {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.by_ref {
            write!(f, "{} &{}", self.ty, self.decl)
        } else {
            write!(f, "{} {}", self.ty, self.decl)
        }
    }
}

/// A function declaration (`FunctionDecl`, parser.y:516).
#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    /// Return type; [`Type::Void`](super::types::Type::Void) for a procedure.
    pub ret: TypeExpr,
    /// The function name.
    pub name: String,
    /// Parameters, in order.
    pub params: Vec<Param>,
    /// Block-local declarations, which UTAP requires before the first
    /// statement.
    pub body_vars: Vec<BlockLocalDecl>,
    /// The body.
    pub body: Vec<Stmt>,
}

impl fmt::Display for FnDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}(", self.ret, self.name)?;
        joined(f, &self.params, ", ")?;
        f.write_str(") {\n")?;
        write_body(f, &self.body_vars, &self.body, 1)?;
        f.write_str("}")
    }
}

/// An external-library declaration (`ExternDecl`, parser.y:537):
/// `import "lib" { … };`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternDecl {
    /// The library path, printed quoted.
    pub library: String,
    /// The forward declarations it provides.
    pub decls: Vec<FwdDecl>,
}

impl fmt::Display for ExternDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "import \"{}\" {{", self.library)?;
        for decl in &self.decls {
            writeln!(f, "{INDENT}{decl};")?;
        }
        f.write_str("};")
    }
}

/// One forward declaration of an [`ExternDecl`] (`FwdDecl`, parser.y:551).
#[derive(Debug, Clone, PartialEq)]
pub struct FwdDecl {
    /// The UPPAAL-side name, when it differs from the library symbol.
    pub alias: Option<String>,
    /// Return type.
    pub ret: TypeExpr,
    /// The library symbol.
    pub name: String,
    /// Parameters, in order.
    pub params: Vec<Param>,
}

impl fmt::Display for FwdDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(alias) = &self.alias {
            write!(f, "{alias} = ")?;
        }
        write!(f, "{} {}(", self.ret, self.name)?;
        joined(f, &self.params, ", ")?;
        f.write_str(")")
    }
}

/// A template instantiation (`Instantiation`, parser.y:368):
/// `p = P(args);`, or a parameterised `p(int i) = P(i);`.
#[derive(Debug, Clone, PartialEq)]
pub struct Instantiation {
    /// The instance name.
    pub name: String,
    /// Parameters of the instance itself; usually empty.
    pub params: Vec<Param>,
    /// The template being instantiated.
    pub template: String,
    /// Arguments passed to it.
    pub args: Vec<Expr>,
}

impl fmt::Display for Instantiation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)?;
        if !self.params.is_empty() {
            f.write_str("(")?;
            joined(f, &self.params, ", ")?;
            f.write_str(")")?;
        }
        write!(f, " = {}(", self.template)?;
        joined(f, &self.args, ", ")?;
        f.write_str(");")
    }
}

/// A channel-priority declaration (`PriorityDecl`, parser.y:396):
/// `chan priority a, b < c < default;`.
///
/// Each element of `levels` is one comma-separated group of equal priority;
/// the groups themselves are separated by `<`, in increasing order.
#[derive(Debug, Clone, PartialEq)]
pub struct ChanPriority {
    /// Priority levels, lowest first.
    pub levels: Vec<Vec<ChanElement>>,
}

impl fmt::Display for ChanPriority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("chan priority ")?;
        for (i, level) in self.levels.iter().enumerate() {
            if i > 0 {
                f.write_str(" < ")?;
            }
            joined(f, level, ", ")?;
        }
        f.write_str(";")
    }
}

/// One element of a [`ChanPriority`] list (`ChanElement`, parser.y:407).
///
/// Not an [`Expr`]: UTAP uses `<` as the list separator, so an element is an
/// identifier with array indices and nothing more.
#[derive(Debug, Clone, PartialEq)]
pub enum ChanElement {
    /// The `default` placeholder — where unlisted channels sit.
    Default,
    /// A channel, possibly indexed.
    Chan {
        /// The channel name.
        name: String,
        /// Array indices applied to it.
        index: Vec<Expr>,
    },
}

impl fmt::Display for ChanElement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChanElement::Default => f.write_str("default"),
            ChanElement::Chan { name, index } => {
                f.write_str(name)?;
                for i in index {
                    write!(f, "[{i}]")?;
                }
                Ok(())
            }
        }
    }
}

/// A dynamic-template declaration (`DynamicDeclaration`, parser.y:509).
#[derive(Debug, Clone, PartialEq)]
pub struct DynamicDecl {
    /// The template name.
    pub name: String,
    /// Its parameters.
    pub params: Vec<Param>,
}

impl fmt::Display for DynamicDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dynamic {}(", self.name)?;
        joined(f, &self.params, ", ")?;
        f.write_str(");")
    }
}

// ── The three scopes ─────────────────────────────────────────────────────────
/// A global declaration — one element of UTAP's `Declarations` list
/// (parser.y:494), which is order-free and interleavable.
#[derive(Debug, Clone, PartialEq)]
pub enum GlobalDecl {
    /// A variable declaration.
    Var(VarDecl),
    /// A typedef.
    Type(TypeDef),
    /// A function.
    Fn(FnDecl),
    /// An `import "lib" { … };` block.
    Extern(ExternDecl),
    /// `before_update { … }`.
    BeforeUpdate(Vec<Expr>),
    /// `after_update { … }`.
    AfterUpdate(Vec<Expr>),
    /// A template instantiation.
    Instantiation(Instantiation),
    /// A channel-priority declaration.
    ChanPriority(ChanPriority),
    /// A dynamic-template declaration.
    Dynamic(DynamicDecl),
    /// A comment line, printed as `// text`.
    Comment(String),
}

impl fmt::Display for GlobalDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GlobalDecl::Var(d) => write!(f, "{d}"),
            GlobalDecl::Type(d) => write!(f, "{d}"),
            GlobalDecl::Fn(d) => write!(f, "{d}"),
            GlobalDecl::Extern(d) => write!(f, "{d}"),
            GlobalDecl::BeforeUpdate(es) => update_block(f, "before_update", es),
            GlobalDecl::AfterUpdate(es) => update_block(f, "after_update", es),
            GlobalDecl::Instantiation(d) => write!(f, "{d}"),
            GlobalDecl::ChanPriority(d) => write!(f, "{d}"),
            GlobalDecl::Dynamic(d) => write!(f, "{d}"),
            GlobalDecl::Comment(text) => write_comment(f, text),
        }
    }
}

/// `before_update { … }` / `after_update { … }`.
fn update_block(f: &mut fmt::Formatter<'_>, keyword: &str, exprs: &[Expr]) -> fmt::Result {
    write!(f, "{keyword} {{ ")?;
    joined(f, exprs, ", ")?;
    f.write_str(" }")
}

/// A template-local declaration — one element of `ProcLocalDeclList`
/// (parser.y:786).
///
/// UTAP admits only these three forms inside a template, and they must all
/// precede the template's locations. No instantiation, no `import`, no
/// `chan priority`, no nested template.
#[derive(Debug, Clone, PartialEq)]
pub enum ProcLocalDecl {
    /// A variable declaration.
    Var(VarDecl),
    /// A typedef.
    Type(TypeDef),
    /// A function.
    Fn(FnDecl),
    /// A comment line, printed as `// text`.
    Comment(String),
}

impl fmt::Display for ProcLocalDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProcLocalDecl::Var(d) => write!(f, "{d}"),
            ProcLocalDecl::Type(d) => write!(f, "{d}"),
            ProcLocalDecl::Fn(d) => write!(f, "{d}"),
            ProcLocalDecl::Comment(text) => write_comment(f, text),
        }
    }
}

/// A block-local declaration — one element of `BlockLocalDeclList`
/// (parser.y:1008), at the head of a function body or nested block.
///
/// Functions cannot nest, which is why there is no `Fn` variant here.
#[derive(Debug, Clone, PartialEq)]
pub enum BlockLocalDecl {
    /// A variable declaration.
    Var(VarDecl),
    /// A typedef.
    Type(TypeDef),
}

impl fmt::Display for BlockLocalDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BlockLocalDecl::Var(d) => write!(f, "{d}"),
            BlockLocalDecl::Type(d) => write!(f, "{d}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::xta_backend::xta::*;

    fn int() -> TypeExpr {
        TypeExpr::plain(Type::Int)
    }

    #[test]
    fn const_int_variable() {
        let d = GlobalDecl::Var(VarDecl::single(
            TypeExpr::constant(Type::Int),
            "ROUNDS",
            Some(Expr::Int(5)),
        ));
        assert_eq!(d.to_string(), "const int ROUNDS = 5;");
    }

    #[test]
    fn channel_declaration() {
        let d = GlobalDecl::Var(VarDecl::single(TypeExpr::plain(Type::Chan), "ball", None));
        assert_eq!(d.to_string(), "chan ball;");
    }

    #[test]
    fn several_names_share_one_type() {
        let d = VarDecl {
            ty: int(),
            ids: vec![
                DeclId {
                    decl: Declarator {
                        name: "a".into(),
                        array: vec![ArrayDim::Size(Expr::Int(4))],
                    },
                    init: None,
                },
                DeclId::initialised("b", Expr::Int(0)),
            ],
        };
        // The array dimension belongs to the declarator, not the type: `a` is
        // an array and `b` is not.
        assert_eq!(d.to_string(), "int a[4], b = 0;");
    }

    #[test]
    fn struct_typedef_prints_its_fields() {
        let d = TypeDef {
            ty: TypeExpr::plain(Type::Struct(vec![Field {
                ty: int(),
                ids: vec![Declarator::scalar("x"), Declarator::scalar("y")],
            }])),
            ids: vec![Declarator::scalar("point")],
        };
        assert_eq!(d.to_string(), "typedef struct {\n    int x, y;\n} point;");
    }

    #[test]
    fn brace_initialiser_labels_its_fields() {
        let init = Initializer::List(vec![
            FieldInit {
                name: Some("x".into()),
                value: Initializer::Expr(Expr::Int(1)),
            },
            FieldInit {
                name: None,
                value: Initializer::Expr(Expr::Int(2)),
            },
        ]);
        let d = VarDecl {
            ty: TypeExpr::plain(Type::Named("point".into())),
            ids: vec![DeclId {
                decl: Declarator::scalar("p"),
                init: Some(init),
            }],
        };
        assert_eq!(d.to_string(), "point p = { x: 1, 2 };");
    }

    #[test]
    fn function_with_assert_and_return() {
        let d = ProcLocalDecl::Fn(FnDecl {
            ret: int(),
            name: "io_tally".into(),
            params: vec![Param::value(int(), "r")],
            body_vars: Vec::new(),
            body: vec![
                Stmt::Assert(Expr::binary(BinOp::Le, Expr::Int(0), Expr::ident("r"))),
                Stmt::Return(Some(Expr::binary(
                    BinOp::Add,
                    Expr::ident("r"),
                    Expr::Int(1),
                ))),
            ],
        });
        assert_eq!(
            d.to_string(),
            "int io_tally(int r) {\n    assert((0) <= (r));\n    return (r) + (1);\n}"
        );
    }

    #[test]
    fn void_function_with_no_parameters() {
        let d = FnDecl {
            ret: TypeExpr::plain(Type::Void),
            name: "tally".into(),
            params: Vec::new(),
            body_vars: Vec::new(),
            body: vec![Stmt::Expr(Expr::assign(
                Expr::ident("rounds"),
                AssignOp::Assign,
                Expr::binary(BinOp::Add, Expr::ident("rounds"), Expr::Int(1)),
            ))],
        };
        assert_eq!(
            d.to_string(),
            "void tally() {\n    rounds = (rounds) + (1);\n}"
        );
    }

    #[test]
    fn by_reference_parameter_and_block_locals() {
        let d = FnDecl {
            ret: TypeExpr::plain(Type::Void),
            name: "swap".into(),
            params: vec![Param {
                ty: int(),
                by_ref: true,
                decl: Declarator::scalar("a"),
            }],
            body_vars: vec![BlockLocalDecl::Var(VarDecl::single(
                int(),
                "t",
                Some(Expr::Int(0)),
            ))],
            body: vec![Stmt::Expr(Expr::assign(
                Expr::ident("a"),
                AssignOp::Assign,
                Expr::ident("t"),
            ))],
        };
        assert_eq!(
            d.to_string(),
            "void swap(int &a) {\n    int t = 0;\n    a = t;\n}"
        );
    }

    #[test]
    fn comments_print_as_lines() {
        assert_eq!(
            GlobalDecl::Comment("TODO: buffered chan `ball` not yet translated".into()).to_string(),
            "// TODO: buffered chan `ball` not yet translated"
        );
        // The continuation lines of a traceability block keep their own
        // leading spaces inside the comment text.
        assert_eq!(
            Stmt::Comment("  requires 0 <= r".into()).to_string(),
            "//   requires 0 <= r"
        );
    }

    #[test]
    fn instantiation_and_system_forms() {
        let d = GlobalDecl::Instantiation(Instantiation {
            name: "ping".into(),
            params: Vec::new(),
            template: "Ping".into(),
            args: Vec::new(),
        });
        assert_eq!(d.to_string(), "ping = Ping();");
    }

    #[test]
    fn chan_priority_levels_and_default() {
        let d = ChanPriority {
            levels: vec![
                vec![
                    ChanElement::Chan {
                        name: "a".into(),
                        index: Vec::new(),
                    },
                    ChanElement::Chan {
                        name: "b".into(),
                        index: vec![Expr::Int(0)],
                    },
                ],
                vec![ChanElement::Default],
            ],
        };
        assert_eq!(d.to_string(), "chan priority a, b[0] < default;");
    }

    #[test]
    fn extern_block_and_dynamic() {
        let d = ExternDecl {
            library: "libm".into(),
            decls: vec![FwdDecl {
                alias: Some("root".into()),
                ret: TypeExpr::plain(Type::Double),
                name: "sqrt".into(),
                params: vec![Param::value(TypeExpr::plain(Type::Double), "x")],
            }],
        };
        assert_eq!(
            d.to_string(),
            "import \"libm\" {\n    root = double sqrt(double x);\n};"
        );
        assert_eq!(
            DynamicDecl {
                name: "Train".into(),
                params: vec![Param::value(int(), "id")],
            }
            .to_string(),
            "dynamic Train(int id);"
        );
    }
}
