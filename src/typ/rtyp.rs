use crate::rtyast_new::{
    builtin::{ArrayTy, FloatTy, IntTy, PointerTy, UIntTy},
    channel::ChannelTy,
    event::EventTy,
    function::FunctionTy,
    memory_mapping::MappingTy,
    memory_region::MemoryRegionTy,
    process::ProcessTy,
    structs::StructTy,
};

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum Typ {
    Void,
    Bool,
    SChar,
    UChar,
    Mapping(MappingTy),
    MemoryRegion(MemoryRegionTy),
    ProtectionDomain,
    Channel(ChannelTy),
    Import,
    Event(EventTy),
    Process(ProcessTy),
    Integer(IntTy),
    UInteger(UIntTy),
    Float(FloatTy), // THROW ERROR
    Array(ArrayTy),
    Pointer(PointerTy),
    Function(FunctionTy),
    Struct(StructTy),
    Unknown(InferTy),
    Error,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum InferTy {
    Integer { signed: bool, min_size: usize },
    Float,
    Unknown,
}
