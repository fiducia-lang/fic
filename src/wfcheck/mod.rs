//! The well-formedness checks (`WellFormed.lean`, `Microkit.lean`): the
//! hypotheses of the flattening theorem and the backends that no typing rule
//! states.
//!
//! On `tast`, before the Ccfg: [`tail_rec`] (`tailRec`, which flatten needs)
//! and [`chan_cycle`] (Wf2). On the notified graph, after it: [`recv_head`]
//! and [`guarded_choice`], entered through [`wellformed`]. Wf1 is not
//! checked.
//!
//! A failed `tailRec` is an error. The rest are warnings: a finding is a
//! program the theorem does not cover, not a rejected one.

pub mod chan_cycle;
pub mod guarded_choice;
pub mod recv_head;
pub mod tail_rec;
pub mod wellformed;

pub use chan_cycle::check_wf2;
pub use tail_rec::check_tail_rec;
pub use wellformed::check_graphs;
