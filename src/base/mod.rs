//! `base`, what every layer after resolution shares: the ids and arenas
//! (`id.rs`), a type as written with its names resolved (`types.rs`), the
//! declarations resolution fixes and typing never changes (`system.rs`,
//! `program.rs`), and the references a body's names resolve to
//! (`refs.rs`). `rast` and `tast` each define the declarations that
//! change between them; neither owns these.

pub mod id;
pub mod program;
pub mod refs;
pub mod system;
pub mod types;

pub use id::{
    ChanId, ConstId, EventId, GlobalId, IdVec, Idx, ImportId, LocalId, LocalStructId, MappingId,
    ModuleId, MrId, PdId, ProcId, StructId,
};
pub use program::{Entry, EventDecl, ProcessDecl};
pub use refs::{Callee, ForeignFnRef, VarRef};
pub use system::{Buffer, ChannelEnd, Composition, Endpoint, Mapping};
pub use types::{ArrayLen, StructRef, TypeRef};
