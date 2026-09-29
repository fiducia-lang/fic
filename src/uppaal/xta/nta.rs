//! The network (UTAP's `Document`): a typed mirror of the flat-system-1.5
//! schema that `lower` fills and `xml` prints — [`Nta`] → [`Template`] →
//! [`Location`], [`Transition`] — with the label forms the XML reader parses
//! with their own start symbols ([`Select`] for `SelectList`, [`Sync`] for
//! `SyncExpr`) and the `<system>` section ([`System`], the `XTA` start
//! symbol). The text inside every element is written in the language the
//! sibling files define.

#![allow(dead_code)] // the transition labels are still strings in `lower`

use std::fmt;

use super::{joined, Expr, GlobalDecl, Instantiation, Param, ProcLocalDecl, TypeExpr};

/// A complete UPPAAL Network of Timed Automata.
#[derive(Debug, Default)]
pub struct Nta {
    /// Top-level (`<nta><declaration>`) global declarations: chans,
    /// shared variables, capacity constants.
    pub global_declarations: Vec<GlobalDecl>,
    /// One template per Fiducia `ProtectionDomain`.
    pub templates: Vec<Template>,
    /// `<system>` instantiations, e.g. `phil0_inst = Phil0();`.
    pub instances: Vec<Instantiation>,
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
    ///
    /// [`ProcLocalDecl`], not [`GlobalDecl`]: UTAP admits only variables,
    /// typedefs and functions inside a template (`ProcLocalDeclList`,
    /// parser.y:786), so the scope rule is carried by the type.
    pub declarations: Vec<ProcLocalDecl>,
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
            f.write_str("system ")?;
            for (i, group) in self.processes.iter().enumerate() {
                if i > 0 {
                    f.write_str(" < ")?;
                }
                joined(f, group, ", ")?;
            }
            f.write_str(";\n")?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uppaal::xta::*;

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
        let dir = std::env::temp_dir().join(format!("fic-xta-forms-{}", std::process::id()));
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
}
