//! The steps of a ring (`ccfg/steps.rs`) as what `pancake2viper` proves a
//! ring file against: [`viper`], the Viper model, and [`contracts`], the
//! `requires` and `ensures` of the ring file's four functions over it.
//!
//! In the Viper model each load or store of a ring word is a method. An
//! end's view of its ring is a record, and the record's `fic_pc` is the
//! number of the last step made. A method requires the step its row names
//! as `after`, with what the row `needs` and the value it stores, and
//! leaves the step's own number. So a function that calls them in any other
//! order, at another address, at another width or with another value does
//! not verify. A contract then says where a call may end, what it returns
//! there, and how many steps the run that ends there has: a function is one
//! run of its [`Op`].
//!
//! What the model assumes of memory is in the loads. A load of this end's
//! own index returns what this end stored. A load of the other end's index
//! may return anything that leaves the ring with no more values than slots.
//! A flag or a slot loaded is any value of its width. The model fic
//! generates for a program (`xta_backend/steps.rs`) makes the same steps
//! with both ends in it, and checks the one assumption about the other end
//! there.
//!
//! Both texts are also in the repository, `filib/pnk/ring.vpr` and
//! `filib/pnk/spec.pnk`: `fire` embeds them, to hold a project's generated
//! copies to what fic writes, and they are where a reader sees the Viper.
//! A test holds them to what the table gives.

use std::fmt::Write as _;

use crate::ccfg::steps::{
    closed, Access, Close, End, Gives, Op, Seen, Step, Stored, Word, OPS, STEPS,
};

/// The model's opening: what it is, and an end's record.
const VIPER_HEAD: &str = r#"// The steps of a ring worked by Pancake (`via region<T, N> by "file.pnk"`),
// as the model pancake2viper proves the ring file against. fic renders this
// file from its table of the steps (`src/ccfg/steps.rs`) and writes it to
// `include/gen/ring.vpr`. The model fic generates for a program makes the
// same steps, from the same table, with both ends of each ring in it.
//
// The ring is laid out as filib's (`filib/src/ring.rs`): `tail` at 0, `head`
// at 4, the flag at 8 (0: the receiver asks to be notified), then N slots of
// a word from 16. An index runs mod 2N, a slot is an index mod N, and
// `tail - head` mod 2N is the count. The ring's page starts at a multiple of
// 4096.
//
// Each load or store of a ring word is one method below. It requires the
// step before it and the end that may make it, and records what it did in
// this end's record of the ring, `f_fic_ring(heap, gv, base)`:
//
//   fic_pc    the last step made (the numbers below)
//   fic_ops   how many steps this end has made
//   fic_tail  the sender's index: the sender knows it, the receiver has it
//             as it last read it
//   fic_head  the receiver's index, likewise
//   fic_flag  the flag as the sender last read it
//   fic_val   the value the sender put, or the receiver loaded
//
// and, once for the PD (`gv.fic_cur`), the ring in hand: the one whose own
// index this end last loaded. A slot's address is checked against it.
//
// A load of the other end's index may find any value that leaves the ring
// with no more values than slots. That is all one end assumes of the
// other, and the stores' preconditions are what each end guarantees: an
// index moves by one, the sender's only after it wrote a slot it saw free,
// the receiver's only after it read a slot it saw full.
//
// A method's body is one way its contract can come true (the other end did
// nothing), so Viper checks that no contract here is contradictory. A caller
// sees the contract only.

field fic_pc: Int
field fic_ops: Int
field fic_tail: Int
field fic_head: Int
field fic_flag: Int
field fic_val: Int
field fic_cur: Int

// The steps, numbered. 0: no call has been made on the ring.
define fic_p_new 0
"#;

/// The model's shorthands over an end's record.
const VIPER_MACROS: &str = r"
define fic_m_ring(a) f_fic_ring(heap, gv, a)
define fic_m_sends(a) f_fic_sends(heap, gv, a)
define fic_m_cap(a) f_fic_cap(heap, gv, a)
define fic_m_here fic_m_ring(gv.fic_cur)
define fic_m_slots fic_m_cap(gv.fic_cur)

define fic_m_len(t, h, n) ((t) >= (h) ? (t) - (h) : (t) + 2 * (n) - (h))
define fic_m_next(i, n) ((i) + 1 == 2 * (n) ? 0 : (i) + 1)
define fic_m_slot(i, n) ((i) >= (n) ? (i) - (n) : (i))
define fic_m_count(r, n) fic_m_len(r.fic_tail, r.fic_head, n)

