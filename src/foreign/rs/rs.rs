//! The Rust reader, a stub: a `.rs` import loads as an incomplete module, so
//! its alias resolves and its calls go unchecked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::foreign::{ForeignLang, ForeignModule, Reader};

/// The Rust reader.
pub(crate) struct Rust;

impl Reader for Rust {
    fn read(
        &self,
        _: &str,
        _: &Path,
        path: PathBuf,
        _: &[PathBuf],
    ) -> Result<ForeignModule, String> {
        Ok(ForeignModule {
            path,
            lang: ForeignLang::Rust,
            ffi: Vec::new(),
            contracts: BTreeMap::new(),
            complete: false,
        })
    }
}
