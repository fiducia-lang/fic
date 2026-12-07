//! Process and event bodies, typed, and their variables. The shapes are
//! `rast`'s: a body's scope rules were settled there.

use std::collections::HashMap;
use std::ops::Range;

use serde::Serialize;

use crate::ast::{ChannelKind, IrqKind};
use crate::base::{
    BodyVarId, BodyVarKind, ChanId, DbgArg, Endpoint, EventId, PdId, ProcId, VarRef,
};
use crate::error::Diagnostic;
use crate::rast;

use super::env::Channel;
use super::expr::{call, expr, Call, Expr};
use super::fold::{all_constants, constants};
use super::program::VarTables;
use super::scope::Scope;
use super::ty::Ty;

/// A variable of one body.
#[derive(Debug, Clone, Serialize)]
pub struct BodyVar {
    /// Its name.
    pub name: String,
    /// Its type: as declared, or for a receive binder its channel's
    /// payload.
    pub ty: Ty,
    /// What declared it.
    pub kind: BodyVarKind,
    /// Byte span of the declaration.
    pub span: Range<usize>,
}

/// A process term.
#[derive(Debug, Clone, Serialize)]
pub enum Proc {
    /// Successful termination.
    Skip,
    /// Divergence.
    Div,
    /// `c -> ρ`.
    Prefix(Event, Box<Proc>),
    /// `ρ₁ ; ... ; ρₙ`.
    Seq(Vec<Proc>),
    /// `ρ₁ [] ... [] ρₙ`; a `default` arm was desugared by `rast`.
    Choice(Vec<Proc>),
    /// `[g] ρ`; the guard is `bool`.
    Guard(Expr, Box<Proc>),
    /// `Name(args)`: a reference to a process of the same program, each
    /// argument of its parameter's type.
    Ref {
        /// The process.
        process: ProcId,
        /// The arguments, one per parameter.
        args: Vec<VarRef>,
        /// Byte span of the reference.
        span: Range<usize>,
    },
    /// `x: T;`: declares the body var.
    Decl(BodyVarId),
}

/// The event a prefix fires.
#[derive(Debug, Clone, Serialize)]
pub enum Event {
    /// A computation event `e` or `e.x.y`, each carrier of its declared
    /// type.
    Comp {
        /// The event.
        event: EventId,
        /// The carriers passed at the use, one per declared carrier.
        carriers: Vec<VarRef>,
        /// Byte span of the use.
        span: Range<usize>,
    },
    /// A channel event.
    Comm(Comm),
    /// `irq?N` / `irq!N`.
    Irq {
        /// The IRQ number.
        irq: u32,
        /// Await or acknowledge.
        kind: IrqKind,
    },
}

/// A channel event, at an end of the channel this program holds.
#[derive(Debug, Clone, Serialize)]
pub enum Comm {
    /// `c!e`, the payload of `Σ(c)`; `c!` on an unbuffered channel.
    Send {
        /// The channel.
        chan: ChanId,
        /// The payload, if the channel carries one.
        expr: Option<Expr>,
        /// Byte span of the use.
        span: Range<usize>,
    },
    /// `c?x`, the binder of `Σ(c)`; `c?` on an unbuffered channel.
    Recv {
        /// The channel.
        chan: ChanId,
        /// The binder, an entry of the process's `body_vars`, if the
        /// channel carries a value.
        binder: Option<BodyVarId>,
        /// Byte span of the use.
        span: Range<usize>,
    },
}

/// An event statement.
#[derive(Debug, Clone, Serialize)]
pub enum Stmt {
    /// `x: T;`: declares the body var.
    Decl(BodyVarId),
    /// `x = e;`, the value of the variable's type.
    Assign {
        /// The variable written.
        target: VarRef,
        /// The value.
        rhs: Expr,
        /// Byte span of the statement.
        span: Range<usize>,
    },
    /// `alias.f(args);`, its value unused.
    Call(Call),
    /// `dbg(args);`, each expression an integer, of any integer type, or a
    /// `bool`.
    Dbg {
        /// The arguments, in order.
        args: Vec<DbgArg<Expr>>,
        /// Byte span of the statement.
        span: Range<usize>,
    },
}

