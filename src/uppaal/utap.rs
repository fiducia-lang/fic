//! The UPPAAL model in UTAP's terms: what `lower` builds from each PD's Ccfg
//! and `xml` prints.
//!
//! Two parts: the network itself, a typed mirror of the flat-system-1.5
//! schema ([`Nta`] → [`Template`] → [`Location`], [`Transition`],
//! [`System`]), and the UTAP language its declarations and labels are
//! written in. The mirror is of UTAP's syntax: names and types are verifyta's
//! to resolve.
//!
//! UTAP's XML reader parses each element with its own start symbol, which is
//! what this module covers:
//!
//! | XML element | UTAP start symbol | Here |
//! |---|---|---|
//! | global `<declaration>` | `Declarations` | [`GlobalDecl`] |
//! | template `<declaration>` | `ProcLocalDeclList` | [`ProcLocalDecl`] |
//! | `<parameter>` | `ParameterList` | [`Param`] |
//! | location `invariant` | `Expression` | [`Expr`] |
//! | transition `select` | `SelectList` | [`Select`] |
//! | transition `guard` | `Expression` | [`Expr`] |
//! | transition `synchronisation` | `SyncExpr` | [`Sync`] |
//! | transition `assignment` | `ExprList` | [`Expr`] (a [`Expr::Comma`] list) |
//! | `<system>` | `XTA` | [`System`] |
//!
//! # The declaration language
//!
//! Ground truth is the UTAP parser itself, not the UPPAAL manual: the types
//! below follow the productions of [`src/parser.y`] one for one, and the
//! [`fmt::Display`] impls print what [`src/PrettyPrinter.cpp`] prints. Line
//! numbers (`parser.y:494`) refer to [UPPAALModelChecker/utap] at `b5fe3b2`.
//!
//! [UPPAALModelChecker/utap]: https://github.com/UPPAALModelChecker/utap/tree/b5fe3b2d71f07f10c3dbd41a13d95ea179a4f0c0
//! [`src/parser.y`]: https://github.com/UPPAALModelChecker/utap/blob/b5fe3b2d71f07f10c3dbd41a13d95ea179a4f0c0/src/parser.y
//! [`src/PrettyPrinter.cpp`]: https://github.com/UPPAALModelChecker/utap/blob/b5fe3b2d71f07f10c3dbd41a13d95ea179a4f0c0/src/PrettyPrinter.cpp
//!
//! ## Three scopes, three grammars
//!
//! UTAP does not have one declaration list, it has three, and the local ones
//! are strictly poorer:
//!
//! | Scope | UTAP production | This module |
//! |---|---|---|
//! | Global | `Declarations` (parser.y:494) | [`GlobalDecl`] |
//! | Template-local | `ProcLocalDeclList` (parser.y:786) | [`ProcLocalDecl`] |
//! | Block-local | `BlockLocalDeclList` (parser.y:1008) | [`BlockLocalDecl`] |
//!
//! A template admits only variables, typedefs and functions; a block only
//! variables and typedefs. Having one enum per scope is the point of the
//! language: the backend cannot put an instantiation inside a template, or a
//! function inside a `for` body, because those values do not exist.
//!
//! ## What is left out, and why
//!
//! - `ProcDecl` (textual `process P() { … }`) and the LSC forms. `fic` emits
//!   XML, where a template is a `<template>` element with its own
//!   `<declaration>` block — a textual process declaration could never be
//!   constructed.
//! - `switch` and `do`/`while` statements: nothing in the lowering emits
//!   them, and an unused variant is a variant nobody checks.
//! - Queries (`.q` files are user-written), clock rates, the probabilistic
//!   forms (branchpoints, probabilities, exponential rates), `progress` and
//!   `gantt`.
//! - `**`: UTAP's grammar parses it, but verifyta 5.0.0 cannot build it as
//!   an expression; `pow(a, b)` is the call form.
//!
//! Everything else the global list admits is here, including the forms the
//! lowering does not yet build ([`ExternDecl`], [`ChanPriority`],
//! [`DynamicDecl`], before/after update), so that the module is a faithful
//! description of the surface rather than of today's backend.

#![allow(dead_code)] // `lower` does not build the declaration language yet

use std::fmt;

