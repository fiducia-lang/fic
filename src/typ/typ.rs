use std::rc::Rc;

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum IntTy {
    Int64,
    Int32,
    Int16,
    Int8,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum UIntTy {
    UInt64,
    UInt32,
    UInt16,
    UInt8,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum FloatTy {
    Single,
    Double,
    Quad,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub struct ArrayTy {
    pub len: u64,
    pub ty: Box<Typ>,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub struct PointerTy {
    pub ty: Box<Typ>,
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum Typ {
    Void,
    Bool,
    SChar,
    UChar,
    UInteger(UIntTy),
    Float(FloatTy),
    Array(ArrayTy),
    Pointer(PointerTy),
    NamedType(Rc<str>),
    Unknown(InferTy),
}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub enum InferTy {
    Integer,
    Float,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Address(pub u64);

#[derive(Clone)]
pub struct FunctionTy {
    pub ret: Box<Typ>,
    pub args: Box<[Typ]>,
}

#[derive(Clone, Debug)]
pub struct StructField {
    pub name: Rc<str>,
    pub ty: Box<Typ>,
}

#[derive(Clone, Debug)]
pub struct StructTy {
    pub fields: Rc<[StructField]>,
}

#[derive(Clone)]
pub enum NamedTypeKind {
    //Function(FunctionTy),
    Struct(StructTy),
}
