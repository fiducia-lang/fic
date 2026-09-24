use crate::{
    backend::backend::{Backend, BackendContext, BackendType, BackendValue},
    types::types::Type,
};

pub trait ABI<T: BackendType, S: BackendValue, R: BackendContext, Q: Backend<T, S, R>> {
    fn get_backend_type(&self, context: &mut R, typ: Type) -> T;
}