// ── The network ──────────────────────────────────────────────────────────────

/// A complete UPPAAL Network of Timed Automata.
#[derive(Debug, Default)]
pub struct Nta {
    /// Top-level (`<nta><declaration>`) global declarations: chans,
    /// shared variables, capacity constants.
    pub global_declarations: Vec<String>,
    /// One template per Fiducia `ProtectionDomain`.
    pub templates: Vec<Template>,
    /// `<system>` instantiations, e.g. `phil0_inst = Phil0();`.
    pub instances: Vec<String>,
    /// Names of instances composed under `system ...;`.
    pub system_processes: Vec<String>,
}

/// A UPPAAL template — the per-PD timed automaton.
#[derive(Debug)]
pub struct Template {
    /// Template name (`UpperCamelCase`).
    pub name: String,
    /// Formal parameters (`<parameter>`, a `ParameterList`).
    pub params: Vec<Param>,
    /// Template-local declarations: bool/int variables and the
    /// auto-generated event functions (one per Fiducia event).
    pub declarations: Vec<String>,
    /// All locations in the template.
    pub locations: Vec<Location>,
    /// ID of the initial location (must reference one of `locations`).
    pub init: String,
    /// Edges between locations.
    pub transitions: Vec<Transition>,
}

/// A UPPAAL location (state).
#[derive(Debug)]
pub struct Location {
    /// Stable identifier — referenced by `init` and by transition
    /// `source` / `target`.
    pub id: String,
    /// Display name shown in the UPPAAL GUI.
    pub name: String,
    /// The `invariant` label.
    pub invariant: Option<Expr>,
    /// Normal, urgent or committed.
    pub kind: LocationKind,
}

/// What may happen at a location: UTAP marks a location urgent or
/// committed, never both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LocationKind {
    /// Time may pass.
    #[default]
    Normal,
    /// No time passes here.
    Urgent,
    /// No time passes, and the network's next transition leaves a
    /// committed location.
    Committed,
}

/// One `select` binding: `name : type` (`SelectList`).
#[derive(Debug, Clone, PartialEq)]
pub struct Select {
    /// The bound name.
    pub name: String,
    /// Its range, a bounded int or a scalar set.
    pub ty: TypeExpr,
}

impl fmt::Display for Select {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} : {}", self.name, self.ty)
    }
}

/// A synchronisation label (`SyncExpr`): `chan!` or `chan?`.
#[derive(Debug, Clone, PartialEq)]
pub struct Sync {
    /// The channel, possibly indexed (`ball[i]`).
    pub chan: Expr,
    /// Send or receive.
    pub dir: SyncDir,
}

/// The direction of a [`Sync`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncDir {
    /// `!`.
    Send,
    /// `?`.
    Recv,
}

impl fmt::Display for Sync {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dir = match self.dir {
            SyncDir::Send => '!',
            SyncDir::Recv => '?',
        };
        write!(f, "{}{dir}", self.chan)
    }
}

/// The `<system>` section (UTAP's `XTA` start symbol): declarations, most
/// often instantiations, then the `system` line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct System {
    /// Declarations before the `system` line (`P1 = Worker(c, 1);`, …).
    pub decls: Vec<GlobalDecl>,
    /// The composed processes, by priority group, lowest first:
    /// `[[a, b], [c]]` is `system a, b < c;` (`ProcessList`).
    pub processes: Vec<Vec<String>>,
}

impl fmt::Display for System {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for decl in &self.decls {
            writeln!(f, "{decl}")?;
        }
        if !self.processes.is_empty() {
            let groups: Vec<String> = self.processes.iter().map(|g| g.join(", ")).collect();
            writeln!(f, "system {};", groups.join(" < "))?;
        }
        Ok(())
    }
}

/// A directed edge between two locations.
#[derive(Debug, Default)]
pub struct Transition {
    /// Source location id.
    pub source: String,
    /// Target location id.
    pub target: String,
    /// Optional guard label (UPPAAL boolean expression).
    pub guard: Option<String>,
    /// Optional synchronisation label, e.g. `c!` or `c?`.
    pub sync: Option<String>,
    /// Optional update label, e.g. `c_buf++` or `think();`.
    pub update: Option<String>,
}

// ── The declaration language ─────────────────────────────────────────────────

