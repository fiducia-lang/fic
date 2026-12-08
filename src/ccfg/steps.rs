//! The steps of a ring worked by a Pancake file (`by "ring.pnk"`): the one
//! place fic says which loads and stores of a ring's words an end may make,
//! and in what order.
//!
//! Nothing about a step is written anywhere else. Two renderings read this
//! table:
//!
//! - `foreign/pnk/model.rs`, as the Viper model and the contracts that
//!   `pancake2viper` proves a ring file against: each of the file's four
//!   functions is one run of an [`Op`], and returns what that run gives.
//! - `xta_backend/steps.rs`, as transitions of the model fic generates for
//!   a program: one transition for each [`Step`], so `verifyta` sees the two
//!   ends of a ring interleave at every load and store.
//!
//! So what Viper proves a function makes and what the model interleaves are
//! the same steps by construction, not by reading two files side by side.
//!
//! The ring is laid out as `ccfg/ring.rs` says: the tail, which only the
//! sender stores; the head, which only the receiver stores; the flag, 0
//! while the receiver asks to be notified; then the slots. An end's view of
//! its ring is what it last loaded: its own index, the other end's index as
//! it was then, and for the sender the flag. [`Seen`] is a condition on that
//! view, not on memory.
//!
//! A [`Step`] names the step it comes `after`, so the order is in the rows.
//! The order that matters is the two ends' crossing: the sender looks at the
//! flag after its put ([`S_FLAG`] after [`S_PUT`]), and the receiver stores
//! its request before its last look ([`R_AGAIN`] after [`R_ASK`]). Either
//! the sender sees the request, or the receiver sees the value.

/// Which end of a ring makes a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// It puts values in: it stores the tail.
    Sender,
    /// It takes them out: it stores the head.
    Receiver,
}

impl End {
    /// The index this end stores.
    #[must_use]
    pub fn index(self) -> Word {
        match self {
            End::Sender => Word::Tail,
            End::Receiver => Word::Head,
        }
    }
}

/// A word of the ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    /// The sender's index.
    Tail,
    /// The receiver's index.
    Head,
    /// The request for a notification: 0 asks.
    Flag,
    /// The slot this end's own index names.
    Slot,
}

/// What an end has seen of its ring, by its last loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// Fewer values than slots.
    Room,
    /// As many values as slots.
    Full,
    /// At least one value.
    Value,
    /// No value.
    Empty,
    /// The flag asked for a notification.
    Request,
    /// The flag asked for none.
    NoRequest,
}

/// What a store writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    /// This end's index, moved on by one.
    Next,
    /// The flag: 0 asks, 1 does not.
    Flag(u8),
    /// The value the send was given.
    Sent,
}

/// What a step does to its word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Loads it.
    Load,
    /// Stores this.
    Store(Stored),
}

/// One load or store of a ring word.
#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    /// Its name, in the model's locations and the Viper model's constants.
    pub name: &'static str,
    /// Its number in the Viper model: the record's `fic_pc` after it.
    pub pc: u8,
    /// The end that makes it.
    pub end: End,
    /// The word.
    pub word: Word,
    /// The access.
    pub access: Access,
    /// The step it follows; `None`: the first step of a call.
    pub after: Option<&'static Step>,
    /// What it needs this end to have seen.
    pub needs: Option<Seen>,
}

/// The sender loads its own index.
pub static S_TAIL: Step = Step {
    name: "s_tail",
    pc: 1,
    end: End::Sender,
    word: Word::Tail,
    access: Access::Load,
    after: None,
    needs: None,
};

/// The sender loads the receiver's index: how much room there is.
pub static S_HEAD: Step = Step {
    name: "s_head",
    pc: 2,
    end: End::Sender,
    word: Word::Head,
    access: Access::Load,
    after: Some(&S_TAIL),
    needs: None,
};

/// The sender stores the value in the slot its tail names.
pub static S_SLOT: Step = Step {
    name: "s_slot",
    pc: 3,
    end: End::Sender,
    word: Word::Slot,
    access: Access::Store(Stored::Sent),
    after: Some(&S_HEAD),
    needs: Some(Seen::Room),
};

/// The put: the tail moves past the slot, and the receiver can see the
/// value.
pub static S_PUT: Step = Step {
    name: "s_put",
    pc: 4,
    end: End::Sender,
    word: Word::Tail,
    access: Access::Store(Stored::Next),
    after: Some(&S_SLOT),
    needs: Some(Seen::Room),
};

/// The sender looks at the flag, after its put.
pub static S_FLAG: Step = Step {
    name: "s_flag",
    pc: 5,
    end: End::Sender,
    word: Word::Flag,
    access: Access::Load,
    after: Some(&S_PUT),
    needs: None,
};

