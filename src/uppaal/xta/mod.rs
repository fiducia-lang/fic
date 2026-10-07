//! The UPPAAL model in XTA, the language UPPAAL reads and UTAP parses: what
//! `lower` builds from each PD's Ccfg, printing itself as text. The network
//! ([`Nta`] and what it holds, `nta.rs`) and the language its declarations
//! and labels are written in (`types.rs`, `expr.rs`, `stmt.rs`, `decl.rs`).
//! A mirror of UTAP's syntax; names and types are verifyta's to resolve.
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
//! ## Two traps the types close
//!
//! [`TypePrefix`] is one slot, not a set: `urgent broadcast` is its own
//! production and `const urgent` does not parse. Array dimensions hang off
//! the *declarator*, not the type — `int a[4], b;` declares one array and one
//! scalar.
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

/// An enum whose variants print as fixed keywords or operators: the
/// variants and their spellings as one table, each variant documented by
/// its spelling.
macro_rules! keywords {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident => $text:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        $vis enum $name {
            $(
                #[doc = concat!("`", $text, "`")]
                $(#[$vmeta])*
                $variant
            ),+
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self {
                    $( $name::$variant => $text ),+
                })
            }
        }
    };
}

mod decl;
mod expr;
mod nta;
mod stmt;
mod types;

pub use decl::*;
pub use expr::*;
pub use nta::*;
#[allow(unused_imports)] // `lower` does not build function bodies yet
pub use stmt::*;
pub use types::*;

/// Every word UTAP's lexer reserves (`src/keywords.cpp` at `b5fe3b2`, all
/// syntax variants together): none may name a process, an instance or a
/// location.
pub const KEYWORDS: &[&str] = &[
    "random_arcsine",
    "random_beta",
    "random_gamma",
    "random_normal",
    "random_poisson",
    "random_tri",
    "random_weibull",
    "IO",
    "Pmax",
    "Pr",
    "X",
    "abs",
    "acos",
    "acosh",
    "after_update",
    "and",
    "asin",
    "asinh",
    "assert",
    "assign",
    "atan",
    "atanh",
    "before_update",
    "bool",
    "bounds",
    "branchpoint",
    "broadcast",
    "cbrt",
    "ceil",
    "chan",
    "clock",
    "commit",
    "const",
    "control",
    "control_t",
    "copysign",
    "cos",
    "cosh",
    "deadlock",
    "default",
    "do",
    "double",
    "dynamic",
    "else",
    "erf",
    "erfc",
    "exists",
    "exit",
    "exp",
    "fabs",
    "false",
    "fdim",
    "fint",
    "floor",
    "fma",
    "fmax",
    "fmin",
    "fmod",
    "for",
    "forall",
    "foreach",
    "fpclassify",
    "gantt",
    "guard",
    "hybrid",
    "hypot",
    "if",
    "ilogb",
    "imitate",
    "imply",
    "import",
    "inf",
    "init",
    "int",
    "isfinite",
    "isinf",
    "isnan",
    "isnormal",
    "isunordered",
    "ldexp",
    "lgamma",
    "ln",
    "loadStrategy",
    "location",
    "log",
    "logb",
    "maxE",
    "maxPr",
    "meta",
    "minE",
    "minPr",
    "nextafter",
    "not",
    "numOf",
    "or",
    "pow",
    "priority",
    "probability",
    "process",
    "progress",
    "query",
    "random",
    "return",
    "round",
    "sat",
    "saveStrategy",
    "scalar",
    "select",
    "signbit",
    "simulate",
    "simulation",
    "sin",
    "sinh",
    "spawn",
    "sqrt",
    "state",
    "strategy",
    "string",
    "struct",
    "sum",
    "sup",
    "sync",
    "system",
    "tan",
    "tanh",
    "tgamma",
    "trans",
    "true",
    "trunc",
    "typedef",
    "under",
    "urgent",
    "void",
    "while",
    "xor",
];

/// Indent of one nesting level in a printed function body.
const INDENT: &str = "    ";

/// Write displayable items separated by `sep`, straight into the
/// formatter — no intermediate `String` per item.
fn joined<T: fmt::Display>(f: &mut fmt::Formatter<'_>, items: &[T], sep: &str) -> fmt::Result {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            f.write_str(sep)?;
        }
        write!(f, "{item}")?;
    }
    Ok(())
}

/// Print `// text`, with no trailing space on an empty comment.
fn write_comment(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    if text.is_empty() {
        f.write_str("//")
    } else {
        write!(f, "// {text}")
    }
}