/// Indent of one nesting level in a printed function body.
const INDENT: &str = "    ";

// ============================================================================
// Types
// ============================================================================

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
        write!(f, "{} {};", self.ty, join(&self.ids, ", "))
    }
}

// ============================================================================
// Expressions and statements
// ============================================================================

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

/// A statement of a function body (`OtherStatement`, parser.y:1045).
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// The empty statement, `;`.
    Empty,
    /// An expression evaluated for effect, `e;`.
    Expr(Expr),
    /// `assert e;` — UTAP's assertion statement.
    Assert(Expr),
    /// `return e;`, or `return;` when the function is `void`.
    Return(Option<Expr>),
    /// `break;`.
    Break,
    /// `continue;`.
    Continue,
    /// `if (cond) { … } else { … }`.
    If {
        /// The condition.
        cond: Expr,
        /// The consequent.
        then: Vec<Stmt>,
        /// The alternative; empty for a bare `if`.
        els: Vec<Stmt>,
    },
    /// `while (cond) { … }`.
    While {
        /// The condition.
        cond: Expr,
        /// The body.
        body: Vec<Stmt>,
    },
    /// `for (init; cond; step) { … }`.
    For {
        /// Initialiser expressions.
        init: Vec<Expr>,
        /// Condition expressions.
        cond: Vec<Expr>,
        /// Step expressions.
        step: Vec<Expr>,
        /// The body.
        body: Vec<Stmt>,
    },
    /// A nested block, with its own block-local declarations.
    Block {
        /// Block-local declarations, which must precede every statement.
        decls: Vec<BlockLocalDecl>,
        /// The statements.
        body: Vec<Stmt>,
    },
    /// A block-local declaration in statement position.
    Decl(BlockLocalDecl),
    /// A comment line, printed as `// text`. Carries the traceability notes
    /// the lowering attaches to a foreign call.
    Comment(String),
}

impl Stmt {
    /// Print at the given nesting depth. [`fmt::Display`] is this at depth 0.
    fn fmt_at(&self, f: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
        let pad = INDENT.repeat(depth);
        match self {
            Stmt::Empty => write!(f, "{pad};"),
            Stmt::Expr(e) => write!(f, "{pad}{e};"),
            Stmt::Assert(e) => write!(f, "{pad}assert({e});"),
            Stmt::Return(Some(e)) => write!(f, "{pad}return {e};"),
            Stmt::Return(None) => write!(f, "{pad}return;"),
            Stmt::Break => write!(f, "{pad}break;"),
            Stmt::Continue => write!(f, "{pad}continue;"),
            Stmt::Comment(text) => {
                write!(f, "{pad}//{}{text}", if text.is_empty() { "" } else { " " })
            }
            Stmt::Decl(d) => write!(f, "{pad}{d}"),
            Stmt::If { cond, then, els } => {
                writeln!(f, "{pad}if ({cond}) {{")?;
                write_body(f, &[], then, depth + 1)?;
                if els.is_empty() {
                    write!(f, "{pad}}}")
                } else {
                    writeln!(f, "{pad}}} else {{")?;
                    write_body(f, &[], els, depth + 1)?;
                    write!(f, "{pad}}}")
                }
            }
            Stmt::While { cond, body } => {
                writeln!(f, "{pad}while ({cond}) {{")?;
                write_body(f, &[], body, depth + 1)?;
                write!(f, "{pad}}}")
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
            } => {
                writeln!(
                    f,
                    "{pad}for ({}; {}; {}) {{",
                    join(init, ", "),
                    join(cond, ", "),
                    join(step, ", ")
                )?;
                write_body(f, &[], body, depth + 1)?;
                write!(f, "{pad}}}")
            }
            Stmt::Block { decls, body } => {
                writeln!(f, "{pad}{{")?;
                write_body(f, decls, body, depth + 1)?;
                write!(f, "{pad}}}")
            }
        }
    }
}

impl fmt::Display for Stmt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_at(f, 0)
    }
}