// This end's record, and what always holds of it.
define fic_m_end(r) (acc(r.fic_pc) && acc(r.fic_ops) && acc(r.fic_tail) && acc(r.fic_head) && acc(r.fic_flag) && acc(r.fic_val))
define fic_m_ok(r, n) (1 <= n && n <= 510 && 0 <= r.fic_tail && r.fic_tail < 2 * n && 0 <= r.fic_head && r.fic_head < 2 * n && fic_m_count(r, n) <= n)

// The steps a call may start after: the last call ran to its end.
";

/// The contracts' opening: the rings' addresses, the record, the layout.
const PNK_HEAD: &str = r#"/* The rings worked by "@BY@". */
#ifndef FIC_GEN_RING_PNK
#define FIC_GEN_RING_PNK

/* What a ring file must prove of its four functions (`by "file.pnk"`), over
 * the steps of gen/ring.vpr. fic renders both from its table of the steps
 * and writes this file to include/gen/ring.pnk, with the name of the ring
 * file above and, below, where the system's rings are mapped. The ring file
 * includes it and gives each function its two contracts, and nothing else.
 *
 * Never write the annotation delimiters inside a comment: cake's lexer sees
 * them there too.
 */

/* The rings are mapped at pages from FIC_RINGS_LO, below FIC_RINGS_HI.
 * Each ring word is named with the one width it is read and written at;
 * pancake2viper reads these lines before the preprocessor runs, so the
 * addresses are written out in them. */
#define FIC_RINGS_LO @LO@
#define FIC_RINGS_HI @HI@
/@ shared rw u32 FIC_TAIL[@LO@ + 0..@HI@:4096] @/
/@ shared rw u32 FIC_HEAD[@LO@ + 4..@HI@:4096] @/
/@ shared rw u32 FIC_FLAG[@LO@ + 8..@HI@:4096] @/
/@ shared rw u64 FIC_SLOT[@LO@ + 16..@HI@:8] @/

/* This end's record of the ring whose page starts at `base`, whether this
 * PD is its sender, and its slots: the generated C passes each ring's own
 * address and capacity, and calls `send` only on a ring this PD sends on. */
/@ function fic_ring(base: Int): Ref @/
/@ function fic_sends(base: Int): Bool @/
/@ function fic_cap(base: Int): Int @/

/@ extern field fic_pc: Int @/
/@ extern field fic_ops: Int @/
/@ extern field fic_tail: Int @/
/@ extern field fic_head: Int @/
/@ extern field fic_flag: Int @/
/@ extern field fic_val: Int @/
/@ extern field fic_cur: Int @/

/* Where the words are, from the ring's address. */
#define FIC_AT_TAIL 0
#define FIC_AT_HEAD 4
#define FIC_AT_FLAG 8
#define FIC_AT_SLOTS 16

#define FIC_LEN(t, h, n) ((t) >= (h) ? (t) - (h) : (t) + 2 * (n) - (h))
#define FIC_NEXT(i, n) ((i) + 1 == 2 * (n) ? 0 : (i) + 1)
#define FIC_COUNT(q, cap) FIC_LEN(fic_ring(q).fic_tail, fic_ring(q).fic_head, cap)

/* This end of the ring at `q`: its record, and what always holds of it. */
#define FIC_RING_END(q, cap) (acc(gv.fic_cur) && acc(fic_ring(q).fic_pc) && acc(fic_ring(q).fic_ops) && acc(fic_ring(q).fic_tail) && acc(fic_ring(q).fic_head) && acc(fic_ring(q).fic_flag) && acc(fic_ring(q).fic_val) && FIC_RINGS_LO <= q && q + 4096 <= FIC_RINGS_HI && (q - FIC_RINGS_LO) % 4096 == 0 && fic_cap(q) == cap && 1 <= cap && cap <= 510 && 0 <= fic_ring(q).fic_tail && fic_ring(q).fic_tail < 2 * cap && 0 <= fic_ring(q).fic_head && fic_ring(q).fic_head < 2 * cap && FIC_COUNT(q, cap) <= cap)

/* The steps, numbered as in gen/ring.vpr. */
#define FIC_P_NEW 0
"#;

