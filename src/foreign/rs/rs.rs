//! The Rust reader, a stub: a `.rs` import loads as an incomplete module, so
//! its alias resolves and its calls go unchecked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::foreign::{ForeignLang, ForeignModule, Reader};

pub(crate) struct Rust;

impl Reader for Rust {
    fn read(
        &self,
        _: &str,
        file: &Path,
        path: PathBuf,
        includes: &[PathBuf],
    ) -> Result<ForeignModule, String> {
        Ok(ForeignModule {
            path,
            file: file.to_path_buf(),
            includes: includes.to_vec(),
            lang: ForeignLang::Rust,
            ffi: Vec::new(),
            contracts: BTreeMap::new(),
            complete: false,
        })
    }
}
