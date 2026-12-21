use std::{cell::RefCell, path::PathBuf, rc::Rc};

use crate::typ::scope::Scope;

pub trait Reader {
    fn initialise(directory: PathBuf) -> Self;
    fn read(&self, file: PathBuf, scope: Rc<RefCell<Scope>>);
}