/// One more than the most a slot holds: a word.
const WORD: &str = "18446744073709551616";

/// One more than the most an index or the flag holds: 32 bits.
const HALF: &str = "4294967296";

/// `seen`, of a view whose count, capacity and flag are these expressions.
fn seen(seen: Seen, count: &str, cap: &str, flag: &str) -> String {
    match seen {
        Seen::Room => format!("{count} < {cap}"),
        Seen::Full => format!("{count} == {cap}"),
        Seen::Value => format!("{count} > 0"),
        Seen::Empty => format!("{count} == 0"),
        Seen::Request => format!("{flag} == 0"),
        Seen::NoRequest => format!("{flag} != 0"),
    }
}

/// The record's field for an index.
fn field(word: Word) -> &'static str {
    match word {
        Word::Tail => "fic_tail",
        Word::Head => "fic_head",
        Word::Flag => "fic_flag",
        Word::Slot => "fic_val",
    }
}

/// An end's record in a method of the model: the record, its ring's slots,
/// and whether this end sends.
struct View {
    record: String,
    slots: String,
    sends: String,
}

impl View {
    fn seen(&self, s: Seen) -> String {
        let count = format!("fic_m_count({}, {})", self.record, self.slots);
        seen(s, &count, &self.slots, &format!("{}.fic_flag", self.record))
    }

    /// `end` is the one making the step.
    fn is(&self, end: End) -> String {
        match end {
            End::Sender => self.sends.clone(),
            End::Receiver => format!("!{}", self.sends),
        }
    }
}

/// That the last call of `end` ran to its end, of a record whose step,
/// count, capacity and flag are these expressions; `name` spells a step's
/// number.
fn started(
    end: End,
    pc: &str,
    name: impl Fn(&Step) -> String,
    new: &str,
    see: impl Fn(Seen) -> String,
) -> String {
    let mut any = vec![format!("{pc} == {new}")];
    for (at, s) in closed(end) {
        any.push(match s {
            Some(s) => format!("({pc} == {} && {})", name(at), see(s)),
            None => format!("{pc} == {}", name(at)),
        });
    }
    any.join(" || ")
}

/// A step's number in the model.
fn number(step: &Step) -> String {
    format!("fic_{}", step.name)
}

/// The step `steps` leaves, by the step each follows: the record's `pc` is
/// `before`.
fn left(steps: &[&Step], before: &str) -> String {
    let mut ordered: Vec<&Step> = steps.to_vec();
    ordered.sort_by_key(|s| s.after.is_none());
    let (last, rest) = ordered.split_last().expect("a method has a step");
    let mut out = String::new();
    for step in rest {
        let after = step.after.expect("only the last may be a first step");
        let _ = write!(out, "{before} == {} ? {} : ", number(after), number(step));
    }
    out.push_str(&number(last));
    if rest.is_empty() {
        out
    } else {
        format!("({out})")
    }
}

/// The method for the loads, or the stores, of one word.
struct Method {
    word: Word,
    load: bool,
    /// The steps that make this access.
    steps: Vec<&'static Step>,
    /// The ring's address, from the method's `address`.
    base: &'static str,
    view: View,
}

impl Method {
    fn of(word: Word, load: bool) -> Self {
        let steps = STEPS
            .iter()
            .copied()
            .filter(|s| s.word == word && (s.access == Access::Load) == load)
            .collect();
        let base = match word {
            Word::Tail => "address",
            Word::Head => "address - 4",
            Word::Flag => "address - 8",
            Word::Slot => "gv.fic_cur",
        };
        let view = if word == Word::Slot {
            View {
                record: "fic_m_here".to_owned(),
                slots: "fic_m_slots".to_owned(),
                sends: "fic_m_sends(gv.fic_cur)".to_owned(),
            }
        } else {
            View {
                record: format!("fic_m_ring({base})"),
                slots: format!("fic_m_cap({base})"),
                sends: format!("fic_m_sends({base})"),
            }
        };
        Self {
            word,
            load,
            steps,
            base,
            view,
        }
    }