/// Type an event's statements: an assignment's value takes the variable's
/// type, a call statement needs no value, a `dbg` argument is an integer;
/// the constant parts of each are folded in their types. `None` when one
/// does not type.
pub(super) fn statements(
    stmts: &[rast::Stmt],
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<Stmt>> {
    let mut out = Vec::with_capacity(stmts.len());
    let mut ok = true;
    for s in stmts {
        match s {
            rast::Stmt::Decl(id) => out.push(Stmt::Decl(*id)),
            rast::Stmt::Assign { target, rhs, span } => {
                let ty = cx.var_ty(*target).clone();
                let at = cx.at(&format!("assignment to '{}': ", cx.var_name(*target)));
                match expr(rhs, Some(&ty), &at, errors) {
                    Some(rhs) if constants(&rhs, &at, errors) => out.push(Stmt::Assign {
                        target: *target,
                        rhs,
                        span: span.clone(),
                    }),
                    _ => ok = false,
                }
            }
            rast::Stmt::Call(e) => {
                let rast::ExprKind::Call { callee, args } = &e.kind else {
                    unreachable!("a call statement is a call")
                };
                match call(*callee, args, false, &e.span, cx, errors) {
                    Some(c) if all_constants(&c.args, cx, errors) => out.push(Stmt::Call(c)),
                    _ => ok = false,
                }
            }
            rast::Stmt::Dbg { args, span } => {
                let at = cx.at("dbg: ");
                let mut typed = Vec::with_capacity(args.len());
                for arg in args {
                    match arg {
                        DbgArg::Text(t) => typed.push(DbgArg::Text(t.clone())),
                        DbgArg::Expr(e) => match expr(e, None, &at, errors) {
                            Some(e) if e.ty.integer().is_none() && e.ty != Ty::BOOL => {
                                let message = format!(
                                    "expected an integer or a bool, found '{}'",
                                    at.show(&e.ty)
                                );
                                at.fail(errors, &message, &e.span);
                                ok = false;
                            }
                            Some(e) if constants(&e, &at, errors) => typed.push(DbgArg::Expr(e)),
                            _ => ok = false,
                        },
                    }
                }
                out.push(Stmt::Dbg {
                    args: typed,
                    span: span.clone(),
                });
            }
        }
    }
    ok.then_some(out)
}

/// Type a process term: a guard is `bool`; a send is at an end of the
/// channel that may send, with a payload of the channel's type iff the
/// channel is buffered; a receive at an end that may receive, with a
/// binder iff the channel is buffered; a computation event's carriers and
/// a process reference's arguments of the declared types. `None` when one
/// does not type.
pub(super) fn process(
    p: &rast::Proc,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Proc> {
    Some(match p {
        rast::Proc::Skip => Proc::Skip,
        rast::Proc::Div => Proc::Div,
        rast::Proc::Decl(id) => Proc::Decl(*id),
        rast::Proc::Prefix(evt, rest) => {
            let evt = event(evt, cx, errors);
            let rest = process(rest, cx, errors);
            Proc::Prefix(evt?, Box::new(rest?))
        }
        rast::Proc::Seq(parts) => Proc::Seq(all(parts, cx, errors)?),
        rast::Proc::Choice(branches) => Proc::Choice(all(branches, cx, errors)?),
        rast::Proc::Guard(g, inner) => {
            let at = cx.at("guard: ");
            let g = expr(g, Some(&Ty::BOOL), &at, errors).filter(|g| constants(g, &at, errors));
            let inner = process(inner, cx, errors);
            Proc::Guard(g?, Box::new(inner?))
        }
        rast::Proc::Ref {
            process: id,
            args,
            span,
        } => {
            let target = &cx.written().processes[*id].sig;
            let params = cx.tables().processes[*id].iter().take(target.params.len());
            let ok = arguments("argument", &target.name, args, params, span, cx, errors);
            ok.then(|| Proc::Ref {
                process: *id,
                args: args.clone(),
                span: span.clone(),
            })?
        }
    })
}

/// Each of `args`, the variables a process reference or a computation
/// event passes, against the `declared` body var it binds (`what` names the
/// position: `argument`, `carrier`); whether every one is a subtype.
fn arguments<'a>(
    what: &str,
    callee: &str,
    args: &[VarRef],
    declared: impl Iterator<Item = &'a BodyVar>,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    let mut ok = true;
    for (arg, local) in args.iter().zip(declared) {
        let found = cx.var_ty(*arg);
        if !found.is_subtype(&local.ty) {
            let at = cx.at(&format!("{what} '{}' of '{callee}': ", cx.var_name(*arg)));
            at.fail(
                errors,
                &format!(
                    "expected '{}', found '{}'",
                    cx.show(&local.ty),
                    cx.show(found)
                ),
                span,
            );
            ok = false;
        }
    }
    ok
}

/// Type every term of `parts`, reporting each that does not type.
fn all(parts: &[rast::Proc], cx: &Scope<'_>, errors: &mut Vec<Diagnostic>) -> Option<Vec<Proc>> {
    let typed: Vec<Option<Proc>> = parts.iter().map(|p| process(p, cx, errors)).collect();
    typed.into_iter().collect()
}

fn event(evt: &rast::Event, cx: &Scope<'_>, errors: &mut Vec<Diagnostic>) -> Option<Event> {
    Some(match evt {
        rast::Event::Irq { irq, kind } => Event::Irq {
            irq: *irq,
            kind: *kind,
        },
        rast::Event::Comp {
            event,
            carriers,
            span,
        } => {
            let decl = &cx.written().events[*event].sig;
            let declared = cx.tables().events[*event].iter().take(decl.carriers.len());
            let ok = arguments("carrier", &decl.name, carriers, declared, span, cx, errors);
            ok.then(|| Event::Comp {
                event: *event,
                carriers: carriers.clone(),
                span: span.clone(),
            })?
        }
        rast::Event::Comm(rast::Comm::Send {
            chan,
            expr: e,
            span,
        }) => {
            let ch = endpoint(*chan, Endpoint::Sender, span, cx, errors)?;
            let channel = &cx.typed().chans[*chan];
            let payload = channel.payload.as_ref();
            let e = match (e, payload) {
                (Some(e), Some(payload)) => {
                    let at = cx.at(&format!("send on '{ch}': "));
                    Some(
                        expr(e, Some(payload), &at, errors)
                            .filter(|e| constants(e, &at, errors))?,
                    )
                }
                (None, None) => None,
                (Some(_), None) => {
                    cx.fail(errors, &no_value(channel, "!"), span);
                    return None;
                }
                (None, Some(t)) => {
                    cx.fail(errors, &carries(ch, &cx.show(t), "!e"), span);
                    return None;
                }
            };
            Event::Comm(Comm::Send {
                chan: *chan,
                expr: e,
                span: span.clone(),
            })
        }
        rast::Event::Comm(rast::Comm::Recv { chan, binder, span }) => {
            let ch = endpoint(*chan, Endpoint::Receiver, span, cx, errors)?;
            // A binder on an unbuffered channel is its body var's error.
            if let (None, Some(t)) = (binder, &cx.typed().chans[*chan].payload) {
                cx.fail(errors, &carries(ch, &cx.show(t), "?x"), span);
                return None;
            }
            Event::Comm(Comm::Recv {
                chan: *chan,
                binder: *binder,
                span: span.clone(),
            })
        }
    })
}

/// A value or binder on a channel that carries none; `form` is the event to
/// write instead (`!` or `?`). An async channel's value is its buffer's, a
/// sync channel's its declared `Sync Chan<T>`.
pub(super) fn no_value(chan: &Channel, form: &str) -> String {
    let ch = &chan.name;
    let declare = match chan.kind {
        ChannelKind::SyncUni => ", or declare `Sync Chan<T>`",
        ChannelKind::AsyncUni => ", or give it a buffer (`via region<T>`)",
        ChannelKind::AsyncBi => "",
    };
    format!("channel '{ch}' carries no value: write `{ch}{form}`{declare}")
}

/// A send or receive without the value its buffered channel carries.
fn carries(ch: &str, ty: &str, form: &str) -> String {
    format!("channel '{ch}' carries a '{ty}': write `{ch}{form}`")
}

/// Check this program may use `chan` as `want` (send at a sending end,
/// receive at a receiving end); a bidirectional channel's ends do both.
/// Returns the channel's name.
fn endpoint<'a>(
    chan: ChanId,
    want: Endpoint,
    span: &Range<usize>,
    cx: &Scope<'a>,
    errors: &mut Vec<Diagnostic>,
) -> Option<&'a str> {
    let ch = &cx.typed().chans[chan];
    let at = cx.pd();
    let pd = &cx.env.pds[at].name;
    let (role, other) = match want {
        Endpoint::Sender => ("receiver", "send"),
        Endpoint::Receiver => ("sender", "receive"),
    };
    match ch.end(at) {
        None => {
            cx.fail(
                errors,
                &format!(
                    "channel '{}' does not connect protection domain '{pd}'",
                    ch.name
                ),
                span,
            );
            None
        }
        Some((held, _)) if held != want && ch.kind != ChannelKind::AsyncBi => {
            cx.fail(
                errors,
                &format!(
                    "channel '{}': '{pd}' is its {role} and may not {other}",
                    ch.name
                ),
                span,
            );
            None
        }
        Some(_) => Some(&ch.name),
    }
}