/// The sender claims the request it read; it then owes a notification.
pub static S_CLAIM: Step = Step {
    name: "s_claim",
    pc: 6,
    end: End::Sender,
    word: Word::Flag,
    access: Access::Store(Stored::Flag(1)),
    after: Some(&S_FLAG),
    needs: Some(Seen::Request),
};

/// The receiver loads its own index.
pub static R_HEAD: Step = Step {
    name: "r_head",
    pc: 11,
    end: End::Receiver,
    word: Word::Head,
    access: Access::Load,
    after: None,
    needs: None,
};

/// The receiver loads the sender's index: whether a value is there.
pub static R_TAIL: Step = Step {
    name: "r_tail",
    pc: 12,
    end: End::Receiver,
    word: Word::Tail,
    access: Access::Load,
    after: Some(&R_HEAD),
    needs: None,
};

/// The receiver asks to be notified, having found the ring empty.
pub static R_ASK: Step = Step {
    name: "r_ask",
    pc: 13,
    end: End::Receiver,
    word: Word::Flag,
    access: Access::Store(Stored::Flag(0)),
    after: Some(&R_TAIL),
    needs: Some(Seen::Empty),
};

/// The receiver looks again, after its request.
pub static R_AGAIN: Step = Step {
    name: "r_again",
    pc: 14,
    end: End::Receiver,
    word: Word::Tail,
    access: Access::Load,
    after: Some(&R_ASK),
    needs: None,
};

/// The receiver takes its request back: a value came meanwhile.
pub static R_CANCEL: Step = Step {
    name: "r_cancel",
    pc: 15,
    end: End::Receiver,
    word: Word::Flag,
    access: Access::Store(Stored::Flag(1)),
    after: Some(&R_AGAIN),
    needs: Some(Seen::Value),
};

/// The receiver loads the value from the slot its head names.
pub static R_SLOT: Step = Step {
    name: "r_slot",
    pc: 16,
    end: End::Receiver,
    word: Word::Slot,
    access: Access::Load,
    after: Some(&R_HEAD),
    needs: Some(Seen::Value),
};

/// The take: the head moves past the slot.
pub static R_TOOK: Step = Step {
    name: "r_took",
    pc: 17,
    end: End::Receiver,
    word: Word::Head,
    access: Access::Store(Stored::Next),
    after: Some(&R_SLOT),
    needs: Some(Seen::Value),
};

/// Every step, by number.
pub static STEPS: [&Step; 13] = [
    &S_TAIL, &S_HEAD, &S_SLOT, &S_PUT, &S_FLAG, &S_CLAIM, &R_HEAD, &R_TAIL, &R_ASK, &R_AGAIN,
    &R_CANCEL, &R_SLOT, &R_TOOK,
];

/// What a call returns where it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gives {
    /// This word.
    Word(u64),
    /// 1 if this end has seen a value, else 0.
    Seen,
    /// The value loaded from the slot.
    Taken,
}

/// Where a call may end.
#[derive(Debug, PartialEq, Eq)]
pub struct Close {
    /// After this step,
    pub at: &'static Step,
    /// having seen this, where the step may also be followed otherwise,
    pub seen: Option<Seen>,
    /// returning this.
    pub gives: Gives,
}

impl Close {
    /// What the end has seen where the call ends: what picks this end of
    /// it, or else what its last step needed. A store leaves the view as it
    /// was, but for the store of this end's own index, after which the
    /// count seen is no longer the count.
    #[must_use]
    pub fn sees(&self) -> Option<Seen> {
        let moved = self.at.access == Access::Store(Stored::Next);
        self.seen.or(self.at.needs.filter(|_| !moved))
    }
}

/// One call on a ring end: a function of the ring file.
#[derive(Debug, PartialEq, Eq)]
pub struct Op {
    /// `send`, `ready`, `ask` or `take`: the function is `fic_ring_<name>`.
    pub name: &'static str,
    /// What it is, for the generated contracts' comment, by line.
    pub says: &'static [&'static str],
    /// The end that calls it.
    pub end: End,
    /// What the caller must have seen.
    pub needs: Option<Seen>,
    /// The steps it may make; the first is its first.
    pub steps: &'static [&'static Step],
    /// Where it may end.
    pub closes: &'static [Close],
}

/// `c!v`.
pub static SEND: Op = Op {
    name: "send",
    says: &[
        "send(q, cap, v), by the sender. 0, having looked and found the ring full,",
        "with nothing stored; 1, having put `v`, then read the flag and found no",
        "request; 2, having put `v`, then read a request and claimed it: the caller",
        "notifies.",
    ],
    end: End::Sender,
    needs: None,
    steps: &[&S_TAIL, &S_HEAD, &S_SLOT, &S_PUT, &S_FLAG, &S_CLAIM],
    closes: &[
        Close {
            at: &S_HEAD,
            seen: Some(Seen::Full),
            gives: Gives::Word(0),
        },
        Close {
            at: &S_FLAG,
            seen: Some(Seen::NoRequest),
            gives: Gives::Word(1),
        },
        Close {
            at: &S_CLAIM,
            seen: None,
            gives: Gives::Word(2),
        },
    ],
};