    /// The steps `end` makes here.
    fn by(&self, end: End) -> Vec<&'static Step> {
        self.steps
            .iter()
            .copied()
            .filter(|s| s.end == end)
            .collect()
    }

    fn index(&self) -> bool {
        matches!(self.word, Word::Tail | Word::Head)
    }

    /// Whether it reads or sets the ring in hand: a slot is checked
    /// against it, and the load of an end's own index sets it.
    fn hand(&self) -> bool {
        self.word == Word::Slot || (self.load && self.index())
    }

    fn signature(&self) -> String {
        let name = match self.word {
            Word::Tail => "TAIL",
            Word::Head => "HEAD",
            Word::Flag => "FLAG",
            Word::Slot => "SLOT",
        };
        if self.load {
            format!(
                "method load_FIC_{name}(heap: IArray, gv: Ref, address: Int) returns (retval: Int)\n"
            )
        } else {
            format!("method store_FIC_{name}(heap: IArray, gv: Ref, address: Int, value: Int)\n")
        }
    }

    /// What `step` requires: the step before, what that step saw, the
    /// value stored.
    fn before(&self, step: &Step) -> Vec<String> {
        let (r, n) = (&self.view.record, &self.view.slots);
        let mut all = vec![match step.after {
            Some(after) => format!("{r}.fic_pc == {}", number(after)),
            None => match step.end {
                End::Sender => format!("fic_m_sent({r}, {n})"),
                End::Receiver => format!("fic_m_received({r}, {n})"),
            },
        }];
        if let Some(s) = step.needs {
            all.push(self.view.seen(s));
        }
        match step.access {
            Access::Store(Stored::Next) => {
                all.push(format!(
                    "value == fic_m_next({r}.{}, {n})",
                    field(self.word)
                ));
            }
            Access::Store(Stored::Flag(v)) => all.push(format!("value == {v}")),
            Access::Store(Stored::Sent) | Access::Load => {}
        }
        all
    }

    fn requires(&self) -> String {
        let (r, n) = (&self.view.record, &self.view.slots);
        let mut out = String::new();
        if self.hand() {
            out.push_str("  requires acc(gv.fic_cur)\n");
        }
        let _ = writeln!(out, "  requires fic_m_end({r}) && fic_m_ok({r}, {n})");
        for end in [End::Sender, End::Receiver] {
            let mine = self.by(end);
            if mine.is_empty() {
                let other = match end {
                    End::Sender => End::Receiver,
                    End::Receiver => End::Sender,
                };
                let _ = writeln!(out, "  requires {}", self.view.is(other));
                continue;
            }
            let pres: Vec<String> = mine
                .iter()
                .map(|step| {
                    let all = self.before(step);
                    if mine.len() > 1 && all.len() > 1 {
                        format!("({})", all.join(" && "))
                    } else {
                        all.join(" && ")
                    }
                })
                .collect();
            let _ = writeln!(
                out,
                "  requires {} ==> {}",
                self.view.is(end),
                pres.join(" || ")
            );
        }
        if self.word == Word::Slot {
            let own = field(self.steps[0].end.index());
            let _ = writeln!(
                out,
                "  requires address == gv.fic_cur + 16 + 8 * fic_m_slot({r}.{own}, {n})"
            );
            if !self.load {
                let _ = writeln!(out, "  requires 0 <= value && value < {WORD}");
            }
        }
        out
    }

    /// One more step, and the record as the step leaves it.
    fn ensures(&self) -> String {
        let (r, n) = (&self.view.record, &self.view.slots);
        let (word, load, base) = (self.word, self.load, self.base);
        let mut out = String::new();
        if word == Word::Slot {
            out.push_str("  ensures acc(gv.fic_cur) && gv.fic_cur == old(gv.fic_cur)\n");
        } else if self.hand() {
            let (yes, no) = match word {
                Word::Tail => (base, "old(gv.fic_cur)"),
                _ => ("old(gv.fic_cur)", base),
            };
            let _ = writeln!(
                out,
                "  ensures acc(gv.fic_cur) && gv.fic_cur == ({} ? {yes} : {no})",
                self.view.sends
            );
        }
        let _ = writeln!(out, "  ensures fic_m_end({r}) && fic_m_ok({r}, {n})");
        let _ = writeln!(out, "  ensures {r}.fic_ops == old({r}.fic_ops) + 1");
        for kept in [Word::Tail, Word::Head, Word::Flag, Word::Slot] {
            let f = field(kept);
            let same = format!("{r}.{f} == old({r}.{f})");
            // The flag in the record is the flag as loaded: a store leaves it.
            if kept != word || (word == Word::Flag && !load) {
                let _ = writeln!(out, "  ensures {same}");
            } else if load && self.index() {
                // Its own index is as this end stored it; the other end's is
                // whatever `fic_m_ok` allows.
                let owner = match word {
                    Word::Tail => End::Sender,
                    _ => End::Receiver,
                };
                let _ = writeln!(out, "  ensures {} ==> {same}", self.view.is(owner));
                let _ = writeln!(out, "  ensures retval == {r}.{f}");
            } else if load {
                let width = if word == Word::Flag { HALF } else { WORD };
                let _ = writeln!(out, "  ensures {r}.{f} == retval");
                let _ = writeln!(out, "  ensures 0 <= retval && retval < {width}");
            } else {
                let _ = writeln!(out, "  ensures {r}.{f} == value");
            }
        }
        for end in [End::Sender, End::Receiver] {
            let mine = self.by(end);
            if !mine.is_empty() {
                let _ = writeln!(
                    out,
                    "  ensures {} ==> {r}.fic_pc == {}",
                    self.view.is(end),
                    left(&mine, &format!("old({r}.fic_pc)"))
                );
            }
        }
        out
    }

    /// What `end` does to its record here, each line after `pad`.
    fn does(&self, end: End, pad: &str) -> String {
        let r = &self.view.record;
        let f = field(self.word);
        let mut out = String::new();
        match (self.load, self.word) {
            (false, Word::Tail | Word::Head | Word::Slot) => {
                let _ = writeln!(out, "{pad}{r}.{f} := value");
            }
            (true, Word::Flag | Word::Slot) => {
                let _ = writeln!(out, "{pad}{r}.{f} := 0");
            }
            _ => {}
        }
        let _ = writeln!(
            out,
            "{pad}{r}.fic_pc := {}",
            left(&self.by(end), &format!("{r}.fic_pc"))
        );
        if self.load && end.index() == self.word {
            let _ = writeln!(out, "{pad}gv.fic_cur := {}", self.base);
        }
        out
    }

    /// One way the contract can come true: the other end did nothing
    /// meanwhile.
    fn body(&self) -> String {
        let r = &self.view.record;
        let mut out = String::from("{\n");
        let _ = writeln!(out, "  {r}.fic_ops := {r}.fic_ops + 1");
        match (
            self.by(End::Sender).is_empty(),
            self.by(End::Receiver).is_empty(),
        ) {
            (false, false) => {
                let _ = write!(
                    out,
                    "  if ({}) {{\n{}  }} else {{\n{}  }}\n",
                    self.view.sends,
                    self.does(End::Sender, "    "),
                    self.does(End::Receiver, "    ")
                );
            }
            (false, true) => out.push_str(&self.does(End::Sender, "  ")),
            (true, _) => out.push_str(&self.does(End::Receiver, "  ")),
        }
        if self.load {
            let _ = if self.index() {
                writeln!(out, "  retval := {r}.{}", field(self.word))
            } else {
                writeln!(out, "  retval := 0")
            };
        }
        out.push_str("}\n");
        out
    }

    fn text(&self) -> String {
        format!(
            "{}{}{}{}",
            self.signature(),
            self.requires(),
            self.ensures(),
            self.body()
        )
    }
}

