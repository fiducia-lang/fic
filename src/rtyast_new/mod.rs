//! Abstract Syntax Tree/IR with type and value scopes, types resolved to references, and primitives, such as memory
//! mappings, expressed as part of the type system so well-foundness checking can be expressed as
//! type checking

pub mod builtin;
pub mod channel;
pub mod event;
pub mod expr;
pub mod function;
pub mod import;
pub mod infoflow;
pub mod memory_mapping;
pub mod memory_region;
pub mod process;
pub mod protection_domain;
pub mod statement;
pub mod structs;
pub mod system;