/// `c.ready` where nothing waits on the answer.
pub static READY: Op = Op {
    name: "ready",
    says: &["ready(q, cap), by the receiver. One look: whether a value is there."],
    end: End::Receiver,
    needs: None,
    steps: &[&R_HEAD, &R_TAIL],
    closes: &[Close {
        at: &R_TAIL,
        seen: None,
        gives: Gives::Seen,
    }],
};

/// A look that leaves a request on an empty ring.
pub static ASK: Op = Op {
    name: "ask",
    says: &[
        "ask(q, cap), by the receiver. 1 with a value seen: at the first look, or at",
        "the second, the request then taken back. 0 with the request stored before a",
        "look that found the ring empty.",
    ],
    end: End::Receiver,
    needs: None,
    steps: &[&R_HEAD, &R_TAIL, &R_ASK, &R_AGAIN, &R_CANCEL],
    closes: &[
        Close {
            at: &R_TAIL,
            seen: Some(Seen::Value),
            gives: Gives::Word(1),
        },
        Close {
            at: &R_AGAIN,
            seen: Some(Seen::Empty),
            gives: Gives::Word(0),
        },
        Close {
            at: &R_CANCEL,
            seen: None,
            gives: Gives::Word(1),
        },
    ],
};

/// The head's value, after a look that saw one.
pub static TAKE: Op = Op {
    name: "take",
    says: &[
        "take(q, cap), by the receiver, with a value seen: the value loaded from the",
        "head's slot, the head then moved past it.",
    ],
    end: End::Receiver,
    needs: Some(Seen::Value),
    steps: &[&R_HEAD, &R_SLOT, &R_TOOK],
    closes: &[Close {
        at: &R_TOOK,
        seen: None,
        gives: Gives::Taken,
    }],
};

/// The four calls.
pub static OPS: [&Op; 4] = [&SEND, &READY, &ASK, &TAKE];

impl Op {
    /// Its first step.
    #[must_use]
    pub fn first(&self) -> &'static Step {
        self.steps[0]
    }

    /// The steps it may make next after `at`.
    pub fn next(&self, at: &'static Step) -> impl Iterator<Item = &'static Step> + '_ {
        self.steps
            .iter()
            .copied()
            .filter(move |s| s.after == Some(at))
    }

    /// Where it may end after `at`.
    pub fn ends(&self, at: &'static Step) -> impl Iterator<Item = &Close> + '_ {
        self.closes.iter().filter(move |c| c.at == at)
    }

    /// The steps of the run that ends at `close`, in order.
    #[must_use]
    pub fn run(&self, close: &Close) -> Vec<&'static Step> {
        let mut run = vec![close.at];
        while let Some(before) = run[run.len() - 1].after {
            run.push(before);
        }
        run.reverse();
        run
    }
}

