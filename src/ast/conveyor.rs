//! Belt and conveyor declaration AST nodes.
//!
//! A `belt` groups buffered channels that hand a buffer on from one to the
//! next; a `Conveyor` groups the belts a buffer goes round. Both are sets:
//! the order of their members carries no meaning, since a channel already
//! says which way it runs. The channels are declared as any other; these
//! two declarations add to them and change none.

use serde::Serialize;
use std::ops::Range;

/// A name used in a belt or a conveyor, with where it was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Member {
    /// The channel's or the belt's name.
    pub name: String,
    /// Byte span of the name in the source.
    pub span: Range<usize>,
}

/// A belt: a set of buffered channels, its queues.
///
/// ## `belt` Declaration (`.fis`)
///
/// ```text
/// belt rx_active = { rx_used, rx_drv_active, cpy_rx0_active | cpy_rx1_active };
/// ```
///
/// A queue is followed by another of the same belt when its receiver is the
/// other's sender. A bar joins the branches of a fork or of a merge: the
/// queues that have one sender, or one receiver. The trailing `;` is
/// optional.
#[derive(Debug, Clone, Serialize)]
pub struct BeltDecl {
    /// The belt's name.
    pub name: String,
    /// Its queues, as written: each inner list is the queues one bar-joined
    /// group names, a single queue where there is no bar.
    pub groups: Vec<Vec<Member>>,
    /// Byte span of the name in the source.
    pub name_span: Range<usize>,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

impl BeltDecl {
    /// Every queue of the belt, in source order.
    pub fn queues(&self) -> impl Iterator<Item = &Member> {
        self.groups.iter().flatten()
    }
}

/// A conveyor: a set of belts.
///
/// ## `Conveyor` Declaration (`.fis`)
///
/// ```text
/// Conveyor rx = { rx_active, rx_free };
/// ```
///
/// A belt hands on to another of the same conveyor at a protection domain
/// where the one ends and the other starts. The trailing `;` is optional.
#[derive(Debug, Clone, Serialize)]
pub struct ConveyorDecl {
    /// The conveyor's name.
    pub name: String,
    /// Its belts, as written.
    pub belts: Vec<Member>,
    /// Byte span of the name in the source.
    pub name_span: Range<usize>,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}