/// What each method is, above it.
fn says(word: Word, load: bool) -> &'static str {
    match (word, load) {
        (Word::Tail, true) => {
            "// The tail. The sender's first step: it knows it. The receiver's look, after\n// its head or after it asked: the sender may have put values meanwhile."
        }
        (Word::Tail, false) => {
            "// The tail moves by one, after the sender wrote the slot it covers."
        }
        (Word::Head, true) => {
            "// The head. The receiver's first step: it knows it. The sender's look, after\n// its tail: the receiver may have taken values meanwhile."
        }
        (Word::Head, false) => {
            "// The head moves by one, after the receiver read the slot it leaves."
        }
        (Word::Flag, true) => {
            "// The flag, read by the sender only, and only after its put: whatever the\n// receiver last stored."
        }
        (Word::Flag, false) => {
            "// The flag, stored. The sender claims a request it read (1). The receiver\n// asks (0) having looked and found the ring empty, and takes the request back\n// (1) having looked again and found a value."
        }
        (Word::Slot, true) => {
            "// A slot, loaded: by the receiver, after its head and having seen a value,\n// at the slot its head names in the ring in hand."
        }
        (Word::Slot, false) => {
            "// A slot, stored: by the sender, having looked and found room, at the slot\n// its tail names in the ring in hand."
        }
    }
}

