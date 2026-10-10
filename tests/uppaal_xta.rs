//! The XTA syntax tree printed as text, and the text loaded in verifyta
//! where it is installed.

mod common;

use fic::verify::uppaal::xta::*;

use common::{accepted, load_in_verifyta, verifyta};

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

/// A network with every element the textual form prints.
fn worker_nta() -> Nta {
    let x = Expr::ident;
    let template = Template {
        name: "Worker".to_string(),
        params: vec![
            Param {
                ty: TypeExpr::plain(Type::Int),
                by_ref: true,
                decl: Declarator::scalar("count"),
            },
            Param::value(TypeExpr::constant(Type::Int), "id"),
        ],
        declarations: vec![ProcLocalDecl::Var(VarDecl::single(
            TypeExpr::plain(Type::Int),
            "n",
            Some(Expr::Int(0)),
        ))],
        locations: vec![
            Location {
                id: "l0".to_string(),
                name: "Idle".to_string(),
                invariant: None,
                kind: LocationKind::Committed,
            },
            Location {
                id: "l1".to_string(),
                name: "Busy".to_string(),
                invariant: Some(Expr::binary(BinOp::Le, x("count"), Expr::Int(100))),
                kind: LocationKind::Urgent,
            },
        ],
        init: "l0".to_string(),
        transitions: vec![
            Transition {
                source: "l0".to_string(),
                target: "l1".to_string(),
                guard: Some("(count) < (3)".to_string()),
                sync: Some("go!".to_string()),
                update: Some("count = (count) + (1), n++".to_string()),
            },
            Transition {
                source: "l1".to_string(),
                target: "l0".to_string(),
                guard: None,
                sync: Some("go?".to_string()),
                update: None,
            },
        ],
    };
    Nta {
        global_declarations: vec![
            GlobalDecl::Var(VarDecl::single(
                TypeExpr::plain(Type::Int),
                "y",
                Some(Expr::Int(0)),
            )),
            GlobalDecl::Var(VarDecl::single(TypeExpr::plain(Type::Chan), "go", None)),
        ],
        templates: vec![template],
        instances: vec![Instantiation {
            name: "w".to_string(),
            params: Vec::new(),
            template: "Worker".to_string(),
            args: vec![x("y"), Expr::Int(1)],
        }],
        system_processes: vec!["w".to_string()],
    }
}

#[test]
fn textual_form_is_a_process_declaration() {
    let text = worker_nta().to_string();
    let expected = "\
int y = 0;
chan go;

process Worker(int &count, const int id) {
int n = 0;
state Idle, Busy { (count) <= (100) };
commit Idle;
urgent Busy;
init Idle;
trans
    Idle -> Busy { guard (count) < (3); sync go!; assign count = (count) + (1), n++; },
    Busy -> Idle { sync go?; };
}

w = Worker(y, 1);
system w;
";
    assert_eq!(text, expected);
}

/// The textual form loads in verifyta. Skipped when verifyta is not
/// installed.
#[test]
fn verifyta_loads_the_textual_form() {
    let Some(verifyta) = verifyta() else {
        eprintln!("skipping: verifyta not found ($VERIFYTA or PATH)");
        return;
    };
    let model = worker_nta().to_string();
    let text = load_in_verifyta(&verifyta, &model);
    assert!(
        accepted(&text),
        "verifyta rejected the model:\n{text}\n--- model ---\n{model}"
    );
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
        accepted(&text),
        "verifyta rejected the model:\n{text}\n--- model ---\n{model}"
    );
}