/// Print a brace body: declarations first (UTAP requires it), then statements,
/// each on its own line at `depth`.
fn write_body(
    f: &mut fmt::Formatter<'_>,
    decls: &[BlockLocalDecl],
    body: &[Stmt],
    depth: usize,
) -> fmt::Result {
    let pad = INDENT.repeat(depth);
    for decl in decls {
        writeln!(f, "{pad}{decl}")?;
    }
    for stmt in body {
        stmt.fmt_at(f, depth)?;
        writeln!(f)?;
    }
    Ok(())
}

// ============================================================================
// Declarations
// ============================================================================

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
            Initializer::List(items) => write!(f, "{{ {} }}", join(items, ", ")),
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
        write!(f, "{} {};", self.ty, join(&self.ids, ", "))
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
        write!(f, "typedef {} {};", self.ty, join(&self.ids, ", "))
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
    /// Return type; [`Type::Void`] for a procedure.
    pub ret: TypeExpr,
    /// The function name.
    pub name: String,
    /// Parameters, in order.
    pub params: Vec<Param>,
    /// Block-local declarations, which UTAP requires before the first
    /// statement.
    pub locals: Vec<BlockLocalDecl>,
    /// The body.
    pub body: Vec<Stmt>,
}

impl fmt::Display for FnDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} {}({}) {{",
            self.ret,
            self.name,
            join(&self.params, ", ")
        )?;
        write_body(f, &self.locals, &self.body, 1)?;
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
        write!(
            f,
            "{} {}({})",
            self.ret,
            self.name,
            join(&self.params, ", ")
        )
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
            write!(f, "({})", join(&self.params, ", "))?;
        }
        write!(f, " = {}({});", self.template, join(&self.args, ", "))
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
        let levels: Vec<String> = self.levels.iter().map(|l| join(l, ", ")).collect();
        write!(f, "chan priority {};", levels.join(" < "))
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
        write!(f, "dynamic {}({});", self.name, join(&self.params, ", "))
    }
}

// ============================================================================
// The three scopes
// ============================================================================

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
            GlobalDecl::BeforeUpdate(es) => write!(f, "before_update {{ {} }}", join(es, ", ")),
            GlobalDecl::AfterUpdate(es) => write!(f, "after_update {{ {} }}", join(es, ", ")),
            GlobalDecl::Instantiation(d) => write!(f, "{d}"),
            GlobalDecl::ChanPriority(d) => write!(f, "{d}"),
            GlobalDecl::Dynamic(d) => write!(f, "{d}"),
            GlobalDecl::Comment(text) => write_comment(f, text),
        }
    }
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

// ============================================================================
// Helpers
// ============================================================================

/// Join displayable items with a separator.
fn join<T: fmt::Display>(items: &[T], sep: &str) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(sep)
}