/// `include/gen/ring.vpr` after fic's marker: the steps as a Viper model.
#[must_use]
pub fn viper() -> String {
    let mut out = String::from(VIPER_HEAD);
    for step in STEPS {
        let _ = writeln!(out, "define {} {}", number(step), step.pc);
    }
    out.push_str(VIPER_MACROS);
    for (name, end) in [("sent", End::Sender), ("received", End::Receiver)] {
        let _ = writeln!(
            out,
            "define fic_m_{name}(r, n) ({})",
            started(end, "r.fic_pc", number, "fic_p_new", |s| seen(
                s,
                "fic_m_count(r, n)",
                "n",
                "r.fic_flag"
            ))
        );
    }
    for word in [Word::Tail, Word::Head, Word::Flag, Word::Slot] {
        for load in [true, false] {
            let _ = write!(
                out,
                "\n{}\n{}",
                says(word, load),
                Method::of(word, load).text()
            );
        }
    }
    out
}

/// A step's number in the contracts.
fn constant(step: &Step) -> String {
    format!("FIC_{}", step.name.to_uppercase())
}

/// `seen`, of the ring at `q` in a contract.
fn seen_at_q(s: Seen) -> String {
    seen(s, "FIC_COUNT(q, cap)", "cap", "fic_ring(q).fic_flag")
}

/// What holds where `op` ends at `close`: the result, the last step, what
/// was seen, how many steps the run has, and the record's indices and
/// value as that run leaves them.
fn ending(op: &Op, close: &Close) -> String {
    let run = op.run(close);
    let ring = "fic_ring(q)";
    let mut all = vec![match close.gives {
        Gives::Word(v) => format!("retval == {v}"),
        Gives::Seen => "retval == (FIC_COUNT(q, cap) > 0 ? 1 : 0)".to_owned(),
        Gives::Taken => format!("retval == {ring}.fic_val"),
    }];
    all.push(format!("{ring}.fic_pc == {}", constant(close.at)));
    if let Some(s) = close.sees() {
        all.push(seen_at_q(s));
    }
    all.push(format!(
        "{ring}.fic_ops == old({ring}.fic_ops) + {}",
        run.len()
    ));
    let own = op.end.index();
    let other = match own {
        Word::Tail => Word::Head,
        _ => Word::Tail,
    };
    let f = field(own);
    if run
        .iter()
        .any(|s| s.word == own && s.access != Access::Load)
    {
        all.push(format!("{ring}.{f} == FIC_NEXT(old({ring}.{f}), cap)"));
    } else {
        all.push(format!("{ring}.{f} == old({ring}.{f})"));
    }
    if !run.iter().any(|s| s.word == other) {
        let f = field(other);
        all.push(format!("{ring}.{f} == old({ring}.{f})"));
    }
    if run.iter().any(|s| s.access == Access::Store(Stored::Sent)) {
        all.push(format!("{ring}.fic_val == v"));
    }
    all.join(" && ")
}

