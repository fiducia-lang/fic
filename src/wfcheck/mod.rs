//! The well-formedness checks (`WellFormed.lean`, `Microkit.lean`): the
//! conditions the flattening theorem and the backends take as hypotheses,
//! which no typing rule makes. Two halves, by what each check reads.
//!
//! On the typed AST, before the Ccfg: [`tail_rec`] (`tailRec`), which flatten
//! assumes, and [`chan_cycle`] (Wf2), over the system's channels. On the
//! notified graph, after it: [`recv_head`] (where a message is taken:
//! `recvHeaded`, one receive per channel at the head, none elsewhere) and
//! [`guarded_choice`] (outside the head the guards decide every choice).
//! There the head and the choices are the graph's out-edges, which flatten
//! has computed. [`wellformed`] holds the entry to the graph checks, what
//! they share, and the satisfiability procedure behind the guards. Wf1 is
//! not checked.
//!
//! A failed `tailRec` is an error: the Ccfg cannot be built. The rest are
//! warnings, a Wf2 cycle among them (`--allow-wf2-cycles` and the `xta`
//! target skip that check): a finding is a program the theorem does not
//! cover (and, for some, one that can block for ever), not a rejected one.

pub mod chan_cycle;
pub mod guarded_choice;
pub mod recv_head;
pub mod tail_rec;
pub mod wellformed;

pub use chan_cycle::check_wf2;
pub use tail_rec::check_tail_rec;
pub use wellformed::check_graphs;
