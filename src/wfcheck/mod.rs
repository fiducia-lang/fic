//! The well-formedness checks (`WellFormed.lean`, `Microkit.lean`) over the
//! typed AST: the conditions the flattening theorem and the backends take as
//! hypotheses, which no typing rule makes. A pass after typing, before the
//! Ccfg: the partition decision needs `tast`'s types and folded constants,
//! and typing assumes nothing of well-formedness.
//!
//! One file per check, named for it: [`chan_cycle`] (Wf2), [`tail_rec`]
//! (`tailRec`), and the three on what a branch starts with in
//! [`branch_head`] (the Wf3 choice partition, `defaultRecvFree`,
//! `recvHeaded`). [`wellformed`] holds the walk over the process bodies that
//! the branch-head checks ride on, the entry to each check, and the
//! satisfiability procedure behind the partition. Wf1 is not checked.
//!
//! A failed `tailRec` is an error: the Ccfg cannot be built. A Wf2 cycle is
//! an error for a deployment target, skipped by `--allow-wf2-cycles` and by
//! `xta`. The rest are warnings: a finding is a program the theorem does not
//! cover (and, for some, one that can block for ever), not a rejected one.

pub mod branch_head;
pub mod chan_cycle;
pub mod tail_rec;
pub mod wellformed;

pub use branch_head::{check_default_recv_free, check_recv_headed};
pub use chan_cycle::check_wf2;
pub use tail_rec::check_tail_rec;
pub use wellformed::check_choices;