/// `include/gen/ring.pnk` after fic's marker, but for the ring file's name
/// (`@BY@`) and where the rings are mapped (`@LO@`, `@HI@`): the contracts
/// of the four functions.
#[must_use]
pub fn contracts() -> String {
    let mut out = String::from(PNK_HEAD);
    for step in STEPS {
        let _ = writeln!(out, "#define {} {}", constant(step), step.pc);
    }
    out.push_str("\n/* The last call on this end ran to its end. */\n");
    for (name, end) in [("SENT", End::Sender), ("RECEIVED", End::Receiver)] {
        let _ = writeln!(
            out,
            "#define FIC_{name}(q, cap) ({})",
            started(end, "fic_ring(q).fic_pc", constant, "FIC_P_NEW", seen_at_q)
        );
    }
    for op in OPS {
        let name = op.name.to_uppercase();
        let (params, sends, ran) = match op.end {
            End::Sender => ("q, cap, v", "fic_sends(q)", "FIC_SENT(q, cap)"),
            End::Receiver => ("q, cap", "!fic_sends(q)", "FIC_RECEIVED(q, cap)"),
        };
        let mut pre = vec![
            "FIC_RING_END(q, cap)".to_owned(),
            sends.to_owned(),
            ran.to_owned(),
        ];
        if let Some(s) = op.needs {
            pre.push(seen_at_q(s));
        }
        if op.end == End::Sender {
            pre.push("0 <= v && bounded64(v)".to_owned());
        }
        let ends: Vec<String> = op
            .closes
            .iter()
            .map(|c| format!("({})", ending(op, c)))
            .collect();
        let _ = write!(
            out,
            "\n/* {} */\n#define FIC_RING_{name}_PRE({params}) ({})\n#define FIC_RING_{name}_POST({params}) (FIC_RING_END(q, cap) && ({}))\n",
            op.says.join("\n * "),
            pre.join(" && "),
            ends.join(" || ")
        );
    }
    out.push_str("\n#endif /* FIC_GEN_RING_PNK */\n");
    out
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::path::Path;

    use super::{contracts, viper};

    /// `text` is what `filib/pnk/<file>` holds; `UPDATE_EXPECTED=1` writes
    /// it there.
    fn held(file: &str, text: &str) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("filib/pnk")
            .join(file);
        if env::var_os("UPDATE_EXPECTED").is_some() {
            fs::write(&path, text).expect("write the rendered text");
            return;
        }
        let on_disk = fs::read_to_string(&path).expect("the rendered text");
        assert_eq!(
            on_disk, text,
            "filib/pnk/{file} is not what the table of the steps gives: set UPDATE_EXPECTED=1 to write it again"
        );
    }

    /// `fire` embeds the two files: they are the table's, to the character.
    #[test]
    fn the_files_fire_embeds_are_what_the_table_gives() {
        held("ring.vpr", &viper());
        held("spec.pnk", &contracts());
    }

    /// One method for each word and each access, and no other.
    #[test]
    fn the_model_has_a_method_for_each_access_of_each_word() {
        let model = viper();
        for word in ["TAIL", "HEAD", "FLAG", "SLOT"] {
            for access in ["load", "store"] {
                assert_eq!(
                    model
                        .matches(&format!("method {access}_FIC_{word}("))
                        .count(),
                    1,
                    "{access} {word}"
                );
            }
        }
        assert_eq!(model.matches("\nmethod ").count(), 8);
    }

    /// The order is in the methods: the flag is loaded after the put, and
    /// the second look follows the request.
    #[test]
    fn a_method_requires_the_step_before() {
        let model = viper();
        for line in [
            "  requires fic_m_sends(address - 8) ==> fic_m_ring(address - 8).fic_pc == fic_s_put",
            "  requires !fic_m_sends(address) ==> fic_m_ring(address).fic_pc == fic_r_head || fic_m_ring(address).fic_pc == fic_r_ask",
            "  ensures !fic_m_sends(address) ==> fic_m_ring(address).fic_pc == (old(fic_m_ring(address).fic_pc) == fic_r_head ? fic_r_tail : fic_r_again)",
        ] {
            assert!(model.contains(line), "{line}\n{model}");
        }
    }

    /// A contract says where the call ends and how many steps it made.
    #[test]
    fn a_contract_counts_the_steps_of_each_run() {
        let spec = contracts();
        for part in [
            "retval == 0 && fic_ring(q).fic_pc == FIC_S_HEAD && FIC_COUNT(q, cap) == cap && fic_ring(q).fic_ops == old(fic_ring(q).fic_ops) + 2",
            "retval == 2 && fic_ring(q).fic_pc == FIC_S_CLAIM && fic_ring(q).fic_flag == 0 && fic_ring(q).fic_ops == old(fic_ring(q).fic_ops) + 6",
            "retval == 0 && fic_ring(q).fic_pc == FIC_R_AGAIN && FIC_COUNT(q, cap) == 0 && fic_ring(q).fic_ops == old(fic_ring(q).fic_ops) + 4",
            // A look that took its request back has seen a value, as one
            // that saw it at once: what the take that follows requires.
            "retval == 1 && fic_ring(q).fic_pc == FIC_R_CANCEL && FIC_COUNT(q, cap) > 0 && fic_ring(q).fic_ops == old(fic_ring(q).fic_ops) + 5",
            "retval == fic_ring(q).fic_val && fic_ring(q).fic_pc == FIC_R_TOOK && fic_ring(q).fic_ops == old(fic_ring(q).fic_ops) + 3",
        ] {
            assert!(spec.contains(part), "{part}\n{spec}");
        }
    }
}
