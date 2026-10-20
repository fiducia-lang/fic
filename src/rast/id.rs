//! Ids: a node another node refers to lives in an arena, an [`IdVec`], and
//! is referred to by its index there, a `u32` newtype per kind. A kind's
//! id indexes only its own arena, so a `ChanId` can never look up a
//! process.
//!
//! System items are indexed in [`Env`](super::Env)'s arenas, a
//! program's items in its [`Program`](super::Program)'s, and a body's
//! variables in its own `locals`: an id is meaningful only beside the
//! arena it came from, which is always the enclosing node.

use std::fmt;
use std::marker::PhantomData;
use std::ops::{Index, IndexMut};

use serde::{Serialize, Serializer};

impl PdId {
    /// The highest id a protection domain can have: a system holds at most
    /// 63 protection domains, Microkit's limit (`MAX_PDS` in its tool, which
    /// the front end does not depend on). The 64th declaration gets no id.
    pub const MAX: PdId = PdId(62);
}

/// An arena index.
pub trait Idx: Copy {
    /// The id of the `index`-th node.
    fn new(index: usize) -> Self;
    /// The position this id stands for.
    fn index(self) -> usize;
}

macro_rules! id {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
            #[serde(transparent)]
            pub struct $name(u32);

            impl Idx for $name {
                fn new(index: usize) -> Self {
                    Self(u32::try_from(index).expect("fewer than 2^32 nodes of one kind"))
                }
                fn index(self) -> usize {
                    self.0 as usize
                }
            }
        )*
    };
}

id! {
    /// A memory region, in [`Env::mrs`](super::Env::mrs).
    MrId,
    /// A protection domain, in [`Env::pds`](super::Env::pds); at most
    /// [`PdId::MAX`].
    PdId,
    /// A channel, in [`Env::chans`](super::Env::chans).
    ChanId,
    /// A system struct, in [`Env::structs`](super::Env::structs).
    StructId,
    /// A system const, in [`Env::consts`](super::Env::consts).
    ConstId,
    /// An imported file, in [`Env::modules`](super::Env::modules).
    ModuleId,
    /// An import, in its program's `imports`.
    ImportId,
    /// A program-local struct, in its program's `structs`.
    LocalStructId,
    /// A mapping, in its program's `mappings`.
    MappingId,
    /// A global variable, in its program's `globals`.
    GlobalId,
    /// An event, in its program's `events`.
    EventId,
    /// A process, in its program's `processes`.
    ProcId,
    /// A variable of one process or event body, in that body's `locals`.
    LocalId,
}

/// A `Vec<T>` indexed by `I`.
pub struct IdVec<I, T> {
    items: Vec<T>,
    id: PhantomData<fn(I) -> I>,
}

impl<I: Idx, T> IdVec<I, T> {
    /// An empty arena.
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            id: PhantomData,
        }
    }

    /// Add `item`; returns its id.
    pub fn push(&mut self, item: T) -> I {
        let id = I::new(self.items.len());
        self.items.push(item);
        id
    }

    /// The node `id` names, if it is in this arena.
    pub fn get(&self, id: I) -> Option<&T> {
        self.items.get(id.index())
    }

    /// Every node, in id order.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter()
    }

    /// Every node, mutably, in id order.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.items.iter_mut()
    }

    /// Every node with its id, in id order.
    pub fn iter_enumerated(&self) -> impl Iterator<Item = (I, &T)> {
        self.items.iter().enumerate().map(|(i, t)| (I::new(i), t))
    }

    /// Every node with its id, mutably, in id order.
    pub fn iter_enumerated_mut(&mut self) -> impl Iterator<Item = (I, &mut T)> {
        self.items
            .iter_mut()
            .enumerate()
            .map(|(i, t)| (I::new(i), t))
    }

    /// Every node with its id, taken out of the arena, in id order.
    pub fn into_iter_enumerated(self) -> impl Iterator<Item = (I, T)> {
        self.items
            .into_iter()
            .enumerate()
            .map(|(i, t)| (I::new(i), t))
    }

    /// Number of nodes.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the arena is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl<I: Idx, T> Default for IdVec<I, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<I: Idx, T> FromIterator<T> for IdVec<I, T> {
    fn from_iter<It: IntoIterator<Item = T>>(items: It) -> Self {
        Self {
            items: items.into_iter().collect(),
            id: PhantomData,
        }
    }
}

impl<I: Idx, T> Index<I> for IdVec<I, T> {
    type Output = T;
    fn index(&self, id: I) -> &T {
        &self.items[id.index()]
    }
}

impl<I: Idx, T> IndexMut<I> for IdVec<I, T> {
    fn index_mut(&mut self, id: I) -> &mut T {
        &mut self.items[id.index()]
    }
}

impl<I, T: Clone> Clone for IdVec<I, T> {
    fn clone(&self) -> Self {
        Self {
            items: self.items.clone(),
            id: PhantomData,
        }
    }
}

impl<I, T: fmt::Debug> fmt::Debug for IdVec<I, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.items).finish()
    }
}

/// Serialised as the list itself: an id is a position in it.
impl<I, T: Serialize> Serialize for IdVec<I, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.items.serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_returns_the_index_it_is_looked_up_by() {
        let mut arena: IdVec<PdId, &str> = IdVec::new();
        let a = arena.push("a");
        let b = arena.push("b");
        assert_eq!((a.index(), b.index()), (0, 1));
        assert_eq!(arena[b], "b");
        assert_eq!(
            arena.iter_enumerated().collect::<Vec<_>>(),
            vec![(a, &"a"), (b, &"b")]
        );
        assert!(arena.get(PdId::new(2)).is_none());
    }

    #[test]
    fn serialises_as_its_list() {
        let mut arena: IdVec<LocalId, u8> = IdVec::new();
        arena.push(7);
        assert_eq!(serde_json::to_string(&arena).unwrap(), "[7]");
        assert_eq!(serde_json::to_string(&LocalId::new(3)).unwrap(), "3");
    }
}
