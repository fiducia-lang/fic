//! The well-formedness checks (`WellFormed.lean`, `Microkit.lean`): the
//! hypotheses of the flattening theorem and the backends that no typing rule
//! states.
//!
//! On `tast`, before the Ccfg: [`conveyor`] (the belts and conveyors a
//! system declares, whose queues Wf2 then reads), [`tail_rec`] (`tailRec`,
//! which flatten needs) and [`chan_cycle`] (Wf2). After it, entered through [`wellformed`]:
//! [`recv_head`] on the notified graph, [`guarded_choice`] on the notified
//! and the protected term; on every graph, [`protected`] (where a `Sync`
//! channel is received). Wf1 is not checked.
//!
//! A failed `tailRec`, [`protected`] or [`conveyor`] is an error. The rest are warnings:
//! a finding is a program the theorem does not cover, not a rejected one.

pub mod chan_cycle;
pub mod conveyor;
pub mod guarded_choice;
pub mod protected;
pub mod recv_head;
pub mod tail_rec;
pub mod wellformed;

pub use chan_cycle::check_wf2;
pub use conveyor::check_conveyors;
pub use protected::check_protected;
pub use tail_rec::check_tail_rec;
pub use wellformed::check_graphs;
