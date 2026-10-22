//! `base`, what every layer after resolution shares: the ids and arenas
//! (`id.rs`), a type as written with its names resolved (`types.rs`), the
//! references a body's names resolve to (`refs.rs`), and the declarations
//! resolution fixes and typing never changes (`env.rs`). `rast` and `tast`
//! each define the declarations that change between them; neither owns
//! these.

pub mod env;
pub mod id;
pub mod refs;
pub mod types;

pub use env::{Buffer, ChannelEnd, Composition, Endpoint, Entry, EventDecl, Mapping, ProcessDecl};
pub use id::{
    BodyVarId, ChanId, ConstId, EventId, IdVec, Idx, ImportId, LocalVarId, MappingId, ModuleId,
    MrId, PdId, ProcId, StructId,
};
pub use refs::{BodyVarKind, Callee, ForeignFnRef, VarRef};
pub use types::{ArrayLen, TypeRef};