/// Where a call of `end` may have ended, by step number: each step once,
/// with what was seen there unless a call ends there whatever was seen.
#[must_use]
pub fn closed(end: End) -> Vec<(&'static Step, Option<Seen>)> {
    let mut all: Vec<(&'static Step, Option<Seen>)> = Vec::new();
    for close in OPS
        .iter()
        .filter(|op| op.end == end)
        .flat_map(|op| op.closes)
    {
        match all.iter_mut().find(|(at, _)| *at == close.at) {
            Some((_, seen)) if close.seen.is_none() => *seen = None,
            Some(_) => {}
            None => all.push((close.at, close.seen)),
        }
    }
    all.sort_by_key(|(at, _)| at.pc);
    all
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{
        closed, Access, End, Gives, Seen, Step, Stored, Word, ASK, OPS, R_AGAIN, R_ASK, STEPS,
        S_FLAG, S_PUT, TAKE,
    };

    /// The conditions that between them cover every view.
    fn covers(seen: &[Option<Seen>]) -> bool {
        let set: Vec<Seen> = seen.iter().flatten().copied().collect();
        seen.len() == 1 && seen[0].is_none()
            || [
                [Seen::Room, Seen::Full],
                [Seen::Value, Seen::Empty],
                [Seen::Request, Seen::NoRequest],
            ]
            .iter()
            .any(|pair| set.len() == 2 && pair.iter().all(|s| set.contains(s)))
    }

    #[test]
    fn a_step_has_one_number_and_one_name() {
        let numbers: BTreeSet<u8> = STEPS.iter().map(|s| s.pc).collect();
        let names: BTreeSet<&str> = STEPS.iter().map(|s| s.name).collect();
        assert_eq!(numbers.len(), STEPS.len());
        assert_eq!(names.len(), STEPS.len());
        assert!(
            !numbers.contains(&0),
            "0 is a ring no call has been made on"
        );
    }

    /// An end stores its own index and never the other's; only the sender
    /// stores a slot and only the receiver loads one.
    #[test]
    fn an_end_stores_only_what_is_its_own() {
        for step in STEPS {
            match (step.word, step.access) {
                (Word::Tail | Word::Head, Access::Store(stored)) => {
                    assert_eq!(step.word, step.end.index(), "{}", step.name);
                    assert_eq!(stored, Stored::Next, "{}", step.name);
                }
                (Word::Slot, Access::Store(stored)) => {
                    assert_eq!((step.end, stored), (End::Sender, Stored::Sent));
                }
                (Word::Slot, Access::Load) => assert_eq!(step.end, End::Receiver),
                (Word::Flag, Access::Store(stored)) => {
                    assert!(matches!(stored, Stored::Flag(0 | 1)), "{}", step.name);
                }
                (Word::Flag, Access::Load) => assert_eq!(step.end, End::Sender),
                (Word::Tail | Word::Head, Access::Load) => {}
            }
        }
    }

    /// A call's steps are its end's, each after another of the call but
    /// the first; and every step is some call's.
    #[test]
    fn a_call_is_closed_under_its_steps() {
        let mut used: BTreeSet<u8> = BTreeSet::new();
        for op in OPS {
            assert!(op.first().after.is_none(), "{}", op.name);
            for step in op.steps {
                assert_eq!(step.end, op.end, "{}: {}", op.name, step.name);
                used.insert(step.pc);
                if let Some(before) = step.after {
                    assert!(op.steps.contains(&before), "{}: {}", op.name, step.name);
                } else {
                    assert_eq!(*step, op.first(), "{}: {}", op.name, step.name);
                }
            }
            for close in op.closes {
                assert!(op.steps.contains(&close.at), "{}", op.name);
            }
        }
        assert_eq!(used.len(), STEPS.len());
    }

    /// After each step of a call exactly one thing comes next, whatever the
    /// end has seen: the next steps and the ends there cover every view and
    /// no two of them share one. A lone step's need is the caller's, not a
    /// choice.
    #[test]
    fn what_comes_next_is_decided() {
        for op in OPS {
            for &at in op.steps {
                let next: Vec<&Step> = op.next(at).collect();
                let ends: Vec<_> = op.ends(at).collect();
                let mut seen: Vec<Option<Seen>> = next.iter().map(|s| s.needs).collect();
                seen.extend(ends.iter().map(|c| c.seen));
                assert!(!seen.is_empty(), "{}: nothing after {}", op.name, at.name);
                if next.len() == 1 && ends.is_empty() {
                    continue;
                }
                assert!(covers(&seen), "{}: after {}: {seen:?}", op.name, at.name);
            }
        }
    }

    /// A look that says a value is there has seen one, however it ends:
    /// what a take needs of its caller.
    #[test]
    fn an_ask_that_says_yes_has_seen_a_value() {
        assert_eq!(TAKE.needs, Some(Seen::Value));
        for close in ASK.closes {
            let seen = if close.gives == Gives::Word(0) {
                Seen::Empty
            } else {
                Seen::Value
            };
            assert_eq!(close.sees(), Some(seen), "after {}", close.at.name);
        }
        // The head has moved: the count the take saw is not the count.
        assert_eq!(TAKE.closes[0].sees(), None);
    }

    /// The crossing that loses no wake-up: the sender looks at the flag
    /// after its put, and the receiver stores its request before its last
    /// look.
    #[test]
    fn the_two_ends_cross() {
        assert_eq!(S_FLAG.after, Some(&S_PUT));
        assert_eq!(R_AGAIN.after, Some(&R_ASK));
        assert_eq!(R_ASK.access, Access::Store(Stored::Flag(0)));
    }

    #[test]
    fn a_call_starts_where_one_ended() {
        let names = |end| -> Vec<(&str, Option<Seen>)> {
            closed(end)
                .into_iter()
                .map(|(at, seen)| (at.name, seen))
                .collect()
        };
        assert_eq!(
            names(End::Sender),
            [
                ("s_head", Some(Seen::Full)),
                ("s_flag", Some(Seen::NoRequest)),
                ("s_claim", None)
            ]
        );
        assert_eq!(
            names(End::Receiver),
            [
                ("r_tail", None),
                ("r_again", Some(Seen::Empty)),
                ("r_cancel", None),
                ("r_took", None)
            ]
        );
    }
}