/// Print `// text`, with no trailing space on an empty comment.
fn write_comment(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    if text.is_empty() {
        f.write_str("//")
    } else {
        write!(f, "// {text}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int() -> TypeExpr {
        TypeExpr::plain(Type::Int)
    }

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
    fn select_and_sync_labels() {
        let sel = Select {
            name: "i".to_string(),
            ty: TypeExpr::plain(Type::BoundedInt {
                lo: Expr::Int(0),
                hi: Expr::Int(3),
            }),
        };
        assert_eq!(sel.to_string(), "i : int[0, 3]");
        let chan = Expr::Index {
            base: Box::new(Expr::ident("ball")),
            index: Box::new(Expr::ident("i")),
        };
        let send = Sync {
            chan: chan.clone(),
            dir: SyncDir::Send,
        };
        let recv = Sync {
            chan,
            dir: SyncDir::Recv,
        };
        assert_eq!(send.to_string(), "ball[i]!");
        assert_eq!(recv.to_string(), "ball[i]?");
    }

    #[test]
    fn system_line_with_priority_groups() {
        let system = System {
            decls: vec![GlobalDecl::Instantiation(Instantiation {
                name: "ping".to_string(),
                params: Vec::new(),
                template: "Ping".to_string(),
                args: vec![Expr::Int(1)],
            })],
            processes: vec![
                vec!["ping".to_string(), "pong".to_string()],
                vec!["monitor".to_string()],
            ],
        };
        assert_eq!(
            system.to_string(),
            "ping = Ping(1);\nsystem ping, pong < monitor;\n"
        );
        assert_eq!(System::default().to_string(), "");
    }

    /// `$VERIFYTA`, else `verifyta` on `PATH`.
    fn verifyta() -> Option<std::path::PathBuf> {
        std::env::var_os("VERIFYTA")
            .map(std::path::PathBuf::from)
            .filter(|p| p.exists())
            .or_else(|| which::which("verifyta").ok())
    }

    /// verifyta's report on `model` against one trivial query.
    fn load_in_verifyta(verifyta: &std::path::Path, model: &str) -> String {
        let dir = std::env::temp_dir().join(format!("fic-utap-forms-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("m.xml"), model).unwrap();
        std::fs::write(dir.join("m.q"), "E<> true\n").unwrap();
        let out = std::process::Command::new(verifyta)
            .arg(dir.join("m.xml"))
            .arg(dir.join("m.q"))
            // verifyta 5.0.0 crashes when USER is unset.
            .env(
                "USER",
                std::env::var("USER").unwrap_or_else(|_| "fic".to_string()),
            )
            .output()
            .expect("run verifyta");
        std::fs::remove_dir_all(&dir).ok();
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }

    fn esc(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    /// Global declarations exercising the operators, assignments and steps.
    fn every_global() -> Vec<GlobalDecl> {
        let int = || TypeExpr::plain(Type::Int);
        let step = |step, prefix| {
            Stmt::Expr(Expr::Step {
                step,
                prefix,
                operand: Box::new(Expr::ident("v")),
            })
        };
        vec![
            GlobalDecl::Var(VarDecl::single(
                TypeExpr::constant(Type::Int),
                "N",
                Some(Expr::Int(3)),
            )),
            GlobalDecl::Var(VarDecl::single(int(), "y", None)),
            GlobalDecl::Var(VarDecl::single(
                int(),
                "bits",
                Some(Expr::binary(
                    BinOp::BitOr,
                    Expr::binary(BinOp::Shl, Expr::Int(1), Expr::Int(2)),
                    Expr::binary(BinOp::BitXor, Expr::Int(5), Expr::Int(3)),
                )),
            )),
            GlobalDecl::Var(VarDecl::single(
                int(),
                "m",
                Some(Expr::binary(
                    BinOp::Min,
                    Expr::binary(BinOp::Max, Expr::Int(2), Expr::Int(7)),
                    Expr::Int(5),
                )),
            )),
            GlobalDecl::Var(VarDecl::single(
                TypeExpr::plain(Type::Bool),
                "b",
                Some(Expr::binary(
                    BinOp::Imply,
                    Expr::Bool(false),
                    Expr::binary(
                        BinOp::Eq,
                        Expr::unary(UnOp::Plus, Expr::Int(1)),
                        Expr::Int(1),
                    ),
                )),
            )),
            GlobalDecl::Fn(FnDecl {
                ret: TypeExpr::plain(Type::Void),
                name: "tick".to_string(),
                params: vec![Param {
                    ty: int(),
                    by_ref: true,
                    decl: Declarator::scalar("v"),
                }],
                locals: Vec::new(),
                body: vec![
                    Stmt::Expr(Expr::assign(Expr::ident("v"), AssignOp::Add, Expr::Int(2))),
                    Stmt::Expr(Expr::assign(
                        Expr::ident("v"),
                        AssignOp::BitAnd,
                        Expr::Int(7),
                    )),
                    step(Step::Inc, false),
                    step(Step::Dec, true),
                ],
            }),
            GlobalDecl::Var(VarDecl {
                ty: TypeExpr::plain(Type::Chan),
                ids: vec![DeclId {
                    decl: Declarator {
                        name: "go".to_string(),
                        array: vec![ArrayDim::Size(Expr::ident("N"))],
                    },
                    init: None,
                }],
            }),
        ]
    }

    /// A template with by-reference parameters, an urgent location with an
    /// invariant, and transitions carrying every label, as XML.
    fn worker_template() -> String {
        let x = Expr::ident;
        let params = [
            Param {
                ty: TypeExpr::plain(Type::Int),
                by_ref: true,
                decl: Declarator::scalar("count"),
            },
            Param {
                ty: TypeExpr::constant(Type::Int),
                by_ref: false,
                decl: Declarator::scalar("id"),
            },
        ];
        let params: Vec<String> = params.iter().map(ToString::to_string).collect();
        let select = Select {
            name: "i".to_string(),
            ty: TypeExpr::plain(Type::BoundedInt {
                lo: Expr::Int(0),
                hi: Expr::binary(BinOp::Sub, x("N"), Expr::Int(1)),
            }),
        };
        let go = |i: Expr| Expr::Index {
            base: Box::new(x("go")),
            index: Box::new(i),
        };
        let send = Sync {
            chan: go(x("i")),
            dir: SyncDir::Send,
        };
        let recv = Sync {
            chan: go(x("id")),
            dir: SyncDir::Recv,
        };
        let update = Expr::Comma(vec![
            Expr::assign(
                x("count"),
                AssignOp::Assign,
                Expr::binary(BinOp::Add, x("count"), Expr::Int(1)),
            ),
            Expr::Call {
                name: "tick".to_string(),
                args: vec![x("count")],
            },
        ]);
        let invariant = Expr::binary(BinOp::Le, x("count"), Expr::Int(100));
        let guard = Expr::binary(BinOp::Ne, x("i"), x("id"));
        format!(
            "<template><name>Worker</name><parameter>{}</parameter>\
             <location id=\"l0\"><name>Idle</name></location>\
             <location id=\"l1\"><name>Busy</name><label kind=\"invariant\">{}</label><urgent/></location>\
             <init ref=\"l0\"/>\
             <transition><source ref=\"l0\"/><target ref=\"l1\"/>\
             <label kind=\"select\">{}</label><label kind=\"guard\">{}</label>\
             <label kind=\"synchronisation\">{}</label><label kind=\"assignment\">{}</label></transition>\
             <transition><source ref=\"l1\"/><target ref=\"l0\"/>\
             <label kind=\"synchronisation\">{}</label></transition></template>",
            esc(&params.join(", ")),
            esc(&invariant.to_string()),
            esc(&select.to_string()),
            esc(&guard.to_string()),
            esc(&send.to_string()),
            esc(&update.to_string()),
            esc(&recv.to_string()),
        )
    }

    /// Two instances of the template, prioritised.
    fn prioritised_system() -> System {
        let worker = |name: &str, id| {
            GlobalDecl::Instantiation(Instantiation {
                name: name.to_string(),
                params: Vec::new(),
                template: "Worker".to_string(),
                args: vec![Expr::ident("y"), Expr::Int(id)],
            })
        };
        System {
            decls: vec![worker("w0", 0), worker("w1", 1)],
            processes: vec![vec!["w0".to_string()], vec!["w1".to_string()]],
        }
    }

    /// Every form this module prints, in one model `verifyta` must load:
    /// the check that the printer's syntax is UTAP's. Skipped when verifyta
    /// is not installed.
    #[test]
    fn verifyta_loads_every_printed_form() {
        let Some(verifyta) = verifyta() else {
            eprintln!("skipping: verifyta not found ($VERIFYTA or PATH)");
            return;
        };
        let decls: Vec<String> = every_global().iter().map(ToString::to_string).collect();
        let model = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<nta>\n<declaration>{}</declaration>\n{}\n<system>{}</system>\n</nta>\n",
            esc(&decls.join("\n")),
            worker_template(),
            esc(&prioritised_system().to_string()),
        );
        let text = load_in_verifyta(&verifyta, &model);
        assert!(
            text.contains("Formula is satisfied") && !text.contains("error"),
            "verifyta rejected the model:\n{text}\n--- model ---\n{model}"
        );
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
            locals: Vec::new(),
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
            locals: Vec::new(),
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
            locals: vec![BlockLocalDecl::Var(VarDecl::single(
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
    fn nested_statements_indent() {
        let d = FnDecl {
            ret: TypeExpr::plain(Type::Void),
            name: "step".into(),
            params: Vec::new(),
            locals: Vec::new(),
            body: vec![Stmt::If {
                cond: Expr::ident("go"),
                then: vec![Stmt::Expr(Expr::assign(
                    Expr::ident("n"),
                    AssignOp::Assign,
                    Expr::Int(1),
                ))],
                els: vec![Stmt::Return(None)],
            }],
        };
        assert_eq!(
            d.to_string(),
            "void step() {\n    if (go) {\n        n = 1;\n    } else {\n        return;\n    }\n}"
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
