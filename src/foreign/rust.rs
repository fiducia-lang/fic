//! An unwritten reader: no exported functions from a `.rs` file yet — a
//! later slice (#349). [`ForeignModule::complete`] stays `false`, so a call
//! site through this alias is not checked against `fns`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::{ForeignLang, ForeignModule};

pub(super) fn read(path: PathBuf) -> ForeignModule {
    ForeignModule {
        path,
        lang: ForeignLang::Rust,
        fns: Vec::new(),
        contracts: BTreeMap::new(),
        complete: false,
    }
}
