pub trait BackendType {}

pub trait BackendValue {}

pub trait BackendContext {}

pub trait Backend<T: BackendType, S: BackendValue, R: BackendContext> {}

pub trait Generatable<T: BackendType, S: BackendValue, R: BackendContext, Q: Backend<T, S, R>> {
    fn codegen(&self, context: &mut R) -> S;
}