/// The receive binders of one name, across a program's processes, share
/// one type.
pub(super) fn binders(
    id: PdId,
    tables: &VarTables,
    written: &rast::Body,
    env: &rast::Env,
    errors: &mut Vec<Diagnostic>,
) {
    let mut first: HashMap<&str, (ChanId, &Ty)> = HashMap::new();
    for (q, body_vars) in tables.processes.iter_enumerated() {
        for l in body_vars.iter() {
            let BodyVarKind::Binder { chan } = l.kind else {
                continue;
            };
            match first.get(l.name.as_str()) {
                Some((on, ty)) if **ty != l.ty => errors.push(Diagnostic::at(
                    format!(
                        "process '{}': receive binder '{}' is bound on '{}' as '{}' but on '{}' as '{}'",
                        written.processes[q].sig.name,
                        l.name,
                        env.chans[*on].name,
                        ty.display(env),
                        env.chans[chan].name,
                        l.ty.display(env)
                    ),
                    l.span.clone(),
                    &env.pds[id].fi,
                )),
                Some(_) => {}
                None => {
                    first.insert(&l.name, (chan, &l.ty));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tast::env::built;

    const FIS: &str = "struct Slot { len: uint16; }
        MemoryRegion ring(0x1000);
        MemoryRegion ring2(0x1000);
        ProtectionDomain a(1);
        ProtectionDomain b(2);
        ProtectionDomain c(3);
        Chan uni = a --> b via ring<Slot>;
        Chan bi = a <-> b;
        Chan far = b --> c;
        Chan bbuf = a --> b via ring2<uint8>;
        Sync Chan call = a --> b;
        Sync Chan<int32> ask = a --> b;";

    /// The diagnostics of program `pd`'s `rest`, around the entry points.
    fn errors(pd: &str, rest: &str) -> Vec<String> {
        let src = format!(
            "@bind(microkit.init) proc Init() {{ Skip; }}
             @bind(microkit.notified) proc Notified() {{ Skip; }}
             {rest}"
        );
        built(FIS, &[(pd, &src)])
            .expect_err("rejected")
            .0
            .iter()
            .map(|d| d.message().to_owned())
            .collect()
    }

    fn rejects(pd: &str, rest: &str, needle: &str) {
        let e = errors(pd, rest);
        assert!(
            e.iter().any(|m| m.contains(needle)),
            "missing {needle:?} in {e:?}"
        );
    }

    fn types(pd: &str, rest: &str) {
        let src = format!(
            "@bind(microkit.init) proc Init() {{ Skip; }}
             @bind(microkit.notified) proc Notified() {{ Skip; }}
             {rest}"
        );
        built(FIS, &[(pd, &src)]).expect("types");
    }

    #[test]
    fn a_guard_is_a_bool() {
        types(
            "a",
            "n: int; proc P() { [n < 3] bi! -> Skip default Skip; }",
        );
        rejects(
            "a",
            "n: int; proc P() { [n] bi! -> Skip default Skip; }",
            "process 'P': guard: expected 'bool', found 'int64'",
        );
    }

    #[test]
    fn a_send_carries_the_channels_payload() {
        types("a", "s: Slot; proc P() { uni!s -> Skip; }");
        types("a", "proc P() { bbuf!7 -> Skip; }");
        rejects(
            "a",
            "proc P() { uni!0 -> Skip; }",
            "process 'P': send on 'uni': expected 'Slot', found 'int64'",
        );
        rejects(
            "a",
            "proc P() { bbuf!300 -> Skip; }",
            "out of range for uint8",
        );
    }

    #[test]
    fn a_channel_is_used_only_at_its_ends_and_in_its_direction() {
        // A one-way channel: its sender sends, its receiver receives.
        types("b", "proc P() { uni?s -> far! -> Skip; }");
        rejects(
            "b",
            "s: Slot; proc P() { uni!s -> Skip; }",
            "process 'P': channel 'uni': 'b' is its receiver and may not send",
        );
        rejects(
            "a",
            "proc P() { uni?s -> Skip; }",
            "process 'P': channel 'uni': 'a' is its sender and may not receive",
        );
        // A two-way channel: both ends do both.
        types("b", "proc P() { bi? -> bi! -> Skip; }");
        rejects(
            "a",
            "proc P() { far! -> Skip; }",
            "process 'P': channel 'far' does not connect protection domain 'a'",
        );
    }

    #[test]
    fn only_a_rings_receiver_reads_c_ready() {
        types("b", "proc P() { [bbuf.ready] bbuf?x -> P(); }");
        rejects(
            "a",
            "proc P() { [bbuf.ready] Skip; }",
            "process 'P': guard: 'a' does not receive on channel 'bbuf': only its receiver reads 'bbuf.ready'",
        );
        rejects(
            "b",
            "proc P() { [bi.ready] Skip; }",
            "process 'P': guard: channel 'bi' has no ring to be ready",
        );
    }

    #[test]
    fn carriers_and_arguments_have_the_declared_types() {
        types(
            "b",
            "evt e.|s: Slot|: k: int; proc P() { uni?m -> e.m -> Skip; }",
        );
        rejects(
            "b",
            "evt e.|n: int|: y: int; proc P() { bbuf?x -> e.x -> Skip; }",
            "process 'P': carrier 'x' of 'e': expected 'int64', found 'uint8'",
        );
        types("b", "proc Q(s: Slot) { Skip; } proc P() { uni?m -> Q(m); }");
        rejects(
            "b",
            "proc Q(n: int) { Skip; } proc P() { bbuf?x -> Q(x); }",
            "process 'P': argument 'x' of 'Q': expected 'int64', found 'uint8'",
        );
    }

    #[test]
    fn binders_of_one_name_share_a_type() {
        rejects(
            "b",
            "proc P() { uni?m -> Skip; } proc Q() { bbuf?m -> Skip; }",
            "receive binder 'm' is bound on 'uni' as 'Slot' but on 'bbuf' as 'uint8'",
        );
        types(
            "b",
            "proc P() { bbuf?m -> Skip; } proc Q() { bbuf?m -> Skip; }",
        );
    }

    #[test]
    fn only_a_buffered_channel_carries_a_value() {
        rejects(
            "a",
            "proc P() { bi!1 -> Skip; }",
            "process 'P': channel 'bi' carries no value: write `bi!`",
        );
        rejects(
            "b",
            "proc P() { bi?x -> Skip; }",
            "process 'P', receive binder 'x': channel 'bi' carries no value: write `bi?`",
        );
        rejects(
            "b",
            "proc P() { far!1 -> Skip; }",
            "channel 'far' carries no value: write `far!`, or give it a buffer (`via region<T>`)",
        );
    }

    #[test]
    fn a_sync_channel_carries_its_declared_value() {
        rejects(
            "a",
            "proc P() { call!1 -> Skip; }",
            "channel 'call' carries no value: write `call!`, or declare `Sync Chan<T>`",
        );
        rejects(
            "b",
            "proc P() { call?x -> Skip; }",
            "channel 'call' carries no value: write `call?`, or declare `Sync Chan<T>`",
        );
        rejects(
            "a",
            "proc P() { ask! -> Skip; }",
            "channel 'ask' carries a 'int32': write `ask!e`",
        );
        rejects(
            "b",
            "proc P() { ask? -> Skip; }",
            "channel 'ask' carries a 'int32': write `ask?x`",
        );
        let src = "@bind(microkit.init) proc Init() { Skip; }
                   @bind(microkit.notified) proc Notified() { ask!7 -> Skip; }";
        built(FIS, &[("a", src)]).expect("a typed sync send");
    }

    #[test]
    fn a_buffered_channel_always_carries_its_value() {
        rejects(
            "a",
            "proc P() { uni! -> Skip; }",
            "process 'P': channel 'uni' carries a 'Slot': write `uni!e`",
        );
        rejects(
            "b",
            "proc P() { uni? -> Skip; }",
            "process 'P': channel 'uni' carries a 'Slot': write `uni?x`",
        );
    }
}
