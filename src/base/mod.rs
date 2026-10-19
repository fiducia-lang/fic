//! `base`, what every layer after resolution shares: the ids and arenas
//! (`id.rs`), a type as written with its names resolved (`types.rs`), the
//! declarations resolution fixes and typing never changes (`env.rs`), and
//! the references a body's names resolve to (`refs.rs`). `rast` and
//! `tast` each define the declarations that change between them; neither
//! owns these.

pub mod env;
pub mod id;
pub mod refs;
pub mod types;

pub use env::{Buffer, ChannelEnd, Composition, Endpoint, Entry, EventDecl, Mapping, ProcessDecl};
pub use id::{
    ChanId, ConstId, EventId, GlobalId, IdVec, Idx, ImportId, LocalId, LocalStructId, MappingId,
    ModuleId, MrId, PdId, ProcId, StructId,
};
pub use refs::{Callee, ForeignFnRef, VarRef};
pub use types::{ArrayLen, StructRef, TypeRef};
